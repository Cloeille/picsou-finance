//! The external connectors as a member sees them (#1264): the list, the logo, and what is stored of
//! a connection. Every connector here is a mock and every value is invented.

use std::time::Duration;

use picsou::connectors::sidecar::session::{self, NewSession};
use picsou::connectors::sidecar::{SessionKey, SidecarSession};
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::external::{KEY, app, connector, manifest};
use super::support::{admin, member};

const OTHER_KEY: &str = "other-key-0123456789abcdef0123456789ab";
const SESSION: &str = "opaque-session-of-ada-0001";

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn status(client: &Client, id: &str) -> Value {
    let route = format!("/api/external-connectors/{id}/status");
    let response = client.get(&route).send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

async fn stored(app: &TestApp, id: &str, member_id: i64) -> Option<SidecarSession> {
    let key = SessionKey {
        bank: SidecarBank::External,
        connector_id: id,
    };
    session::find(&app.state.db, key, member_id)
        .await
        .expect("session read")
}

#[tokio::test]
async fn the_connectors_are_listed_with_their_form_and_the_members_connection() {
    let server = connector(KEY, ok(manifest())).await;
    let app = app(&[
        ("my-club", &server.uri(), KEY),
        ("down", "http://127.0.0.1:9", OTHER_KEY),
    ])
    .await;
    let (alice, _) = member(&app, "alice").await;

    let listed = alice.get("/api/external-connectors").send().await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    let never = json!({"connected": false, "isActive": false, "syncStatus": "IDLE"});
    assert_eq!(
        listed.json(),
        json!([
            {
                "id": "my-club",
                "status": "READY",
                "name": "My Club",
                "description": {"en": "Positions held through My Club.", "fr": "Participations via My Club."},
                "category": "investing",
                "keywords": ["club", "private equity"],
                "color": "#0f766e",
                "login": {
                    "notice": {"en": "Use the e-mail and password of your My Club account."},
                    "fields": [
                        {"id": "email", "type": "email", "label": {"en": "E-mail"}, "required": true, "maxLength": 254},
                        {"id": "password", "type": "password", "label": {"en": "Password", "fr": "Mot de passe"}, "required": true}
                    ],
                    "secondFactors": [
                        {"id": "OTP", "type": "code", "label": {"en": "Code received by e-mail"}, "length": 6, "numeric": true}
                    ]
                },
                "capabilities": {"transactions": true, "logout": true, "unattendedSync": true},
                "completeSeconds": 120,
                "session": never
            },
            // Why it is unavailable is the administrator's to read.
            {"id": "down", "status": "UNAVAILABLE", "session": never}
        ])
    );

    // A connector that is not declared does not exist; one that is down still answers for what
    // is stored.
    let nobody = alice.get("/api/external-connectors/nobody/status").send();
    assert_eq!(nobody.await.status, 404);
    assert_eq!(status(&alice, "down").await, never);
}

/// A square PNG of one colour, in base64 as a manifest sends it.
fn logo(shade: u8) -> String {
    use base64::Engine;
    let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([shade, 120, 200, 255]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[tokio::test]
async fn a_connectors_logo_is_served_by_picsou_as_a_png_and_listed_without_its_bytes() {
    let mut with_logo = manifest();
    with_logo["logo"] = json!(logo(10));
    with_logo["logoDark"] = json!(logo(240));
    let mut plain = manifest();
    plain["name"] = json!("Other Club");
    let my_club = connector(KEY, ok(with_logo)).await;
    let other = connector(OTHER_KEY, ok(plain)).await;
    let app = app(&[
        ("my-club", &my_club.uri(), KEY),
        ("other", &other.uri(), OTHER_KEY),
    ])
    .await;
    let (alice, _) = member(&app, "alice").await;

    // The list says there is a logo to load, and never carries it.
    let listed = alice.get("/api/external-connectors").send().await;
    assert_eq!(listed.status, 200, "{}", listed.text());
    assert_eq!(listed.json()[0]["logo"], json!({"dark": true}));
    assert!(listed.json()[1].get("logo").is_none());
    assert!(!listed.text().contains(&logo(10)));

    let route = "/api/external-connectors/my-club/logo";
    let light = alice.get(route).send().await;
    assert_eq!(light.status, 200);
    assert_eq!(light.header("content-type"), Some("image/png"));
    assert_eq!(light.header("cache-control"), Some("private, no-cache"));
    assert_eq!(light.header("x-content-type-options"), Some("nosniff"));
    assert!(light.body.starts_with(&[0x89, b'P', b'N', b'G']));
    let dark = alice.get(&format!("{route}?variant=dark")).send().await;
    assert_eq!(dark.status, 200);
    assert_ne!(dark.body, light.body);
    // The address never changes: the tag of the bytes spares the download.
    let tag = light.header("etag").expect("a tag").to_owned();
    let again = alice.get(route).header("If-None-Match", &tag).send().await;
    assert_eq!(again.status, 304);
    assert!(again.body.is_empty());
    assert_ne!(dark.header("etag"), Some(tag.as_str()));

    // No logo, no such connector, nobody signed in.
    for (client, route, status) in [
        (&alice, "/api/external-connectors/other/logo", 404),
        (&alice, "/api/external-connectors/nope/logo", 404),
        (&app.client(), route, 401),
    ] {
        assert_eq!(client.get(route).send().await.status, status, "{route}");
    }
}

#[tokio::test]
async fn a_logo_that_is_not_a_small_png_makes_the_manifest_invalid() {
    use base64::Engine;
    let svg = base64::engine::general_purpose::STANDARD
        .encode(br#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"/>"#);
    let mut scripted = manifest();
    scripted["logo"] = json!(svg);
    let mut dark_alone = manifest();
    dark_alone["logoDark"] = json!(logo(240));
    for (broken, field) in [(scripted, "logo"), (dark_alone, "logoDark")] {
        let server = connector(KEY, ok(broken)).await;
        let app = app(&[("my-club", &server.uri(), KEY)]).await;
        let listed = admin(&app)
            .await
            .0
            .get("/api/admin/external-connectors")
            .send()
            .await
            .json();
        assert_eq!(listed[0]["status"], "MANIFEST_INVALID", "{listed}");
        assert!(listed[0]["errors"].get(field).is_some(), "{listed}");
        // Nothing of it is served.
        let (alice, _) = member(&app, "alice").await;
        let served = alice
            .get("/api/external-connectors/my-club/logo")
            .send()
            .await;
        assert_eq!(served.status, 404);
    }
}

/// A stored connection of the member, opened with the connector named `name` at `origin`.
async fn connected(app: &TestApp, id: &str, origin: &str, name: &str, member_id: i64) {
    let now = app.state.clock.now();
    let session = NewSession {
        bank: SidecarBank::External,
        connector_id: id.to_owned(),
        connector_url: Some(origin.to_owned()),
        connector_name: Some(name.to_owned()),
        member_id,
        session_state: app.state.crypto.encrypt(SESSION).unwrap(),
        encrypted_credentials: None,
        unsupported_contracts: None,
        region: None,
        validated_at: now,
    };
    session::insert(&app.state.db, &session, now)
        .await
        .expect("a stored session");
}

#[tokio::test]
async fn a_session_is_set_aside_once_its_connector_is_another() {
    let server = MockServer::start().await;
    let serves = |manifest: Value| {
        let mock = Mock::given(method("GET")).and(path("/manifest"));
        mock.respond_with(ok(manifest)).mount_as_scoped(&server)
    };
    let first = serves(manifest()).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (bob, bob_id) = member(&app, "bob").await;
    connected(&app, "my-club", &server.uri(), "My Club", alice_id).await;
    connected(
        &app,
        "my-club",
        "https://elsewhere.example",
        "My Club",
        bob_id,
    )
    .await;
    let state = |read: &Value| {
        [
            &read["connected"],
            &read["isActive"],
            &read["lastSyncError"],
        ]
        .map(Value::clone)
    };
    let aside = [json!(true), json!(false), json!("SESSION_EXPIRED")];

    let listed = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(listed[0]["session"]["isActive"], true, "{listed}");
    // Opened when the id pointed somewhere else.
    assert_eq!(state(&status(&bob, "my-club").await), aside);

    // The same id and URL now serve a connector of another name.
    drop(first);
    let mut renamed = manifest();
    renamed["name"] = json!("Another Club");
    let _second = serves(renamed).await;
    app.clock.advance(Duration::from_secs(11 * 60));
    let listed = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(listed[0]["name"], "Another Club");
    assert_eq!(state(&listed[0]["session"]), aside);
    let row = stored(&app, "my-club", alice_id).await.expect("kept");
    assert!(!row.active);
}

#[tokio::test]
async fn a_connector_no_longer_declared_is_still_shown_to_the_administrator() {
    let server = connector(KEY, ok(manifest())).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (administrator, _) = admin(&app).await;
    let old = "http://old-club-auth:8001";
    connected(&app, "old-club", old, "Old Club", alice_id).await;

    // Its member is shown nothing of it.
    let listed = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let gone = alice.get("/api/external-connectors/old-club/status").send();
    assert_eq!(gone.await.status, 404);
    let seen = administrator.get("/api/admin/external-connectors").send();
    assert_eq!(
        seen.await.json(),
        json!([
            {"id": "my-club", "status": "READY", "name": "My Club", "version": "0.3.1", "connections": 0},
            {"id": "old-club", "status": "REMOVED", "name": "Old Club", "connections": 1}
        ])
    );
}
