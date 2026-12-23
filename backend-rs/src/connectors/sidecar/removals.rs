//! Removed connections, so a sign-in the bank was still answering does not bring one back.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::db::DbTx;

/// By bank, as its connection is named in the database, or by source or exchange for a connection
/// made with a token, and member.
type Connections = HashMap<(&'static str, i64), Connection>;

/// Sign-ins a member can leave waiting for a code; past that, the oldest is forgotten.
const MAX_WAITING: usize = 20;

#[derive(Default)]
struct Connection {
    removals: u64,
    /// The sign-ins that wait for a code since the last removal, by the sidecar's process id.
    waiting: VecDeque<String>,
}

/// How many times each member's connection to a bank was removed since the server started. In
/// memory on purpose: the requests it is compared with do not survive a restart either.
#[derive(Default)]
pub struct Removals {
    connections: Mutex<Connections>,
    storing: tokio::sync::Mutex<()>,
}

/// A sign-in as it started, before the bank was asked: storing its session needs it.
#[derive(Debug, Clone, Copy)]
pub struct SignIn {
    removals: u64,
}

impl Removals {
    fn connections(&self) -> MutexGuard<'_, Connections> {
        let connections = self.connections.lock();
        connections.unwrap_or_else(PoisonError::into_inner)
    }

    pub fn sign_in(&self, bank: &'static str, member_id: i64) -> SignIn {
        let connections = self.connections();
        let connection = connections.get(&(bank, member_id));
        SignIn {
            removals: connection.map_or(0, |c| c.removals),
        }
    }

    /// Keeps a sign-in whose code comes with another request, for `resume`. One the connection was
    /// removed under is not worth keeping.
    pub fn wait_for_code(
        &self,
        bank: &'static str,
        member_id: i64,
        process_id: &str,
        sign_in: SignIn,
    ) {
        let mut connections = self.connections();
        let connection = connections.entry((bank, member_id)).or_default();
        if connection.removals == sign_in.removals {
            connection.waiting.push_back(process_id.to_owned());
            if connection.waiting.len() > MAX_WAITING {
                connection.waiting.pop_front();
            }
        }
    }

    /// The sign-in `process_id` started, so a removal since that first request counts too. One it
    /// does not know was started before any removal counted here, or before a restart.
    pub fn resume(&self, bank: &'static str, member_id: i64, process_id: &str) -> SignIn {
        let connections = self.connections();
        let connection = connections.get(&(bank, member_id));
        let waiting = connection.filter(|c| c.waiting.iter().any(|id| id == process_id));
        SignIn {
            removals: waiting.map_or(0, |c| c.removals),
        }
    }

    /// Records a removal. Call it inside the removal's transaction, before the statement that
    /// deletes the session: a sign-in either committed before this returns, and that statement
    /// deletes what it stored, or reads this removal and stores nothing.
    pub async fn record(&self, bank: &'static str, member_id: i64) {
        let _storing = self.storing.lock().await;
        let mut connections = self.connections();
        let connection = connections.entry((bank, member_id)).or_default();
        connection.removals += 1;
        connection.waiting.clear();
    }

    /// Hold it from `removed_since` to the commit that stores the session, with nothing but that
    /// commit in between: no removal is recorded meanwhile.
    pub async fn storing(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.storing.lock().await
    }

    /// Commits the transaction that stores a connection, unless it was removed since `sign_in`:
    /// nothing is stored then. Whether it was stored.
    pub async fn commit_unless_removed(
        &self,
        tx: DbTx<'_>,
        sign_in: SignIn,
        bank: &'static str,
        member_id: i64,
    ) -> sqlx::Result<bool> {
        let _storing = self.storing().await;
        if self.removed_since(sign_in, bank, member_id) {
            tx.rollback().await?;
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    pub fn removed_since(&self, sign_in: SignIn, bank: &'static str, member_id: i64) -> bool {
        self.sign_in(bank, member_id).removals != sign_in.removals
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_removal_waits_for_a_sign_in_that_is_being_stored() {
        let removals = Removals::default();
        let sign_in = removals.sign_in("BOURSO", 1);
        let storing = removals.storing().await;
        assert!(!removals.removed_since(sign_in, "BOURSO", 1));
        let mut record = std::pin::pin!(removals.record("BOURSO", 1));
        let early = tokio::time::timeout(Duration::from_millis(20), record.as_mut()).await;
        assert!(early.is_err(), "the sign-in checked, and has yet to commit");
        drop(storing);
        record.await;
        assert!(removals.removed_since(sign_in, "BOURSO", 1));
        let other = removals.sign_in("BOURSO", 2);
        assert!(!removals.removed_since(other, "BOURSO", 2));
    }

    #[tokio::test]
    async fn a_removal_between_the_password_and_the_code_counts() {
        let removals = Removals::default();
        let removed = |process_id: &str| {
            let sign_in = removals.resume("BOURSO", 1, process_id);
            removals.removed_since(sign_in, "BOURSO", 1)
        };
        let password = removals.sign_in("BOURSO", 1);
        removals.wait_for_code("BOURSO", 1, "p-1", password);
        removals.wait_for_code("BOURSO", 1, "p-2", password);
        assert!(!removed("p-1") && !removed("p-2"));
        assert!(!removed("from-before-a-restart"));
        removals.record("BOURSO", 1).await;
        assert!(removed("p-1") && removed("p-2"));
        removals.wait_for_code("BOURSO", 1, "p-3", password);
        assert!(removed("p-3"), "the bank answered after the removal");

        // Signing in again after the removal is a new choice.
        let again = removals.sign_in("BOURSO", 1);
        removals.wait_for_code("BOURSO", 1, "p-4", again);
        assert!(!removed("p-4") && removed("p-1"));
    }
}
