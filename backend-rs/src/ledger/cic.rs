//! The key shared by CIC import and account restoration. Never guess a legacy key's bank
//! from the member's current connection.

use super::{model::Account, providers};

pub const PREFIX: &str = "cic_";

/// Older forms left the manual flag on imported rows, including a peer loan
/// converted back to a checking account. Preserve genuinely hand-kept balances.
pub(crate) fn tracks_balance(account: &Account) -> bool {
    !account.is_manual || (account.last_synced_at.is_some() && !account.is_kept_by_hand())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    Cic,
    CreditMutuel,
}

impl Site {
    pub fn provider(self) -> &'static str {
        match self {
            Self::Cic => providers::CIC,
            Self::CreditMutuel => providers::CREDIT_MUTUEL,
        }
    }

    fn prefix(self) -> &'static str {
        match self {
            Self::Cic => "cic_cic_",
            Self::CreditMutuel => "cic_credit_mutuel_",
        }
    }

    pub fn account_id(self, number: &str) -> String {
        format!("{}{number}", self.prefix())
    }
}

pub struct AccountKey<'a> {
    pub site: Option<Site>,
    pub number: &'a str,
}

impl<'a> AccountKey<'a> {
    pub fn stored(id: &'a str, provider: Option<&str>) -> Option<Self> {
        let legacy = id.strip_prefix(PREFIX)?;
        for site in [Site::Cic, Site::CreditMutuel] {
            if let Some(number) = id.strip_prefix(site.prefix()) {
                return Some(Self {
                    site: Some(site),
                    number,
                });
            }
        }
        let site = match provider {
            Some(providers::CIC) => Some(Site::Cic),
            Some(providers::CREDIT_MUTUEL) => Some(Site::CreditMutuel),
            _ => None,
        };
        Some(Self {
            site,
            number: legacy,
        })
    }

    /// Two histories with the same number can coexist only when the banks are distinct.
    pub fn conflicts_with(&self, other: Self) -> bool {
        self.number == other.number
            && (self.site.is_none() || other.site.is_none() || self.site == other.site)
    }
}
