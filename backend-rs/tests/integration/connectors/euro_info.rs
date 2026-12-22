//! What CIC and Crédit Mutuel share: both sign in on the Euro-Information website.

use std::time::Duration;

use picsou::ledger::sidecar::{SidecarBank, SyncStatus};
use picsou::sync::member_sync::resync_scheduled;
use serde_json::json;
use wiremock::MockServer;

use super::support::{admin, app_with_sidecar, fail, session_of, settle, store_session};

/// A stored password the bank refuses for a reason only its website gives is kept, since it may
/// work again once the member has been there, but no scheduled sync sends it a second time.
#[tokio::test]
async fn a_stored_password_refused_for_an_unknown_reason_is_kept_but_not_replayed() {
    for (bank, url, read_path) in [
        (SidecarBank::Cic, "CIC_AUTH_URL", "/accounts/listing"),
        (SidecarBank::Cmes, "CMES_AUTH_URL", "/positions"),
    ] {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(url, &sidecar).await;
        let (client, owner) = admin(&app).await;
        store_session(&app, bank, owner, "state-1").await;
        let credentials = json!({ "login": "12345678", "password": "secret" }).to_string();
        picsou::db::query("UPDATE sidecar_session SET encrypted_credentials = $1")
            .bind(app.state.crypto.encrypt(&credentials).unwrap())
            .execute(&app.state.db)
            .await
            .unwrap();
        let expired = json!({ "detail": "SESSION_EXPIRED" });
        fail(&sidecar, read_path, 401, expired).await;
        let refused = json!({ "detail": "ACTION_REQUIRED" });
        fail(&sidecar, "/initiate", 401, refused).await;

        resync_scheduled(&app.state, owner).await;
        settle(&app).await;

        let status = format!("/api/{}/status", bank.source());
        let status = client.get(&status).send().await.json();
        assert_eq!(status["syncStatus"], "FAILED", "{bank:?}");
        assert_eq!(status["lastSyncError"], "ACTION_REQUIRED", "{bank:?}");
        let session = session_of(&app, bank, owner).await.unwrap();
        assert!(!session.active, "{bank:?}");
        let kept = session.encrypted_credentials.unwrap();
        assert_eq!(app.state.crypto.decrypt(&kept).unwrap(), credentials);
        assert_eq!(sidecar.received_requests().await.unwrap().len(), 2);

        app.clock.advance(Duration::from_secs(86_400));
        let results = resync_scheduled(&app.state, owner).await;
        settle(&app).await;

        let skipped = results.iter().find(|r| r.source == bank.source()).unwrap();
        assert_eq!(skipped.status, SyncStatus::NeedsReauth, "{bank:?}");
        assert_eq!(sidecar.received_requests().await.unwrap().len(), 2);
    }
}
