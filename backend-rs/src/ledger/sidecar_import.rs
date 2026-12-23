//! SharedSidecarTransactionImportService: the EUR ledger import of the bank sidecars (Bnp,
//! BoursoBank, Revolut, La Première Brique's wallet). Keys are "prefix:sourceId" (or a synthetic
//! content key); a legacy row of the same content is kept as it is, its category included,
//! instead of a new row.

use std::collections::{HashMap, HashSet};

use crate::db::DbHandle;
use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;

use super::bank_import::{collapse_whitespace, sha256_hex};
use super::categorize::{
    self, CAPITAL_INCOME_SLUG, CategorizationContext, TAX_SLUG, TRANSFER_SLUG,
};
use super::decimal::{HALF_UP, set_scale};
use super::model::{Account, CategoryKind, NewTransaction, TransactionType};
use super::sidecar::SidecarTransaction;
use super::sync_values::{java_is_blank, java_trim};
use super::transactions;

const EUR: &str = "EUR";
const KEY_LIMIT: usize = 128;
const TEXT_LIMIT: usize = 255;
const AMOUNT_SCALE: u32 = 8;
const EXTERNAL_ID_LIMIT: usize = 255;

/// Bank sidecar providers whose EUR transactions are imported through [`import`].
///
/// [`is_sidecar_key`] derives its recognised prefixes from [`SidecarProvider::ALL`], so a new
/// sidecar cannot pass a prefix to [`import`] without also being recognised here and in
/// `bank_import`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidecarProvider {
    Bnp,
    Bourso,
    Revolut,
    PremiereBrique,
    Bienpreter,
}

impl SidecarProvider {
    pub const ALL: &'static [Self] = &[
        Self::Bnp,
        Self::Bourso,
        Self::Revolut,
        Self::PremiereBrique,
        Self::Bienpreter,
    ];

    pub const fn key_prefix(self) -> &'static str {
        match self {
            Self::Bnp => "bnp",
            Self::Bourso => "bourso",
            Self::Revolut => "revolut",
            Self::PremiereBrique => "premiere-brique",
            Self::Bienpreter => "bienpreter",
        }
    }
}

/// Whether `key` carries a sidecar provider prefix (`"bnp:"`, `"bourso:"`, `"revolut:"`,
/// `"premiere-brique:"`, `"bienpreter:"`), derived from [`SidecarProvider::ALL`].
pub fn is_sidecar_key(key: &str) -> bool {
    SidecarProvider::ALL.iter().any(|provider| {
        key.strip_prefix(provider.key_prefix())
            .is_some_and(|rest| rest.starts_with(':'))
    })
}

