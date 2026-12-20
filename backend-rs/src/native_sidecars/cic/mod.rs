//! In-process CIC and Crédit Mutuel connector for current and savings account balances.
//! The two banks use the same platform on separate hosts.
//!
//! Endpoints:
//! - `GET /health` -> `{"status": "ok"}`
//! - `POST /initiate` `{login, password, sessionState?, unattended?}`
//! - `POST /complete` `{processId, code?}`
//! - `POST /accounts` `{sessionState}` -> `[{externalId, name, type, balanceEur, snapshotComplete}]`
//! - `POST /accounts/listing` `{sessionState}` -> `{accounts: [...], categoriesRead: ["CHECKING"|"SAVINGS"]}`
//!
//! Every `POST` body takes an optional `bank`, `"CIC"` (the default) or `"CREDIT_MUTUEL"`: the
//! site the request is for.

pub mod parser;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use http::{Method, StatusCode};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use url::Url;

use super::euro_info::{
    APP_VALIDATION_POLL_SECONDS, APP_VALIDATION_TIMEOUT_SECONDS, EuroInfoClient, Site,
    UpstreamError,
};
use super::{NativeSidecar, NativeSidecarError};
use parser::{AccountsFormatError, AccountsListing, Category, parse_accounts_listing};

pub const DEFAULT_BASE_URL: &str = "https://www.cic.fr";
pub const CREDIT_MUTUEL_BASE_URL: &str = "https://www.creditmutuel.fr";
pub const BANK_CIC: &str = "CIC";
pub const BANK_CREDIT_MUTUEL: &str = "CREDIT_MUTUEL";
pub const LOGIN_PATH: &str = "/fr/authentification.html";
pub const ACCOUNTS_PATH: &str = "/fr/banque/comptes-et-contrats.html";
pub const DEFAULT_STATE_PATH: &str = "/fr/banque/async/otp/SOSD_OTP_GetTransactionState.htm";
pub const DEFAULT_CANCEL_PATH: &str = "/fr/banque/async/otp/SOSD_OTP_CancelTransaction.htm";

pub const FORMAT_CHANGED: &str = "UPSTREAM_FORMAT_CHANGED";
const MAX_CONCURRENT_PARSES: usize = 2;

const ACTION_NEEDED_MARKERS: &[&str] = &[
    "conditions-generales",
    "paci_wsd_pdta",
    "residencefiscale",
    "migr_gestion_pouvoirs",
];
const CIC_SKIP_PHRASES: &[&str] = &["passer cette etape", "passer cette étape", "plus tard"];

pub fn default_site(base_url: Url) -> Site {
    Site {
        name: "CIC",
        base_url,
        login_path: LOGIN_PATH,
        logged_in_marker: "deconnexion/deconnexion.cgi",
        action_needed_path_markers: ACTION_NEEDED_MARKERS,
        skip_phrases: CIC_SKIP_PHRASES,
        postpone_button: Some("_FID_DoStopPaciAndRemind"),
        default_state_path: Some(DEFAULT_STATE_PATH),
        default_cancel_path: Some(DEFAULT_CANCEL_PATH),
        replayed_cookies: None,
        unreadable_poll_expires: false,
        app_validation_timeout: Duration::from_secs(APP_VALIDATION_TIMEOUT_SECONDS),
        app_validation_poll: Duration::from_secs(APP_VALIDATION_POLL_SECONDS),
    }
}

/// Crédit Mutuel's site: CIC's pages and paths under its own host.
pub fn credit_mutuel_site(base_url: Url) -> Site {
    Site {
        name: "Crédit Mutuel",
        ..default_site(base_url)
    }
}

/// One client per site: a pending second factor and a session belong to the site they started on.
pub struct NativeCic {
    cic: EuroInfoClient,
    credit_mutuel: EuroInfoClient,
    parse_slots: Arc<Semaphore>,
}

impl Default for NativeCic {
    fn default() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL.parse().expect("static bank URL"))
    }
}

impl NativeCic {
    pub fn with_base_url(base_url: Url) -> Self {
        Self::with_site(default_site(base_url))
    }

    pub fn with_base_urls(cic: Url, credit_mutuel: Url) -> Self {
        Self::with_sites(default_site(cic), credit_mutuel_site(credit_mutuel))
    }

    pub fn with_site(site: Site) -> Self {
        Self::with_sites(
            site,
            credit_mutuel_site(
                CREDIT_MUTUEL_BASE_URL
                    .parse()
                    .expect("static Crédit Mutuel URL"),
            ),
        )
    }

    pub fn with_sites(cic: Site, credit_mutuel: Site) -> Self {
        Self {
            cic: EuroInfoClient::new(cic),
            credit_mutuel: EuroInfoClient::new(credit_mutuel),
            parse_slots: Arc::new(Semaphore::new(MAX_CONCURRENT_PARSES)),
        }
    }

