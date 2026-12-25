//! Validate cookie updates from a verified checkpoint. The adapter may change
//! values and expiry dates, but cannot add hosts, change a brand or remove a
//! cookie when the financial read failed.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

use crate::ledger::sidecar::{SidecarBank, SidecarErrorCode};

pub(crate) fn verified_renewal(
    bank: SidecarBank,
    original: &str,
    replacement: &str,
    code: &str,
) -> Option<SidecarErrorCode> {
    use SidecarErrorCode::*;
    let code = bank.parse(Some(code))?;
    if !matches!(
        code,
        UpstreamUnavailable
            | UpstreamFormatChanged
            | PortfolioIncomplete
            | RateLimited
            | InvalidData
            | InternalError
    ) {
        return None;
    }
    valid_rotation(bank, original, replacement)?;
    Some(code)
}

pub(crate) fn valid_rotation(bank: SidecarBank, original: &str, replacement: &str) -> Option<()> {
    let mut before = decode(bank, original)?;
    let mut after = decode(bank, replacement)?;
    if before == after {
        return None;
    }
    let old = before.as_object_mut()?.remove("cookies")?;
    let new = after.as_object_mut()?.remove("cookies")?;
    let (old, new) = (old.as_array()?, new.as_array()?);
    if before != after || old.is_empty() || old.len() != new.len() {
        return None;
    }
    for (prev, next) in old.iter().zip(new) {
        if prev == next {
            continue;
        }
        let mut allowed = prev.as_object()?.clone();
        let host = prev.get("domain")?.as_str()?.trim_start_matches('.');
        if host.is_empty() || prev.get("name")?.as_str()?.is_empty() {
            return None;
        }
        let domain = match bank {
            SidecarBank::PremiereBrique => Some("lapremierebrique.fr"),
            SidecarBank::Bienpreter => Some("bienpreter.com"),
            SidecarBank::Lbp => Some("labanquepostale.fr"),
            SidecarBank::CaisseEpargne => Some("caisse-epargne.fr"),
            SidecarBank::BanquePopulaire => Some("banquepopulaire.fr"),
            SidecarBank::Amex => Some("americanexpress.com"),
            _ => None,
        };
        if let Some(domain) = domain
            && host != domain
            && !host.ends_with(&format!(".{domain}"))
        {
            return None;
        }
        let value = next.get("value")?.as_str()?;
        if value.trim().is_empty() {
            return None;
        }
        allowed.insert("value".into(), Value::from(value));
        // BPCE captures no lifetime at login. Only the value can change.
        if !matches!(
            bank,
            SidecarBank::CaisseEpargne | SidecarBank::BanquePopulaire
        ) && let Some(expires) = next.get("expires")
        {
            expires.as_f64()?;
            allowed.insert("expires".into(), expires.clone());
        }
        if &allowed != next.as_object()? {
            return None;
        }
    }
    Some(())
}

fn decode(bank: SidecarBank, state: &str) -> Option<Value> {
    match bank {
        SidecarBank::Bnp if state.len() <= 200_000 => {
            let jar: Value = serde_json::from_slice(&STANDARD.decode(state).ok()?).ok()?;
            if jar.get("v")?.as_i64()? != 2
                || !matches!(jar.get("brand")?.as_str()?, "bnp" | "hellobank")
            {
                return None;
            }
            Some(jar)
        }
        SidecarBank::CaisseEpargne | SidecarBank::BanquePopulaire if state.len() <= 200_000 => {
            let jar: Value = serde_json::from_str(state).ok()?;
            let params = jar.get("authorizeParams")?.as_object()?;
            for key in ["client_id", "redirect_uri"] {
                if params.get(key)?.as_str()?.trim().is_empty() {
                    return None;
                }
            }
            Some(jar)
        }
        SidecarBank::Lbp if state.len() <= 200_000 => serde_json::from_str(state).ok(),
        SidecarBank::Bienpreter | SidecarBank::PremiereBrique | SidecarBank::Amex
            if state.len() <= 2_000_000 =>
        {
            serde_json::from_str(state).ok()
        }
        _ => None,
    }
}

/// A cookie renewal may accompany either a collection error or a snapshot.
/// The error form is deliberately disjoint from any financial data.
pub(crate) fn account_renewal<'a>(
    bank: SidecarBank,
    original: &str,
    payload: &'a Value,
) -> Option<(&'a str, Option<SidecarErrorCode>)> {
    let object = payload.as_object()?;
    let plain = object.get("sessionState")?.as_str()?;
    if let Some(reason) = object.get("collectionError") {
        if object.len() != 2 {
            return None;
        }
        let code = verified_renewal(bank, original, plain, reason.as_str()?)?;
        return Some((plain, Some(code)));
    }
    if object.contains_key("detail") || !object.get("accounts")?.is_array() {
        return None;
    }
    valid_rotation(bank, original, plain)?;
    Some((plain, None))
}