/// Imports the sidecar rows of an EUR account that are not stored yet; returns how many.
pub async fn import(
    conn: &mut DbHandle<'_>,
    account: &Account,
    rows: &[SidecarTransaction],
    ctx: &CategorizationContext,
    provider: SidecarProvider,
    now: DateTime<Utc>,
) -> sqlx::Result<usize> {
    if rows.is_empty() || currency_of(None, account) != EUR {
        return Ok(0);
    }
    let provider_key_prefix = provider.key_prefix();
    let mut snapshot_ids = HashSet::new();
    for row in rows {
        if let Some(id) = clean_id(row.external_id.as_deref()) {
            snapshot_ids.insert(id.to_owned());
            snapshot_ids.insert(bounded_external_id(id));
        }
    }
    let existing = transactions::synced_for_import(&mut *conn, account.id, None).await?;
    let mut known_keys: HashSet<String> = HashSet::new();
    let mut legacy: HashMap<_, usize> = HashMap::new();
    for row in existing {
        add_if_present(&mut known_keys, row.external_id.as_deref());
        add_if_present(&mut known_keys, row.external_transaction_id.as_deref());
        // Reserve exact matches before consuming any content matches, even if the exact
        // match appears later in the incoming batch.
        if row
            .external_transaction_id
            .as_deref()
            .is_some_and(is_sidecar_key)
            || row
                .external_id
                .as_ref()
                .is_some_and(|id| snapshot_ids.contains(id))
            || row
                .external_transaction_id
                .as_ref()
                .is_some_and(|id| snapshot_ids.contains(id))
        {
            continue;
        }
        let key = (
            row.date,
            normalize_amount(row.amount),
            normalize_description(Some(&row.description)),
        );
        *legacy.entry(key).or_default() += 1;
    }

    let mut occurrences = HashMap::new();
    let mut batch_keys = HashSet::new();
    let mut pending = Vec::new();
    let mut inserted = 0;
    for data in rows {
        let (Some(date), Some(amount)) = (data.date, data.amount) else {
            continue;
        };
        // Number every complete id-less row *before* filtering currencies. A skipped row
        // still occupied a slot in the persisted synthetic keys of earlier versions.
        let source_key = match clean_id(data.external_id.as_deref()) {
            Some(id) => id.to_owned(),
            None => synthetic_key(date, amount, data.description.as_deref(), &mut occurrences),
        };
        // The budget ledger is EUR-only: a foreign exchange leg listed on an EUR pocket would
        // inflate every flow view (#251).
        let currency = currency_of(Some(data), account);
        if currency != EUR {
            continue;
        }
        let external_id = bounded_external_id(&source_key);
        let mut stored_key = format!("{provider_key_prefix}:{source_key}");
        if stored_key.encode_utf16().count() > KEY_LIMIT {
            stored_key = format!("{provider_key_prefix}:{}", sha256_hex(&source_key));
        }
        if !batch_keys.insert(stored_key.clone())
            || known_keys.contains(&external_id)
            || known_keys.contains(&stored_key)
        {
            continue;
        }
        if !legacy.is_empty() {
            let key = (
                date,
                normalize_amount(amount),
                normalize_description(data.description.as_deref()),
            );
            if let Some(count) = legacy.get_mut(&key)
                && *count > 0
            {
                *count -= 1;
                continue;
            }
        }
        let mut row = NewTransaction::new(
            account.id,
            date,
            bounded_text(data.description.as_deref().unwrap_or_default()),
            normalize_amount(amount),
        );
        row.counterparty = data.counterparty.as_deref().map(bounded_text);
        row.external_id = Some(external_id.clone());
        row.external_transaction_id = Some(stored_key.clone());
        row.native_currency = currency;
        categorize::auto_categorize(&mut row, ctx);
        if let Some(hinted) = hinted_category(provider, data.kind.as_deref(), ctx) {
            row.category_id = Some(hinted);
        }
        // A tax LPB withholds is a fee, not a cash leg: transfer pairing, which only retypes
        // deposits and withdrawals, never turns it into a transfer (its category stays). The
        // expense views still count it.
        if matches!(
            provider,
            SidecarProvider::PremiereBrique | SidecarProvider::Bienpreter
        ) && data
            .kind
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("TAX"))
        {
            row.tx_type = Some(TransactionType::Fee);
        }
        // LPB's capital income is gross interest (a repayment's, the wallet's): typed as such, so
        // transfer pairing leaves it in income and the dividend views do not read it.
        if provider == SidecarProvider::PremiereBrique
            && data
                .kind
                .as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("INCOME"))
        {
            row.tx_type = Some(TransactionType::Interest);
        }
        // A move to or from an LPB loan has no other side to pair with (the loan's account holds
        // no transactions): kept out of transfer pairing, which skips budget-neutral rows.
        if matches!(
            provider,
            SidecarProvider::PremiereBrique | SidecarProvider::Bienpreter
        ) && data
            .kind
            .as_deref()
            .is_some_and(|k| k.eq_ignore_ascii_case("LOAN"))
        {
            row.budget_neutral = true;
        }
        pending.push(row);
        inserted += 1;
        if pending.len() == transactions::INSERT_BATCH_SIZE {
            transactions::insert_batch(conn, &pending, now).await?;
            pending.clear();
        }
        known_keys.insert(external_id);
        known_keys.insert(stored_key);
    }
    transactions::insert_batch(conn, &pending, now).await?;
    Ok(inserted)
}