    /// The client of the body's `bank`, which is taken out: the routes refuse unknown fields.
    fn client_of(&self, body: &mut Value) -> Result<&EuroInfoClient, NativeSidecarError> {
        let bank = body
            .as_object_mut()
            .and_then(|fields| fields.remove("bank"));
        match bank.as_ref().map(Value::as_str) {
            None => Ok(&self.cic),
            Some(Some(BANK_CIC)) => Ok(&self.cic),
            Some(Some(BANK_CREDIT_MUTUEL)) => Ok(&self.credit_mutuel),
            Some(_) => Err(NativeSidecarError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_DATA",
            )),
        }
    }

    /// The parser scans a whole page, up to 16 MiB. Keep CPU work off Tokio's async workers.
    /// The blocking task owns its permit even if the request times out while it runs.
    async fn parse_listing(
        &self,
        site: &'static str,
        page: String,
    ) -> Result<AccountsListing, NativeSidecarError> {
        let unavailable =
            || NativeSidecarError::new(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR");
        let slot = self
            .parse_slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| unavailable())?;
        tokio::task::spawn_blocking(move || {
            let _slot = slot;
            parse_accounts_listing(&page)
        })
        .await
        .map_err(|_| unavailable())?
        .map_err(|error| {
            // A bank can put a holder's name or account number in a table caption.
            let reason = match error {
                AccountsFormatError::UnknownCategory(_) => {
                    "An account table has an unrecognized category".to_owned()
                }
                other => other.to_string(),
            };
            tracing::warn!("{site} accounts rejected (code={FORMAT_CHANGED}): {reason}");
            UpstreamError::new(FORMAT_CHANGED, reason).into_sidecar_error()
        })
    }

    async fn read_accounts(
        &self,
        euro: &EuroInfoClient,
        body: Value,
    ) -> Result<AccountsResponse, NativeSidecarError> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Req {
            session_state: String,
        }
        let req: Req = serde_json::from_value(body)
            .map_err(|_| NativeSidecarError::new(StatusCode::BAD_REQUEST, "INVALID_DATA"))?;
        if req.session_state.len() < 2 || req.session_state.len() > 2_000_000 {
            return Err(NativeSidecarError::new(
                StatusCode::BAD_REQUEST,
                "INVALID_DATA",
            ));
        }

        let site = euro.site().name;
        let (client, jar) = euro.new_session_client()?;
        jar.restore_json(&req.session_state, "INVALID_DATA")?;

        let page = euro.fetch_page(&client, ACCOUNTS_PATH, "Accounts").await?;
        let AccountsListing {
            accounts: parsed,
            skipped_categories: skipped,
            categories_read,
        } = self.parse_listing(site, page).await?;
        if !skipped.is_empty() {
            tracing::info!(
                count = skipped.len(),
                "{site}: skipped out-of-scope categories"
            );
        }
        if parsed.is_empty() {
            return Err(UpstreamError::new(
                "PORTFOLIO_INCOMPLETE",
                "No current or savings account on the page",
            )
            .into_sidecar_error());
        }

        let mut accounts = Vec::with_capacity(parsed.len());
        for a in parsed {
            let external_id = format!("cic_{}", a.id);
            if a.id.is_empty()
                || external_id.chars().count() > 100
                || a.name.is_empty()
                || a.name.chars().count() > 200
            {
                return Err(NativeSidecarError::new(
                    StatusCode::BAD_GATEWAY,
                    "INVALID_DATA",
                ));
            }
            accounts.push(AccountPayload {
                external_id,
                name: a.name,
                account_type: a.account_type,
                balance_eur: a.balance_eur,
                snapshot_complete: true,
            });
        }

        Ok(AccountsResponse {
            accounts,
            categories_read,
        })
    }
}

#[async_trait]
impl NativeSidecar for NativeCic {
    async fn call(
        &self,
        method: Method,
        path: &str,
        mut body: Value,
    ) -> Result<Value, NativeSidecarError> {
        if (&method, path) == (&Method::GET, "/health") {
            return Ok(json!({ "status": "ok" }));
        }
        if !matches!(
            (&method, path),
            (
                &Method::POST,
                "/initiate" | "/complete" | "/accounts" | "/accounts/listing"
            )
        ) {
            return Err(NativeSidecarError::new(StatusCode::NOT_FOUND, "Not Found"));
        }
        let euro = self.client_of(&mut body)?;
        match path {
            "/initiate" => euro.handle_initiate(body).await,
            "/complete" => euro.handle_complete(body).await,
            "/accounts" => {
                let listing = self.read_accounts(euro, body).await?;
                Ok(serde_json::to_value(listing.accounts).expect("serialize CIC accounts"))
            }
            _ => {
                let listing = self.read_accounts(euro, body).await?;
                Ok(serde_json::to_value(listing).expect("serialize CIC listing"))
            }
        }
    }
}

// ─── Contract payloads ──────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountPayload {
    pub external_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub account_type: &'static str,
    pub balance_eur: Decimal,
    pub snapshot_complete: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountsResponse {
    pub accounts: Vec<AccountPayload>,
    pub categories_read: Vec<Category>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_two_sites_share_the_parser_limit_and_release_slots_on_error() {
        let connector = NativeCic::default();
        let held = connector
            .parse_slots
            .acquire_many(MAX_CONCURRENT_PARSES as u32)
            .await
            .unwrap();
        let parse = connector.parse_listing("Crédit Mutuel", "<html>".into());
        tokio::pin!(parse);
        assert!(futures::poll!(&mut parse).is_pending());
        drop(held);
        assert_eq!(parse.await.unwrap_err().detail, FORMAT_CHANGED);
        assert_eq!(
            connector.parse_slots.available_permits(),
            MAX_CONCURRENT_PARSES
        );
    }
}
