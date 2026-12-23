//! Pending login attempts parked between `/initiate` and `/complete`.
//!
//! Mirrors `services/base/picsou_sidecar/pending.py`:
//! - Per-attempt isolated `reqwest::Client` (own cookie jar)
//! - TTL eviction (600 s default) using an injectable `Clock`
//! - Capacity limit (`MAX_PENDING = 16` default); reclaims expired entries when full
//! - Reparking on wrong OTP up to `MAX_CODE_ATTEMPTS`

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use http::StatusCode;

use crate::clock::Clock;
use crate::native_sidecars::NativeError;

/// Completed `/initiate` state waiting for `/complete`.
#[derive(Debug, Clone)]
pub(crate) struct LoginState {
    pub verifier: String,
    pub oauth_state: String,
    pub redirect_uri: String,
    pub csrf: String,
    pub device_id: String,
    pub verification_url: String,
    pub code_attempts: usize,
}

/// One parked login attempt, either still initiating (`ready = false`) or waiting for an OTP.
pub(crate) struct PendingEntry {
    pub client: reqwest::Client,
    pub created_at: DateTime<Utc>,
    pub ready: bool,
    pub state: Option<LoginState>,
}

impl std::fmt::Debug for PendingEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingEntry")
            .field("created_at", &self.created_at)
            .field("ready", &self.ready)
            .finish()
    }
}

impl PendingEntry {
    pub fn initiating(client: reqwest::Client, created_at: DateTime<Utc>) -> Self {
        Self {
            client,
            created_at,
            ready: false,
            state: None,
        }
    }
}

#[derive(Debug, Default)]
struct Attempts {
    parked: HashMap<String, PendingEntry>,
    /// The attempts [`PendingStore::take`] handed out, with their creation times: one missing here
    /// was cancelled while its code was being checked, so it is not parked again.
    taken: HashMap<String, DateTime<Utc>>,
}

#[derive(Debug)]
pub(crate) struct PendingStore {
    ttl: Duration,
    max_size: usize,
    clock: Arc<dyn Clock>,
    attempts: Mutex<Attempts>,
}

fn full() -> NativeError {
    NativeError::new(StatusCode::SERVICE_UNAVAILABLE, "UPSTREAM_UNAVAILABLE")
}

impl PendingStore {
    pub fn new(ttl: Duration, max_size: usize, clock: Arc<dyn Clock>) -> Self {
        Self {
            ttl,
            max_size,
            clock,
            attempts: Mutex::new(Attempts::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Attempts> {
        self.attempts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn cutoff(&self) -> DateTime<Utc> {
        let ttl = chrono::Duration::from_std(self.ttl).unwrap_or(chrono::Duration::MAX);
        self.clock.now() - ttl
    }

    fn sweep_locked(attempts: &mut Attempts, cutoff: DateTime<Utc>) {
        attempts
            .parked
            .retain(|_, entry| entry.created_at >= cutoff);
        attempts.taken.retain(|_, created_at| *created_at >= cutoff);
    }

    /// Park immediately if there is room, reclaiming expired entries only when full.
    pub fn put(&self, process_id: String, entry: PendingEntry) -> bool {
        self.park(&mut self.lock(), process_id, entry)
    }

    fn park(&self, attempts: &mut Attempts, process_id: String, entry: PendingEntry) -> bool {
        if attempts.parked.len() >= self.max_size {
            Self::sweep_locked(attempts, self.cutoff());
            if attempts.parked.len() >= self.max_size {
                return false;
            }
        }
        attempts.parked.insert(process_id, entry);
        true
    }

    /// Park a login or answer `503 UPSTREAM_UNAVAILABLE`.
    pub fn put_or_raise(&self, process_id: String, entry: PendingEntry) -> Result<(), NativeError> {
        if self.put(process_id, entry) {
            Ok(())
        } else {
            Err(full())
        }
    }

    /// Re-park a retry; if parking fails, or the attempt was cancelled since it was taken, the
    /// entry is dropped immediately.
    pub fn repark(&self, process_id: String, entry: PendingEntry) -> Result<(), NativeError> {
        // One lock for both: a cancel in between would find the attempt neither taken nor parked.
        let mut attempts = self.lock();
        if attempts.taken.remove(&process_id).is_none() {
            return Err(NativeError::new(StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED"));
        }
        if self.park(&mut attempts, process_id, entry) {
            Ok(())
        } else {
            Err(full())
        }
    }

    /// Mark an initiating slot as ready once `/initiate` finishes sending the code.
    pub fn mark_ready(&self, process_id: &str, client: reqwest::Client, state: LoginState) -> bool {
        let cutoff = self.cutoff();
        if let Some(entry) = self.lock().parked.get_mut(process_id)
            && entry.created_at >= cutoff
        {
            entry.client = client;
            entry.state = Some(state);
            entry.ready = true;
            true
        } else {
            false
        }
    }

    /// Transfer a live entry to its caller, dropping an expired one instead of returning it.
    pub fn take(&self, process_id: &str) -> Option<PendingEntry> {
        let mut attempts = self.lock();
        let entry = attempts.parked.remove(process_id)?;
        if entry.created_at < self.cutoff() {
            return None;
        }
        attempts
            .taken
            .insert(process_id.to_owned(), entry.created_at);
        Some(entry)
    }

    /// End an attempt, freeing its slot at once: one [`Self::take`] handed out is not parked
    /// again. Idempotent.
    pub fn close(&self, process_id: &str) {
        let mut attempts = self.lock();
        attempts.parked.remove(process_id);
        attempts.taken.remove(process_id);
    }

    /// Reclaim all expired entries.
    pub fn expire(&self) {
        let cutoff = self.cutoff();
        Self::sweep_locked(&mut self.lock(), cutoff);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().parked.len()
    }
}