/// The category a sidecar's own row kind settles, over the member's rules, as for Revolut: a move
/// between the member's own accounts (a Revolut transfer; an LPB top-up, subscription or capital
/// coming back) is not spending; a tax LPB withholds on a repayment is a tax; LPB interest is
/// capital income. None when the member has no such category, or for any other kind.
fn hinted_category(
    provider: SidecarProvider,
    kind: Option<&str>,
    ctx: &CategorizationContext,
) -> Option<i64> {
    let kind = kind?;
    let (slug, category_kind) = match provider {
        SidecarProvider::Revolut
        | SidecarProvider::PremiereBrique
        | SidecarProvider::Bienpreter
            if kind.eq_ignore_ascii_case("TRANSFER") =>
        {
            (TRANSFER_SLUG, CategoryKind::Transfer)
        }
        SidecarProvider::PremiereBrique | SidecarProvider::Bienpreter
            if kind.eq_ignore_ascii_case("LOAN") =>
        {
            (TRANSFER_SLUG, CategoryKind::Transfer)
        }
        SidecarProvider::PremiereBrique | SidecarProvider::Bienpreter
            if kind.eq_ignore_ascii_case("TAX") =>
        {
            (TAX_SLUG, CategoryKind::Expense)
        }
        SidecarProvider::PremiereBrique | SidecarProvider::Bienpreter
            if kind.eq_ignore_ascii_case("INCOME") =>
        {
            (CAPITAL_INCOME_SLUG, CategoryKind::Income)
        }
        _ => return None,
    };
    ctx.categories_by_slug
        .get(slug)
        .filter(|c| c.kind == category_kind)
        .map(|c| c.id)
}

fn currency_of(data: Option<&SidecarTransaction>, account: &Account) -> String {
    let currency = data
        .and_then(|d| d.currency.as_deref())
        .filter(|c| !java_is_blank(c))
        .unwrap_or(&account.currency);
    if java_is_blank(currency) {
        EUR.to_owned()
    } else {
        java_trim(currency).to_uppercase()
    }
}

fn normalize_description(description: Option<&str>) -> String {
    let bounded = bounded_text(description.unwrap_or_default());
    collapse_whitespace(java_trim(&bounded)).to_lowercase()
}

fn normalize_amount(amount: Decimal) -> Decimal {
    set_scale(amount, AMOUNT_SCALE, HALF_UP)
}

fn clean_id(id: Option<&str>) -> Option<&str> {
    id.filter(|id| !java_is_blank(id))
}

fn bounded_external_id(id: &str) -> String {
    if id.chars().count() <= EXTERNAL_ID_LIMIT {
        id.to_owned()
    } else {
        sha256_hex(id)
    }
}

fn bounded_text(value: &str) -> String {
    value.chars().take(TEXT_LIMIT).collect()
}

fn add_if_present(target: &mut HashSet<String>, key: Option<&str>) {
    if let Some(key) = key.filter(|k| !java_is_blank(k)) {
        target.insert(key.to_owned());
    }
}

/// A content key for a row without an id, numbered by how many identical id-less rows precede
/// it in the batch, so two real identical payments stay two rows.
fn synthetic_key(
    date: NaiveDate,
    amount: Decimal,
    description: Option<&str>,
    occurrences: &mut HashMap<(NaiveDate, Decimal, String), usize>,
) -> String {
    let amount = normalize_amount(amount);
    let description = normalize_description(description);
    let fingerprint = sha256_hex(&format!("{date}|{}|{description}", amount.normalize()));
    let occurrence = occurrences.entry((date, amount, description)).or_default();
    let key = format!("missing:{fingerprint}:{occurrence}");
    *occurrence += 1;
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sidecar_provider_is_listed_in_all_and_recognised_by_is_sidecar_key() {
        let mut seen = HashSet::new();
        for &provider in SidecarProvider::ALL {
            let variant_id = match provider {
                SidecarProvider::Bnp => 0,
                SidecarProvider::Bourso => 1,
                SidecarProvider::Revolut => 2,
                SidecarProvider::PremiereBrique => 3,
                SidecarProvider::Bienpreter => 4,
            };
            assert!(seen.insert(variant_id), "duplicate entry for {provider:?}");
            let prefix = provider.key_prefix();
            assert!(!prefix.is_empty());
            assert!(!prefix.contains(':'));
            assert!(
                is_sidecar_key(&format!("{prefix}:op-1")),
                "expected {prefix}:op-1 to be recognised"
            );
            assert!(
                is_sidecar_key(&format!("{prefix}:missing:abcdef:0")),
                "expected synthetic key for {prefix} to be recognised"
            );
        }
        assert_eq!(seen.len(), 5);
    }

    #[test]
    fn is_sidecar_key_rejects_non_sidecar_and_partial_prefix_keys() {
        for key in [
            "",
            "bnp",
            "bnp_123",
            "bnp_123:op-1",
            "BNP:op-1",
            "bourso",
            "revolut",
            "eb-transaction-1",
            "fp:abcdef0123456789",
            "id:abcdef0123456789",
            ":bnp:op-1",
            "other:bnp:op-1",
        ] {
            assert!(!is_sidecar_key(key), "expected {key:?} not to match");
        }
    }
}
