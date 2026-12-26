//! PersistentSessionService: rotating "Remember Me" tokens with theft detection and a grace
//! window for concurrent tabs. The cookie is "<series uuid>:<token>"; only the token's SHA-256
//! is stored.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use rand::RngExt;
use sha2::{Digest, Sha256, Sha512};
use uuid::Uuid;

use crate::AppState;
use crate::auth::users::AppUser;
use crate::db::{DbExec, DbFromRow};

const RAW_TOKEN_BYTES: usize = 64;

#[derive(Debug, Clone, DbFromRow)]
pub struct PersistentSession {
    pub id: i64,
    pub series_id: Uuid,
    pub token_hash: String,
    pub previous_token_hash: Option<String>,
    pub previous_token_at: Option<DateTime<Utc>>,
    pub user_id: i64,
    pub user_agent: Option<String>,
    pub ip_prefix: Option<String>,
    pub trusted_for_2fa: bool,
    pub created_at: DateTime<Utc>,
    pub last_used_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub sso_authenticated_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TokenMatch {
    Current,
    PreviousInGrace,
    None,
}

impl PersistentSession {
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.revoked_at.is_none() && self.expires_at > now
    }

    fn match_token(&self, token: &str, now: DateTime<Utc>, grace: chrono::Duration) -> TokenMatch {
        let presented = sha256_hex(token);
        if constant_time_eq(&presented, &self.token_hash) {
            return TokenMatch::Current;
        }
        if let (Some(previous), Some(at)) = (&self.previous_token_hash, self.previous_token_at)
            && now <= at + grace
            && constant_time_eq(&presented, previous)
        {
            return TokenMatch::PreviousInGrace;
        }
        TokenMatch::None
    }
}

fn rotation_grace(state: &AppState) -> chrono::Duration {
    chrono::Duration::from_std(state.config.persistent_session_rotation_grace).unwrap_or_default()
}

const COLUMNS: &str = "id, series_id, token_hash, previous_token_hash, previous_token_at, user_id, user_agent, \
    ip_prefix, trusted_for_2fa, created_at, last_used_at, expires_at, sso_authenticated_at, revoked_at";

pub fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn generate_token() -> String {
    let mut buf = [0u8; RAW_TOKEN_BYTES];
    rand::rng().fill(&mut buf[..]);
    URL_SAFE_NO_PAD.encode(buf)
}

