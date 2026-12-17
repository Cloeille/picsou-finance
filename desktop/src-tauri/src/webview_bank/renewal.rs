//! Only a completed identity check or balance read can provide a renewal.
//! A later collection error must never look like an empty account list.
use std::sync::Mutex;

use serde::Serialize;

use super::bnp::{ApiError, StoredCookie};

#[derive(Debug, Serialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum Read<T> {
    Complete(T),
    Renewed {
        accounts: T,
        session_state: String,
    },
    RenewalOnly {
        session_state: String,
        collection_error: &'static str,
    },
}

impl<T> Read<T> {
    pub fn failed(err: ApiError, renewal: Option<String>) -> Result<Self, ApiError> {
        match (renewal, err.detail) {
            (
                Some(session_state),
                "UPSTREAM_UNAVAILABLE"
                | "UPSTREAM_FORMAT_CHANGED"
                | "INVALID_DATA"
                | "PORTFOLIO_INCOMPLETE",
            ) if err.status.is_server_error() => Ok(Self::RenewalOnly {
                session_state,
                collection_error: err.detail,
            }),
            _ => Err(err),
        }
    }
}

/// Set-Cookie can reorder the jar. Keep the original scope, flags and order,
/// and refuse a partial replacement when an existing cookie disappeared.
pub fn checkpoint(
    previous: &[StoredCookie],
    jar: &Mutex<Vec<StoredCookie>>,
) -> Option<Vec<StoredCookie>> {
    let current = jar.lock().unwrap_or_else(|e| e.into_inner());
    let mut result = previous.to_vec();
    let mut changed = false;
    for old in &mut result {
        let fresh = current.iter().find(|c| {
            c.name == old.name
                && domain(c).eq_ignore_ascii_case(domain(old))
                && c.path.as_deref().unwrap_or("/") == old.path.as_deref().unwrap_or("/")
        })?;
        if fresh.value.trim().is_empty() {
            return None;
        }
        if old.value != fresh.value || (fresh.expires.is_some() && old.expires != fresh.expires) {
            changed = true;
            old.value.clone_from(&fresh.value);
            old.expires = fresh.expires.or(old.expires);
        }
    }
    changed.then_some(result)
}

fn domain(cookie: &StoredCookie) -> &str {
    cookie
        .domain
        .as_deref()
        .unwrap_or("")
        .trim_start_matches('.')
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn only_a_complete_same_scope_cookie_set_can_be_reused() {
        let cookies: Vec<StoredCookie> = serde_json::from_value(json!([
            {"name":"id","domain":".example.com","value":"old","secure":true},
            {"name":"other","domain":"example.com","value":"same"}
        ]))
        .unwrap();
        let jar = Mutex::new(cookies.clone());
        assert!(checkpoint(&cookies, &jar).is_none());
        {
            let mut j = jar.lock().unwrap();
            j.reverse();
            j[1].value = "new".into();
            j[1].secure = None;
            j[1].domain = Some("example.com".into());
        }
        let updated = checkpoint(&cookies, &jar).unwrap();
        assert_eq!(updated[0].value, "new");
        assert_eq!(updated[0].secure, Some(true));
        assert_eq!(updated[0].domain.as_deref(), Some(".example.com"));
        jar.lock().unwrap()[1].path = Some("/other".into());
        assert!(checkpoint(&cookies, &jar).is_none());
    }

    #[test]
    fn read_failure_preserves_a_renewal_but_an_expired_session_never_does() {
        let failure = ApiError::new(StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE");
        let body = Read::<()>::failed(failure, Some("rotated".into())).unwrap();
        assert_eq!(
            serde_json::to_value(body).unwrap(),
            json!({
                "sessionState":"rotated", "collectionError":"UPSTREAM_UNAVAILABLE"
            })
        );
        let expiry = ApiError::new(StatusCode::UNAUTHORIZED, "SESSION_EXPIRED");
        assert!(Read::<()>::failed(expiry, Some("rotated".into())).is_err());
    }
}
