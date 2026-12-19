//! Resolve the authenticated site's live accounts and exclusions before any writes.

use std::collections::{BTreeMap, HashSet};

use super::{Account, PreparedAccount, SidecarErrorCode, Site, SyncError, error};
use crate::ledger::cic::AccountKey;

#[derive(Default)]
pub(super) struct SiteAccounts {
    pub live: BTreeMap<String, Account>,
    pub excluded: HashSet<String>,
}

impl SiteAccounts {
    pub fn resolve(
        rows: Vec<Account>,
        bank: Site,
        listed: &[PreparedAccount],
    ) -> Result<Self, SyncError> {
        let ambiguous = || {
            error(
                SidecarErrorCode::InvalidData,
                "Ambiguous CIC account identity",
            )
        };
        let mut accounts = Self::default();
        for account in rows {
            let Some(key) = account
                .external_account_id
                .as_deref()
                .and_then(|id| AccountKey::stored(id, account.provider.as_deref()))
            else {
                continue;
            };
            let Some(site) = key.site else {
                if listed.iter().any(|a| a.number == key.number) {
                    return Err(ambiguous());
                }
                continue;
            };
            if site != bank {
                continue;
            }
            let number = key.number.to_owned();
            if account.deleted_at.is_some() || account.is_manual {
                accounts.excluded.insert(number);
            } else if accounts.live.insert(number, account).is_some() {
                // Both the legacy and the upgraded row may have history. Never merge them.
                return Err(ambiguous());
            }
        }
        Ok(accounts)
    }
}