/// The token `token` rotates to. Deriving it from the outgoing token and the server's secret gives
/// every request of a burst the same successor, although only hashes are stored; without the
/// secret, a stolen token does not reveal the next one.
fn successor_token(secret: &str, series: Uuid, token: &str) -> String {
    let mut mac =
        Hmac::<Sha512>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key length");
    mac.update(format!("persistent-token-successor:{series}:{token}").as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// (series, token) from a cookie value; None when malformed.
pub fn parse_cookie(value: &str) -> Option<(Uuid, &str)> {
    let idx = value.find(':')?;
    if idx == 0 || idx == value.len() - 1 {
        return None;
    }
    Some((Uuid::parse_str(&value[..idx]).ok()?, &value[idx + 1..]))
}

pub fn series_from_cookie(value: &str) -> Option<Uuid> {
    parse_cookie(value).map(|(series, _)| series)
}

/// The first three IPv4 octets ("a.b.c."), or the first four non-empty IPv6 hextets.
pub fn ip_prefix(remote: &str) -> Option<String> {
    if remote.trim().is_empty() {
        return None;
    }
    if remote.contains('.') {
        let dots: Vec<usize> = remote.match_indices('.').map(|(i, _)| i).take(3).collect();
        return Some(match dots.get(2) {
            Some(third) => remote[..=*third].to_owned(),
            None => remote.to_owned(),
        });
    }
    let mut out = String::new();
    let mut kept = 0;
    for part in remote.split(':') {
        if !out.is_empty() {
            out.push(':');
        }
        out.push_str(part);
        if !part.is_empty() {
            kept += 1;
        }
        if kept >= 4 {
            break;
        }
    }
    Some(out)
}

fn truncate(value: Option<&str>, max: usize) -> Option<String> {
    value.map(|v| {
        let units: Vec<u16> = v.encode_utf16().collect();
        if units.len() <= max {
            v.to_owned()
        } else {
            String::from_utf16_lossy(&units[..max])
        }
    })
}

pub struct Issued {
    pub cookie_value: String,
    pub session: PersistentSession,
}

pub async fn issue(
    state: &AppState,
    user: &AppUser,
    trusted_for_2fa: bool,
    user_agent: Option<&str>,
    remote_addr: &str,
    sso_authenticated_at: Option<DateTime<Utc>>,
) -> Result<Issued, sqlx::Error> {
    let series = Uuid::new_v4();
    let token = generate_token();
    let now = state.clock.now();
    let expires = now
        + chrono::Duration::from_std(state.config.persistent_session_expiry).unwrap_or_default();
    let session: PersistentSession = crate::db::query_as(&format!(
        "INSERT INTO persistent_session (series_id, token_hash, user_id, user_agent, ip_prefix, trusted_for_2fa, \
         sso_authenticated_at, created_at, last_used_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $9) \
         RETURNING {COLUMNS}"
    ))
    .bind(series)
    .bind(sha256_hex(&token))
    .bind(user.id)
    .bind(truncate(user_agent, 255))
    .bind(ip_prefix(remote_addr))
    .bind(trusted_for_2fa)
    .bind(sso_authenticated_at)
    .bind(now)
    .bind(expires)
    .fetch_one(&state.db)
    .await?;
    Ok(Issued {
        cookie_value: format!("{series}:{token}"),
        session,
    })
}

pub struct Restored {
    /// None when the browser must keep the cookie it has or is about to receive.
    pub cookie_value: Option<String>,
    pub session: PersistentSession,
}

/// Validates the cookie under a row lock. The current token rotates to its successor; the previous
/// one, within the grace window, is answered with that same successor and rotates nothing. Any
/// other token revokes the whole series.
pub async fn validate_and_rotate(
    state: &AppState,
    cookie: &str,
) -> Result<Option<Restored>, sqlx::Error> {
    let Some((series, token)) = parse_cookie(cookie) else {
        return Ok(None);
    };
    let mut tx = state.db.begin().await?;
    let found: Option<PersistentSession> = crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM persistent_session WHERE series_id = $1 FOR UPDATE"
    ))
    .bind(series)
    .fetch_optional(&mut tx)
    .await?;
    let Some(mut session) = found else {
        return Ok(None);
    };
    let now = state.clock.now();
    if !session.is_active(now) {
        return Ok(None);
    }
    let matched = session.match_token(token, now, rotation_grace(state));
    if matched == TokenMatch::None {
        tracing::warn!(
            "Persistent token theft suspected: series={} user={} — wiping series",
            session.series_id,
            session.user_id
        );
        crate::db::query("UPDATE persistent_session SET revoked_at = $1 WHERE id = $2")
            .bind(now)
            .bind(session.id)
            .execute(&mut tx)
            .await?;
        tx.commit().await?;
        return Ok(None);
    }
    let successor = successor_token(&state.config.jwt.secret, session.series_id, token);
    let successor_hash = sha256_hex(&successor);
    if matched == TokenMatch::Current {
        // Only a genuine rotation arms the grace window; a grace acceptance leaves it anchored.
        session.previous_token_hash = Some(session.token_hash);
        session.previous_token_at = Some(now);
        session.token_hash = successor_hash.clone();
    }
    session.last_used_at = now;
    crate::db::query(
        "UPDATE persistent_session SET token_hash = $1, previous_token_hash = $2, previous_token_at = $3, \
         last_used_at = $4 WHERE id = $5",
    )
    .bind(&session.token_hash)
    .bind(&session.previous_token_hash)
    .bind(session.previous_token_at)
    .bind(now)
    .bind(session.id)
    .execute(&mut tx)
    .await?;
    tx.commit().await?;
    // They differ when the secret changed, or the version did, since the rotation: sending a token
    // the series does not know would sign the browser out at its next restore.
    let cookie_value = constant_time_eq(&successor_hash, &session.token_hash)
        .then(|| format!("{}:{successor}", session.series_id));
    Ok(Some(Restored {
        cookie_value,
        session,
    }))
}

