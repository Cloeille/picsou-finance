//! ConnectionLocks: take the connector's first lock before deleting one of its accounts.

use crate::db::DbHandle;
use async_trait::async_trait;

use super::members;
use super::sidecar::SidecarBank;
use crate::error::AppResult;

/// The connection an account came from, when its deletion must serialize with that sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockedConnection {
    Cic,
    Corum,
    Fortuneo,
    Ibkr,
    Louve,
    PremiereBrique,
    Yomoni,
}

#[async_trait]
pub trait ConnectionLocks: Send + Sync {
    /// lockMemberForAccountDeletion: joins the caller's transaction; held until it ends.
    async fn lock_member_for_account_deletion(
        &self,
        conn: &mut DbHandle<'_>,
        connection: LockedConnection,
        member_id: i64,
    ) -> AppResult<()>;
}

/// Most connectors serialize on the member. CIC locks the member's session first.
#[derive(Debug, Clone, Copy, Default)]
pub struct MemberRowLock;

#[async_trait]
impl ConnectionLocks for MemberRowLock {
    async fn lock_member_for_account_deletion(
        &self,
        conn: &mut DbHandle<'_>,
        connection: LockedConnection,
        member_id: i64,
    ) -> AppResult<()> {
        if connection == LockedConnection::Cic {
            // Selection and sync both lock session -> accounts. The last deletion
            // also deletes the session and would otherwise take these in reverse.
            let _: Option<i64> = crate::db::query_scalar(
                "SELECT id FROM sidecar_session WHERE bank = $1 AND member_id = $2 FOR UPDATE",
            )
            .bind(SidecarBank::Cic.as_str())
            .bind(member_id)
            .fetch_optional(&mut *conn)
            .await?;
            return Ok(());
        }
        members::lock_or_throw(conn, member_id).await?;
        Ok(())
    }
}
