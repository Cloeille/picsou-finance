//! Logins waiting for their second factor, held in memory as Java's CmesSyncService and
//! CicSyncService do: the typed credentials are kept until /complete so the session can store
//! them, and a disconnect bumps the member's generation so a login racing it cannot resurrect it.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard, OwnedMutexGuard};
use zeroize::Zeroize;

/// A choice that must survive mobile or SMS confirmation without being sent to the bank.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoginSite {
    Cic {
        bank: crate::ledger::cic::Site,
        select_accounts: bool,
    },
    Cmes(CmesSite),
}

/// The employee savings connector defaults to Crédit Mutuel, the banking connector to CIC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmesSite {
    CreditMutuel,
    Cic,
}

#[derive(Clone)]
pub struct Pending {
    pub login: String,
    pub password: String,
    /// The site the login is for, on a connector that serves several (CIC and Crédit Mutuel).
    pub site: Option<LoginSite>,
    pub expires_at: DateTime<Utc>,
    pub member_id: i64,
    pub generation: u64,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.login.zeroize();
        self.password.zeroize();
    }
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("member_id", &self.member_id)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct Inner {
    pending: HashMap<String, Pending>,
    generations: HashMap<i64, u64>,
}

#[derive(Default)]
pub struct PendingLogins {
    inner: std::sync::Mutex<Inner>,
    /// sessionWriteLock: serializes a session write with a disconnect of the same bank.
    write: Arc<AsyncMutex<()>>,
}

impl PendingLogins {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub async fn write_lock(&self) -> MutexGuard<'_, ()> {
        self.write.lock().await
    }

    pub async fn write_lock_owned(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.write).lock_owned().await
    }

    pub fn generation(&self, member_id: i64) -> u64 {
        self.inner()
            .generations
            .get(&member_id)
            .copied()
            .unwrap_or(0)
    }

    pub fn evict_expired(&self, now: DateTime<Utc>) -> usize {
        let mut inner = self.inner();
        let before = inner.pending.len();
        inner.pending.retain(|_, p| p.expires_at > now);
        before - inner.pending.len()
    }

    pub fn put(&self, process_id: String, pending: Pending) {
        self.inner().pending.insert(process_id, pending);
    }

    pub fn get(&self, process_id: &str) -> Option<Pending> {
        self.inner().pending.get(process_id).cloned()
    }

    pub fn remove(&self, process_id: &str) {
        self.inner().pending.remove(process_id);
    }

    pub fn member_process_ids(&self, member_id: i64) -> Vec<String> {
        self.inner()
            .pending
            .iter()
            .filter(|(_, p)| p.member_id == member_id)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// A disconnect: bumps the generation and drops the member's pending logins.
    pub fn forget_member(&self, member_id: i64) {
        let mut inner = self.inner();
        *inner.generations.entry(member_id).or_insert(0) += 1;
        inner.pending.retain(|_, p| p.member_id != member_id);
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, TimeZone};

    use super::*;

    #[test]
    fn evict_expired_drops_entries_at_or_past_expiry_and_keeps_live_ones() {
        let logins = PendingLogins::default();
        let t0 = Utc.with_ymd_and_hms(2026, 6, 1, 10, 0, 0).unwrap();
        logins.put(
            "expired".to_owned(),
            Pending {
                login: "alice".to_owned(),
                password: "secret".to_owned(),
                site: None,
                expires_at: t0 + TimeDelta::seconds(600),
                member_id: 1,
                generation: 0,
            },
        );
        logins.put(
            "fresh".to_owned(),
            Pending {
                login: "bob".to_owned(),
                password: "secret".to_owned(),
                site: None,
                expires_at: t0 + TimeDelta::seconds(601),
                member_id: 2,
                generation: 0,
            },
        );

        assert_eq!(logins.evict_expired(t0 + TimeDelta::seconds(600)), 1);
        assert!(logins.get("expired").is_none());
        assert!(logins.get("fresh").is_some());
    }
}