pub async fn find_by_series<'e>(
    db: impl DbExec<'e>,
    series: Uuid,
) -> Result<Option<PersistentSession>, sqlx::Error> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM persistent_session WHERE series_id = $1"
    ))
    .bind(series)
    .fetch_optional(db)
    .await
}

pub async fn list_active_for_user<'e>(
    db: impl DbExec<'e>,
    user_id: i64,
) -> Result<Vec<PersistentSession>, sqlx::Error> {
    crate::db::query_as(&format!(
        "SELECT {COLUMNS} FROM persistent_session WHERE user_id = $1 AND revoked_at IS NULL ORDER BY last_used_at DESC"
    ))
    .bind(user_id)
    .fetch_all(db)
    .await
}

pub async fn revoke_all_for_user(state: &AppState, user_id: i64) -> Result<u64, sqlx::Error> {
    Ok(crate::db::query(
        "UPDATE persistent_session SET revoked_at = $1 WHERE user_id = $2 AND revoked_at IS NULL",
    )
    .bind(state.clock.now())
    .bind(user_id)
    .execute(&state.db)
    .await?
    .rows_affected())
}

pub async fn revoke_all_for_user_except(
    state: &AppState,
    user_id: i64,
    except_id: i64,
) -> Result<u64, sqlx::Error> {
    Ok(crate::db::query(
        "UPDATE persistent_session SET revoked_at = $1 WHERE user_id = $2 AND id <> $3 AND revoked_at IS NULL",
    )
    .bind(state.clock.now())
    .bind(user_id)
    .bind(except_id)
    .execute(&state.db)
    .await?
    .rows_affected())
}

/// Revokes the owner's session; false when it does not exist or belongs to someone else.
pub async fn revoke(state: &AppState, session_id: i64, owner_id: i64) -> Result<bool, sqlx::Error> {
    let found: Option<(i64, Option<DateTime<Utc>>)> =
        crate::db::query_as("SELECT user_id, revoked_at FROM persistent_session WHERE id = $1")
            .bind(session_id)
            .fetch_optional(&state.db)
            .await?;
    match found {
        Some((user_id, _)) if user_id != owner_id => Ok(false),
        Some((_, Some(_))) => Ok(true),
        Some((_, None)) => {
            crate::db::query("UPDATE persistent_session SET revoked_at = $1 WHERE id = $2")
                .bind(state.clock.now())
                .bind(session_id)
                .execute(&state.db)
                .await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

pub async fn revoke_by_series(state: &AppState, series: Uuid) -> Result<(), sqlx::Error> {
    crate::db::query(
        "UPDATE persistent_session SET revoked_at = $1 WHERE series_id = $2 AND revoked_at IS NULL",
    )
    .bind(state.clock.now())
    .bind(series)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Revokes the active persistent session whose secret matches `cookie` (current token or
/// previous token within the rotation grace window). A forged secret is ignored.
pub async fn revoke_by_cookie(state: &AppState, cookie: &str) -> Result<(), sqlx::Error> {
    if let Some(session) = find_verified_active(state, cookie).await? {
        revoke_by_series(state, session.series_id).await?;
    }
    Ok(())
}

pub async fn is_series_active(state: &AppState, series: Uuid) -> Result<bool, sqlx::Error> {
    let now = state.clock.now();
    Ok(find_by_series(&state.db, series)
        .await?
        .is_some_and(|s| s.is_active(now)))
}

/// Looks up the active persistent session whose secret matches `cookie` (current token or
/// previous token within the rotation grace window). Never revokes on mismatch.
pub async fn find_verified_active(
    state: &AppState,
    cookie: &str,
) -> Result<Option<PersistentSession>, sqlx::Error> {
    let Some((series, token)) = parse_cookie(cookie) else {
        return Ok(None);
    };
    let now = state.clock.now();
    let grace = rotation_grace(state);
    Ok(find_by_series(&state.db, series)
        .await?
        .filter(|s| s.is_active(now) && s.match_token(token, now, grace) != TokenMatch::None))
}

/// The cookie's owner, without checking the token: only for "is this left-over cookie the
/// signing-in user's?" decisions, never to grant access.
pub async fn owner_user_id(state: &AppState, cookie: &str) -> Result<Option<i64>, sqlx::Error> {
    let Some(series) = series_from_cookie(cookie) else {
        return Ok(None);
    };
    Ok(find_by_series(&state.db, series).await?.map(|s| s.user_id))
}

pub async fn is_trusted_device_for(
    state: &AppState,
    user_id: i64,
    cookie: &str,
) -> Result<bool, sqlx::Error> {
    Ok(find_verified_active(state, cookie)
        .await?
        .is_some_and(|s| s.user_id == user_id && s.trusted_for_2fa))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session_at(
        now: DateTime<Utc>,
        current: &str,
        previous: Option<(&str, Option<DateTime<Utc>>)>,
    ) -> PersistentSession {
        PersistentSession {
            id: 1,
            series_id: Uuid::nil(),
            token_hash: sha256_hex(current),
            previous_token_hash: previous.map(|(t, _)| sha256_hex(t)),
            previous_token_at: previous.and_then(|(_, at)| at),
            user_id: 1,
            user_agent: None,
            ip_prefix: None,
            trusted_for_2fa: true,
            created_at: now,
            last_used_at: now,
            expires_at: now + chrono::Duration::days(90),
            sso_authenticated_at: None,
            revoked_at: None,
        }
    }

    #[test]
    fn ip_prefix_like_java() {
        assert_eq!(ip_prefix("192.168.1.42").as_deref(), Some("192.168.1."));
        assert_eq!(ip_prefix("0:0:0:0:0:0:0:1").as_deref(), Some("0:0:0:0"));
        assert_eq!(ip_prefix("2001:db8::1").as_deref(), Some("2001:db8::1"));
        assert_eq!(ip_prefix(""), None);
    }

    #[test]
    fn cookie_parsing() {
        assert!(parse_cookie("not-a-uuid:abc").is_none());
        assert!(parse_cookie(":abc").is_none());
        let series = Uuid::new_v4();
        assert_eq!(
            parse_cookie(&format!("{series}:tok")),
            Some((series, "tok"))
        );
        assert!(parse_cookie(&format!("{series}:")).is_none());
    }

    #[test]
    fn a_successor_needs_the_secret_and_the_series() {
        let (secret, other) = (generate_token(), generate_token());
        let series = Uuid::from_u128(1);
        let next = successor_token(&secret, series, "tok");
        assert_eq!(next, successor_token(&secret, series, "tok"));
        assert_ne!(next, successor_token(&other, series, "tok"));
        assert_ne!(next, successor_token(&secret, Uuid::from_u128(2), "tok"));
        assert_ne!(next, successor_token(&secret, series, "tok2"));
    }

    #[test]
    fn match_token_accepts_current_and_previous_within_grace_only() {
        let rotated_at = DateTime::parse_from_rfc3339("2026-01-15T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let grace = chrono::Duration::seconds(30);
        let session = session_at(
            rotated_at,
            "current-secret",
            Some(("old-secret", Some(rotated_at))),
        );

        assert_eq!(
            session.match_token(
                "current-secret",
                rotated_at + chrono::Duration::seconds(60),
                grace
            ),
            TokenMatch::Current
        );
        assert_eq!(
            session.match_token("old-secret", rotated_at + grace, grace),
            TokenMatch::PreviousInGrace
        );
        assert_eq!(
            session.match_token(
                "old-secret",
                rotated_at + grace + chrono::Duration::seconds(1),
                grace
            ),
            TokenMatch::None
        );
        assert_eq!(
            session.match_token("forged-secret!", rotated_at, grace),
            TokenMatch::None
        );

        let missing_timestamp =
            session_at(rotated_at, "current-secret", Some(("old-secret", None)));
        assert_eq!(
            missing_timestamp.match_token("old-secret", rotated_at, grace),
            TokenMatch::None
        );
    }
}
