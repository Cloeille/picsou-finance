//! A member's connection to an external connector (#1264): the sign-in its manifest describes,
//! the stored session and what it is bound to, and its removal. Every connector here is a mock
//! and every value is invented.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use picsou::connectors::sidecar::session::{self, NewSession};
use picsou::connectors::sidecar::{SessionKey, SidecarSession};
use picsou::ledger::members::lock_or_throw;
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockGuard, MockServer, Request, ResponseTemplate};

use super::external::{KEY, app, connector, manifest};
use super::support::{admin, member, settle};

const OTHER_KEY: &str = "other-key-0123456789abcdef0123456789ab";
const PASSWORD: &str = "correct-horse-battery-staple";
const CODE: &str = "424242";
pub(super) const SESSION: &str = "opaque-session-of-ada-0001";

pub(super) fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

pub(super) fn refusal(status: u16, detail: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "detail": detail }))
}

/// The connector answers `answer` to POST `route`, to its own key only, until the guard drops.
pub(super) async fn answers(
    server: &MockServer,
    key: &str,
    route: &str,
    answer: impl wiremock::Respond + 'static,
) -> MockGuard {
    Mock::given(method("POST"))
        .and(path(route))
        .and(header("X-Picsou-Sidecar-Key", key))
        .and(header("X-Picsou-Contract-Version", "1"))
        .respond_with(answer)
        .mount_as_scoped(server)
        .await
}

/// The bodies the connector received at `route`, in order.
pub(super) async fn received(server: &MockServer, route: &str) -> Vec<Value> {
    let requests = server.received_requests().await.expect("recording");
    requests
        .iter()
        .filter(|request| request.url.path() == route)
        .map(|request| request.body_json().expect("a JSON body"))
        .collect()
}

fn form(email: &str) -> Value {
    json!({ "fields": { "email": email, "password": PASSWORD } })
}

pub(super) async fn sign_in(client: &Client, id: &str, email: &str) -> picsou::testing::Response {
    let route = format!("/api/external-connectors/{id}/auth");
    client.post(&route).json(&form(email)).send().await
}

pub(super) async fn status(client: &Client, id: &str) -> Value {
    let route = format!("/api/external-connectors/{id}/status");
    let response = client.get(&route).send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

pub(super) async fn stored(app: &TestApp, id: &str, member_id: i64) -> Option<SidecarSession> {
    let key = SessionKey {
        bank: SidecarBank::External,
        connector_id: id,
    };
    session::find(&app.state.db, key, member_id)
        .await
        .expect("session read")
}

pub(super) async fn my_club() -> (MockServer, TestApp) {
    let server = connector(KEY, ok(manifest())).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    (server, app)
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
    // is stored, and lets its connection be removed.
    for (verb, route) in [
        ("GET", "/api/external-connectors/nobody/status"),
        ("POST", "/api/external-connectors/nobody/auth"),
        ("DELETE", "/api/external-connectors/nobody/session"),
    ] {
        let request = alice.request(verb.parse().unwrap(), route);
        let response = request.json(&form("ada@example.org")).send().await;
        assert_eq!(response.status, 404, "{verb} {route}");
    }
    assert_eq!(status(&alice, "down").await, never);
    let refused = sign_in(&alice, "down", "ada@example.org").await;
    assert_eq!(
        (refused.status.as_u16(), refused.json()["code"].clone()),
        (422, json!("CONNECTOR_UNAVAILABLE"))
    );
    let removed = alice.delete("/api/external-connectors/down/session");
    assert_eq!(removed.send().await.status, 204);
}

#[tokio::test]
async fn signing_in_stores_a_session_bound_to_the_connector() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let first = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await;

    let answer = alice
        .post("/api/external-connectors/my-club/auth")
        .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.8")
        .json(&form("ada@example.org"))
        .send()
        .await;

    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json(), json!({"mfaRequired": false}));
    assert_eq!(answer.header("cache-control"), Some("no-store"));
    assert_eq!(
        received(&server, "/initiate").await,
        [json!({
            "fields": {"email": "ada@example.org", "password": PASSWORD},
            "locale": "fr"
        })]
    );
    let row = stored(&app, "my-club", alice_id).await.expect("a session");
    assert_eq!(row.connector_url.as_deref(), Some(server.uri().as_str()));
    assert_eq!(row.connector_name.as_deref(), Some("My Club"));
    // Encrypted at rest, with the key every session is.
    assert_ne!(row.session_state, SESSION);
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        SESSION
    );
    // Its first sync is queued at once (`external_sync.rs` follows it): this connector answers
    // none, which fails the sync and leaves the connection usable.
    settle(&app).await;
    let read = status(&alice, "my-club").await;
    assert_eq!(
        (&read["connected"], &read["isActive"], &read["syncStatus"]),
        (&json!(true), &json!(true), &json!("FAILED"))
    );

    // A refused sign-in leaves the connection as it was; one that opens a session replaces it.
    drop(first);
    let refusing = answers(
        &server,
        KEY,
        "/initiate",
        refusal(401, "INVALID_CREDENTIALS"),
    )
    .await;
    let refused = sign_in(&alice, "my-club", "ada@example.org").await;
    assert_eq!(
        (refused.status.as_u16(), refused.json()["code"].clone()),
        (422, json!("INVALID_CREDENTIALS"))
    );
    assert_eq!(stored(&app, "my-club", alice_id).await.unwrap().id, row.id);
    drop(refusing);
    let _again = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": "another-session-0002"})),
    )
    .await;
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        200
    );
    let replaced = stored(&app, "my-club", alice_id).await.unwrap();
    assert_ne!(replaced.id, row.id);
    let plain = app.state.crypto.decrypt(&replaced.session_state).unwrap();
    assert_eq!(plain, "another-session-0002");
}

#[tokio::test]
async fn a_value_the_form_refuses_never_reaches_the_connector() {
    let mut with_choice = manifest();
    with_choice["login"]["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id": "region", "type": "select", "label": {"en": "Region"},
            "options": [{"value": "north", "label": {"en": "North"}}, {"value": "south", "label": {"en": "South"}}]
        }));
    let server = connector(KEY, ok(with_choice)).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, _) = member(&app, "alice").await;
    let _initiate = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    let route = "/api/external-connectors/my-club/auth";

    let cases = [
        (
            json!({"email": "ada@example.org"}),
            "fields.password",
            "is required",
        ),
        (
            json!({"email": "", "password": PASSWORD}),
            "fields.email",
            "is required",
        ),
        (
            json!({"email": "a".repeat(255), "password": PASSWORD}),
            "fields.email",
            "must be 1 to 254 characters",
        ),
        (
            json!({"email": "ada@example.org", "password": 12345678}),
            "fields.password",
            "must be a string",
        ),
        (
            json!({"email": "ada@example.org", "password": PASSWORD, "region": "west"}),
            "fields.region",
            "must be one of the choices",
        ),
        (
            json!({"email": "ada@example.org", "password": PASSWORD, "otp": CODE}),
            "fields",
            "has a field the sign-in form does not",
        ),
    ];
    for (fields, field, message) in cases {
        let response = alice
            .post(route)
            .json(&json!({ "fields": fields }))
            .send()
            .await;
        assert_eq!(response.status, 422, "{field}: {}", response.text());
        assert_eq!(response.json()["errors"], json!({ field: message }));
        assert!(!response.text().contains(PASSWORD), "{field}");
    }
    // A body that is not the form's shape says nothing of what it held.
    let shapeless = alice
        .post(route)
        .json(&json!({"fields": {}, "password": PASSWORD}));
    let shapeless = shapeless.send().await;
    assert_eq!(shapeless.status, 400);
    assert!(!shapeless.text().contains(PASSWORD));
    assert!(received(&server, "/initiate").await.is_empty());

    // None of these spent the sign-in budget; an optional field left empty is left out.
    let fields = json!({"email": "ada@example.org", "password": PASSWORD, "region": ""});
    let accepted = alice
        .post(route)
        .json(&json!({ "fields": fields }))
        .send()
        .await;
    assert_eq!(accepted.status, 200, "{}", accepted.text());
    let chosen = json!({"email": "ada@example.org", "password": PASSWORD, "region": "south"});
    let accepted = alice
        .post(route)
        .json(&json!({ "fields": chosen.clone() }))
        .send()
        .await;
    assert_eq!(accepted.status, 200, "{}", accepted.text());
    let sent = received(&server, "/initiate").await;
    assert_eq!(
        sent[0]["fields"],
        json!({"email": "ada@example.org", "password": PASSWORD})
    );
    assert_eq!(
        (&sent[1]["fields"], &sent[1]["locale"]),
        (&chosen, &json!("en"))
    );
}

#[tokio::test]
async fn a_second_factor_is_finished_by_the_member_who_started_it() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (bob, bob_id) = member(&app, "bob").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let complete = "/api/external-connectors/my-club/auth/complete";

    let started = sign_in(&alice, "my-club", "ada@example.org").await;
    assert_eq!(started.status, 200, "{}", started.text());
    let started = started.json();
    assert_eq!(
        (&started["mfaRequired"], &started["mfaType"]),
        (&json!(true), &json!("OTP"))
    );
    // The app is given an id of Picsou's own: the connector's never leaves the backend.
    let process_id = started["processId"]
        .as_str()
        .expect("a process id")
        .to_owned();
    assert_ne!(process_id, "their-process-1");
    assert!(stored(&app, "my-club", alice_id).await.is_none());

    // Another member cannot finish it, whatever they send.
    let stolen = bob
        .post(complete)
        .json(&json!({"processId": process_id, "code": CODE}));
    let stolen = stolen.send().await;
    assert_eq!(
        (stolen.status.as_u16(), stolen.json()["code"].clone()),
        (422, json!("AUTH_ATTEMPT_EXPIRED"))
    );
    // A code is needed for a factor that is typed.
    let codeless = alice
        .post(complete)
        .json(&json!({"processId": process_id}))
        .send()
        .await;
    assert_eq!(
        codeless.json()["errors"],
        json!({"code": "must be 1 to 64 characters"})
    );
    assert!(received(&server, "/complete").await.is_empty());

    // A wrong code may be typed again.
    let wrong = answers(&server, KEY, "/complete", refusal(401, "INVALID_OTP")).await;
    let refused = alice
        .post(complete)
        .json(&json!({"processId": process_id, "code": "000000"}));
    let refused = refused.send().await;
    assert_eq!(
        (refused.status.as_u16(), refused.json()["code"].clone()),
        (422, json!("INVALID_OTP"))
    );
    drop(wrong);
    let _right = answers(
        &server,
        KEY,
        "/complete",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    let finished = alice
        .post(complete)
        .json(&json!({"processId": process_id, "code": CODE}));
    let finished = finished.send().await;
    assert_eq!(finished.status, 200, "{}", finished.text());
    assert_eq!(
        finished.json(),
        json!({"connected": true, "isActive": true, "syncStatus": "QUEUED"})
    );
    assert_eq!(
        received(&server, "/complete").await[1],
        json!({"processId": "their-process-1", "code": CODE})
    );
    let row = stored(&app, "my-club", alice_id).await.expect("a session");
    assert_eq!(
        app.state.crypto.decrypt(&row.session_state).unwrap(),
        SESSION
    );
    assert!(stored(&app, "my-club", bob_id).await.is_none());

    // Finished, the attempt is over; and a new sign-in ends the one before it.
    let again = alice
        .post(complete)
        .json(&json!({"processId": process_id, "code": CODE}));
    assert_eq!(again.send().await.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    let first = sign_in(&bob, "my-club", "bob@example.org").await.json();
    let second = sign_in(&bob, "my-club", "bob@example.org").await.json();
    assert_ne!(first["processId"], second["processId"]);
    let replaced = bob
        .post(complete)
        .json(&json!({"processId": first["processId"], "code": CODE}));
    assert_eq!(replaced.send().await.json()["code"], "AUTH_ATTEMPT_EXPIRED");
    let current = bob
        .post(complete)
        .json(&json!({"processId": second["processId"], "code": CODE}));
    assert_eq!(current.send().await.status, 200);
}

#[tokio::test]
async fn a_second_factor_the_manifest_does_not_declare_is_refused() {
    let (server, app) = my_club().await;
    let (alice, _) = member(&app, "alice").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "PUSH"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;

    let refused = sign_in(&alice, "my-club", "ada@example.org").await;

    assert_eq!(
        (refused.status.as_u16(), refused.json()["code"].clone()),
        (422, json!("MFA_TYPE_UNSUPPORTED"))
    );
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

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("log lock").write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn no_secret_reaches_a_log_or_an_answer() {
    let (server, app) = my_club().await;
    let (alice, _) = member(&app, "alice").await;
    let _serial = crate::LOG_CAPTURE.lock().await;
    let logs = LogBuffer::default();
    let writer = logs.clone();
    // Without the time: its digits could hold the code looked for below.
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_writer(move || writer.clone())
        .finish();
    let _capture = tracing::subscriber::set_default(subscriber);
    let complete = "/api/external-connectors/my-club/auth/complete";
    let mut answers_read = Vec::new();

    // A connector that repeats what it was sent, in an error and in an answer of the wrong shape.
    let echo = answers(&server, KEY, "/initiate", refusal(401, PASSWORD)).await;
    answers_read.push(sign_in(&alice, "my-club", "ada@example.org").await);
    drop(echo);
    let shapeless = json!({"mfaRequired": PASSWORD, "sessionState": {"password": PASSWORD}});
    let echo = answers(&server, KEY, "/initiate", ok(shapeless)).await;
    answers_read.push(sign_in(&alice, "my-club", "ada@example.org").await);
    drop(echo);
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let started = sign_in(&alice, "my-club", "ada@example.org").await;
    let body = json!({"processId": started.json()["processId"], "code": CODE});
    answers_read.push(started);
    let echo = answers(&server, KEY, "/complete", refusal(401, CODE)).await;
    answers_read.push(alice.post(complete).json(&body).send().await);
    drop(echo);
    let _complete = answers(
        &server,
        KEY,
        "/complete",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    // The first sync reads a snapshot outside the contract, which repeats them too.
    let leaking = json!({"contractVersion": 1, "snapshotComplete": true, "accounts": [
        {"id": "wallet", "name": PASSWORD, "type": "CHECKING", "currency": "EUR", "balance": "1.00",
         "password": PASSWORD, CODE: SESSION}
    ]});
    let echo = ok(json!({"sessionState": SESSION, "snapshot": leaking}));
    let _sync = answers(&server, KEY, "/sync", echo).await;
    answers_read.push(alice.post(complete).json(&body).send().await);
    settle(&app).await;
    answers_read.push(alice.get("/api/external-connectors").send().await);
    answers_read.push(
        alice
            .get("/api/external-connectors/my-club/status")
            .send()
            .await,
    );
    let _logout = answers(&server, KEY, "/logout", refusal(500, SESSION)).await;
    answers_read.push(
        alice
            .delete("/api/external-connectors/my-club/session")
            .send()
            .await,
    );

    let statuses: Vec<u16> = answers_read
        .iter()
        .map(|answer| answer.status.as_u16())
        .collect();
    assert_eq!(statuses, [422, 422, 200, 422, 200, 200, 200, 204]);
    assert_eq!(answers_read[0].json()["code"], "INVALID_CREDENTIALS");
    assert_eq!(answers_read[1].json()["code"], "UPSTREAM_UNAVAILABLE");
    assert_eq!(answers_read[3].json()["code"], "INVALID_OTP");
    assert_eq!(answers_read[6].json()["lastSyncError"], "INVALID_DATA");
    assert_eq!(
        received(&server, "/logout").await,
        [json!({"sessionState": SESSION})]
    );
    let logged = String::from_utf8_lossy(&logs.0.lock().expect("log lock")).into_owned();
    // The capture saw the refusals, so what follows is not vacuous.
    assert!(logged.contains("outside the contract"), "{logged}");
    assert!(logged.contains("did not sign out"), "{logged}");
    for secret in [PASSWORD, CODE, SESSION, KEY, "their-process-1"] {
        assert!(!logged.contains(secret), "{secret} in the logs: {logged}");
        for answer in &answers_read {
            assert!(
                !answer.text().contains(secret),
                "{secret} in {}",
                answer.text()
            );
        }
    }
}

/// The session a mock opens names who signed in and where, so a mix-up shows.
fn session_naming(connector: &'static str) -> impl wiremock::Respond + 'static {
    move |request: &Request| {
        let body: Value = request.body_json().expect("a JSON body");
        let email = body["fields"]["email"].as_str().expect("an e-mail");
        ok(json!({ "sessionState": format!("session:{connector}:{email}") }))
    }
}

#[tokio::test]
async fn two_members_and_two_connectors_never_cross() {
    let mut other_manifest = manifest();
    other_manifest["name"] = json!("Other Club");
    let club = connector(KEY, ok(manifest())).await;
    let other = connector(OTHER_KEY, ok(other_manifest)).await;
    let app = app(&[
        ("my-club", &club.uri(), KEY),
        ("other", &other.uri(), OTHER_KEY),
    ])
    .await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (bob, bob_id) = member(&app, "bob").await;
    // Each mock answers to its own key alone: a call with the other's finds nothing.
    let _a = answers(&club, KEY, "/initiate", session_naming("my-club")).await;
    let _b = answers(&other, OTHER_KEY, "/initiate", session_naming("other")).await;
    let _c = answers(&club, KEY, "/logout", ResponseTemplate::new(204)).await;
    let _d = answers(&other, OTHER_KEY, "/logout", ResponseTemplate::new(204)).await;

    for (client, email) in [(&alice, "alice@example.org"), (&bob, "bob@example.org")] {
        for id in ["my-club", "other"] {
            let answer = sign_in(client, id, email).await;
            assert_eq!(answer.status, 200, "{id} {email}: {}", answer.text());
        }
    }

    let people = [(alice_id, "alice@example.org"), (bob_id, "bob@example.org")];
    for (member_id, email) in people {
        for (id, origin, name) in [
            ("my-club", club.uri(), "My Club"),
            ("other", other.uri(), "Other Club"),
        ] {
            let row = stored(&app, id, member_id).await.expect("a session");
            let plain = app.state.crypto.decrypt(&row.session_state).unwrap();
            assert_eq!(plain, format!("session:{id}:{email}"));
            assert_eq!(row.connector_url.as_deref(), Some(origin.as_str()));
            assert_eq!(row.connector_name.as_deref(), Some(name));
        }
    }
    // Removing one connection signs out that member from that connector, and nothing else.
    let removed = bob
        .delete("/api/external-connectors/my-club/session")
        .send()
        .await;
    assert_eq!(removed.status, 204);
    assert_eq!(
        received(&club, "/logout").await,
        [json!({"sessionState": "session:my-club:bob@example.org"})]
    );
    assert!(received(&other, "/logout").await.is_empty());
    assert!(stored(&app, "my-club", bob_id).await.is_none());
    assert!(stored(&app, "other", bob_id).await.is_some());
    assert!(stored(&app, "my-club", alice_id).await.is_some());
    assert_eq!(status(&bob, "my-club").await["connected"], false);
    assert_eq!(status(&alice, "my-club").await["connected"], true);
}

#[tokio::test]
async fn a_deleted_member_leaves_no_session() {
    let (server, app) = my_club().await;
    let (bob, bob_id) = member(&app, "bob").await;
    let _initiate = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    assert_eq!(
        sign_in(&bob, "my-club", "bob@example.org").await.status,
        200
    );
    assert!(stored(&app, "my-club", bob_id).await.is_some());

    let (administrator, _) = admin(&app).await;
    let deleted = administrator.delete(&format!("/api/family/members/{bob_id}"));
    assert_eq!(deleted.send().await.status, 204);

    let left: i64 = picsou::db::query_scalar("SELECT count(*) FROM sidecar_session")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_connector_no_longer_declared_keeps_its_sessions_for_the_administrator_to_remove() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let (administrator, _) = admin(&app).await;
    let _initiate = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        200
    );
    // What a connector leaves behind once it is taken out of the declaration.
    let left_behind = NewSession {
        bank: SidecarBank::External,
        connector_id: "old-club".to_owned(),
        connector_url: Some("http://old-club-auth:8001".to_owned()),
        connector_name: Some("Old Club".to_owned()),
        member_id: alice_id,
        session_state: app.state.crypto.encrypt("old-session-0003").unwrap(),
        encrypted_credentials: None,
        unsupported_contracts: None,
        region: None,
        validated_at: app.state.clock.now(),
    };
    session::insert(&app.state.db, &left_behind, app.state.clock.now())
        .await
        .expect("a stored session");

    // Its member is shown nothing of it, and nothing can use it.
    let listed = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let gone = alice
        .get("/api/external-connectors/old-club/status")
        .send()
        .await;
    assert_eq!(gone.status, 404);
    // The administrator sees it, under the name it was opened with, and removes it.
    let seen = administrator
        .get("/api/admin/external-connectors")
        .send()
        .await
        .json();
    assert_eq!(
        seen,
        json!([
            {"id": "my-club", "status": "READY", "name": "My Club", "version": "0.3.1", "connections": 1},
            {"id": "old-club", "status": "REMOVED", "name": "Old Club", "connections": 1}
        ])
    );
    let declared = administrator.delete("/api/admin/external-connectors/my-club/sessions");
    assert_eq!(declared.send().await.status, 409);
    let by_a_member = alice.delete("/api/admin/external-connectors/old-club/sessions");
    assert_eq!(by_a_member.send().await.status, 403);
    assert!(stored(&app, "old-club", alice_id).await.is_some());
    let removed = administrator.delete("/api/admin/external-connectors/old-club/sessions");
    assert_eq!(removed.send().await.status, 204);
    assert!(stored(&app, "old-club", alice_id).await.is_none());
    assert!(stored(&app, "my-club", alice_id).await.is_some());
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
    let _initiate = answers(
        &server,
        KEY,
        "/initiate",
        ok(json!({"sessionState": SESSION})),
    )
    .await;
    let _logout = answers(&server, KEY, "/logout", ResponseTemplate::new(204)).await;
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        200
    );
    assert_eq!(
        sign_in(&bob, "my-club", "bob@example.org").await.status,
        200
    );
    // The first sync of each has run: this connector answers none.
    settle(&app).await;
    let aside = |read: Value| {
        let read = [
            &read["connected"],
            &read["isActive"],
            &read["syncStatus"],
            &read["lastSyncError"],
        ]
        .map(Value::clone);
        assert_eq!(
            read,
            [
                json!(true),
                json!(false),
                json!("FAILED"),
                json!("SESSION_EXPIRED")
            ]
        );
    };

    // The same id and URL now serve a connector of another name.
    drop(first);
    let mut renamed = manifest();
    renamed["name"] = json!("Another Club");
    let second = serves(renamed.clone()).await;
    app.clock.advance(Duration::from_secs(11 * 60));
    let listed = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(listed[0]["name"], "Another Club");
    aside(listed[0]["session"].clone());
    aside(status(&alice, "my-club").await);
    let row = stored(&app, "my-club", alice_id).await.expect("kept");
    assert!(!row.active);
    // Bob has not come back since: the administrator reads the name of the last sign-in.
    drop(second);
    app.clock.advance(Duration::from_secs(11 * 60));
    // Their access has expired meanwhile.
    let alice = app.login("alice", "password-1234").await;
    let bob = app.login("bob", "password-1234").await;
    let down = alice.get("/api/external-connectors").send().await.json();
    assert_eq!(
        (&down[0]["status"], &down[0]["name"]),
        (&json!("UNAVAILABLE"), &json!("My Club"))
    );
    let seen = admin(&app).await.0.get("/api/admin/external-connectors");
    let seen = seen.send().await.json();
    assert_eq!(
        (&seen[0]["name"], &seen[0]["connections"]),
        (&json!("My Club"), &json!(2))
    );
    let _back = serves(renamed).await;
    app.clock.advance(Duration::from_secs(31));
    // Kept, it is never sent to what took the connector's place: not even to sign out.
    let removed = alice
        .delete("/api/external-connectors/my-club/session")
        .send()
        .await;
    assert_eq!(removed.status, 204);
    assert!(received(&server, "/logout").await.is_empty());
    assert!(stored(&app, "my-club", alice_id).await.is_none());

    // The same for a session opened when the id pointed somewhere else.
    picsou::db::query(
        "UPDATE sidecar_session SET connector_url = $1, connector_name = $2 WHERE member_id = $3",
    )
    .bind("https://elsewhere.example")
    .bind("Another Club")
    .bind(bob_id)
    .execute(&app.state.db)
    .await
    .unwrap();
    aside(status(&bob, "my-club").await);
    // Connecting again binds the new session to the connector of today.
    assert_eq!(
        sign_in(&bob, "my-club", "bob@example.org").await.status,
        200
    );
    let row = stored(&app, "my-club", bob_id).await.unwrap();
    assert_eq!(row.connector_name.as_deref(), Some("Another Club"));
    assert_eq!(status(&bob, "my-club").await["isActive"], true);
}

#[tokio::test]
async fn an_approval_that_comes_late_signs_in_the_member_who_asked() {
    let mut with_app = manifest();
    with_app["login"]["secondFactors"] =
        json!([{"id": "PUSH", "type": "app", "label": {"en": "Approve in the app"}}]);
    let server = connector(KEY, ok(with_app)).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (administrator, own_id) = admin(&app).await;
    let kid = app.create_managed_member("Kid").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "PUSH"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    // The member approves on their phone two seconds later.
    let approved = ok(json!({"sessionState": SESSION})).set_delay(Duration::from_millis(2000));
    let _complete = answers(&server, KEY, "/complete", approved).await;

    // The administrator signs in for the profile they are looking at.
    let auth = format!("/api/external-connectors/my-club/auth?memberId={kid}");
    let started = administrator
        .post(&auth)
        .json(&form("kid@example.org"))
        .send()
        .await;
    assert_eq!(started.status, 200, "{}", started.text());
    let started = started.json();
    assert_eq!(started["mfaType"], "PUSH");
    // A code is not asked for an approval in an app.
    let complete = format!("/api/external-connectors/my-club/auth/complete?memberId={kid}");
    let with_code = json!({"processId": started["processId"], "code": CODE});
    let with_code = administrator.post(&complete).json(&with_code).send().await;
    assert_eq!(with_code.status, 422, "{}", with_code.text());
    // They cancel: the app stops listening, and shows their own profile again.
    let waiting = administrator
        .post(&complete)
        .json(&json!({"processId": started["processId"]}));
    let cancelled = tokio::time::timeout(Duration::from_millis(700), waiting.send()).await;
    assert!(cancelled.is_err(), "the approval had not come yet");

    let mut connected = false;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let poll = format!("/api/external-connectors/my-club/status?memberId={kid}");
        connected = administrator.get(&poll).send().await.json()["connected"] == true;
        if connected {
            break;
        }
    }

    // The session is the profile's that asked, never the one on screen when the approval came.
    assert!(connected, "the sign-in was dropped with its request");
    assert_eq!(
        received(&server, "/complete").await,
        [json!({"processId": "their-process-1"})]
    );
    assert!(stored(&app, "my-club", kid).await.is_some());
    assert!(stored(&app, "my-club", own_id).await.is_none());
    assert_eq!(status(&administrator, "my-club").await["connected"], false);
}

#[tokio::test]
async fn removing_a_connection_wins_over_a_sign_in_on_its_way() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let slow = ok(json!({"sessionState": SESSION})).set_delay(Duration::from_millis(1500));
    let _initiate = answers(&server, KEY, "/initiate", slow).await;
    let _logout = answers(&server, KEY, "/logout", ResponseTemplate::new(204)).await;
    // The manifest is read once before, so that the sign-in reaches the connector at once.
    assert_eq!(
        alice.get("/api/external-connectors").send().await.status,
        200
    );

    let removal = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        alice
            .delete("/api/external-connectors/my-club/session")
            .send()
            .await
    };
    let (signed_in, removed) = tokio::join!(sign_in(&alice, "my-club", "ada@example.org"), removal);

    assert_eq!(removed.status, 204);
    assert_eq!(
        (signed_in.status.as_u16(), signed_in.json()["code"].clone()),
        (422, json!("AUTH_ATTEMPT_EXPIRED"))
    );
    assert!(stored(&app, "my-club", alice_id).await.is_none());
    // The session opened all the same is closed: nothing holds it any more.
    assert_eq!(
        received(&server, "/logout").await,
        [json!({"sessionState": SESSION})]
    );
}

/// The code of an answer that refuses, and its status.
fn code_of(answer: &picsou::testing::Response) -> (u16, Value) {
    (answer.status.as_u16(), answer.json()["code"].clone())
}

#[tokio::test]
async fn a_removal_wins_over_the_second_factor_and_over_a_slow_manifest() {
    let server = MockServer::start().await;
    let slow = ok(manifest()).set_delay(Duration::from_millis(1000));
    Mock::given(method("GET"))
        .and(path("/manifest"))
        .respond_with(slow)
        .mount(&server)
        .await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, alice_id) = member(&app, "alice").await;
    let expired = (422, json!("AUTH_ATTEMPT_EXPIRED"));
    let complete = "/api/external-connectors/my-club/auth/complete";
    let removal = async |after: u64| {
        tokio::time::sleep(Duration::from_millis(after)).await;
        let route = "/api/external-connectors/my-club/session";
        assert_eq!(alice.delete(route).send().await.status, 204);
    };

    // While the manifest is read, before the connector is asked anything.
    let opened = ok(json!({"sessionState": SESSION}));
    let first = answers(&server, KEY, "/initiate", opened).await;
    let (signed_in, ()) = tokio::join!(sign_in(&alice, "my-club", "ada@example.org"), removal(300));
    assert_eq!(code_of(&signed_in), expired);
    assert!(stored(&app, "my-club", alice_id).await.is_none());
    drop(first);

    // Between the password and the code.
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let opened = ok(json!({"sessionState": SESSION})).set_delay(Duration::from_millis(800));
    let _complete = answers(&server, KEY, "/complete", opened).await;
    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    removal(0).await;
    let body = json!({"processId": started["processId"], "code": CODE});
    assert_eq!(
        code_of(&alice.post(complete).json(&body).send().await),
        expired
    );
    assert!(received(&server, "/complete").await.is_empty());

    // While the code is checked.
    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    let body = json!({"processId": started["processId"], "code": CODE});
    let (finished, ()) = tokio::join!(alice.post(complete).json(&body).send(), removal(300));
    assert_eq!(code_of(&finished), expired);
    assert!(stored(&app, "my-club", alice_id).await.is_none());
}

#[tokio::test]
async fn a_sign_in_the_member_gave_up_never_replaces_the_newer_one() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    assert_eq!(
        alice.get("/api/external-connectors").send().await.status,
        200
    );
    // The first login is slow; the second, sent meanwhile, answers at once.
    let by_login = move |request: &Request| {
        let body: Value = request.body_json().expect("a JSON body");
        let email = body["fields"]["email"].as_str().expect("an e-mail");
        let answer = ok(json!({ "sessionState": format!("session-of-{email}") }));
        if email == "first@example.org" {
            answer.set_delay(Duration::from_millis(1200))
        } else {
            answer
        }
    };
    let _initiate = answers(&server, KEY, "/initiate", by_login).await;
    let _logout = answers(&server, KEY, "/logout", ResponseTemplate::new(204)).await;

    let newer = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        sign_in(&alice, "my-club", "second@example.org").await
    };
    let (given_up, kept) = tokio::join!(sign_in(&alice, "my-club", "first@example.org"), newer);

    assert_eq!(kept.status, 200, "{}", kept.text());
    assert_eq!(code_of(&given_up), (422, json!("AUTH_ATTEMPT_EXPIRED")));
    let row = stored(&app, "my-club", alice_id).await.expect("a session");
    let plain = app.state.crypto.decrypt(&row.session_state).unwrap();
    assert_eq!(plain, "session-of-second@example.org");
    // The one given up is not signed out: for some connectors it is the one in use.
    assert!(received(&server, "/logout").await.is_empty());
}

#[tokio::test]
async fn a_new_sign_in_waits_for_the_sign_out_on_its_way() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    // When the connector was asked: it answers the same session to every sign-in.
    let asked: Arc<Mutex<Vec<(&str, Instant)>>> = Arc::default();
    let noting = |route: &'static str, answer: ResponseTemplate| {
        let asked = asked.clone();
        move |_: &Request| {
            asked.lock().unwrap().push((route, Instant::now()));
            answer.clone()
        }
    };
    let opened = noting("/initiate", ok(json!({"sessionState": SESSION})));
    let _initiate = answers(&server, KEY, "/initiate", opened).await;
    let delay = Duration::from_millis(1200);
    let slow = noting("/logout", ResponseTemplate::new(204).set_delay(delay));
    let _logout = answers(&server, KEY, "/logout", slow).await;
    let first = sign_in(&alice, "my-club", "ada@example.org").await;
    assert_eq!(first.status, 200, "{}", first.text());

    let after = async |wait: u64| {
        tokio::time::sleep(Duration::from_millis(wait)).await;
        sign_in(&alice, "my-club", "ada@example.org").await
    };
    let removal = alice
        .delete("/api/external-connectors/my-club/session")
        .send();
    let (removed, given_up, again) = tokio::join!(removal, after(300), after(600));

    assert_eq!(removed.status, 204);
    // Only the last of those that waited is sent: two would have the provider send two codes.
    assert_eq!(code_of(&given_up), (422, json!("AUTH_ATTEMPT_EXPIRED")));
    assert_eq!(again.status, 200, "{}", again.text());
    assert!(stored(&app, "my-club", alice_id).await.is_some());
    let asked = asked.lock().unwrap();
    let routes: Vec<&str> = asked.iter().map(|(route, _)| *route).collect();
    assert_eq!(routes, ["/initiate", "/logout", "/initiate"]);
    assert!(asked[2].1 - asked[1].1 >= delay);
}

#[tokio::test]
async fn a_key_refused_with_the_code_alone_is_not_a_wrong_password() {
    let (server, app) = my_club().await;
    let (alice, _) = member(&app, "alice").await;
    let refused = ResponseTemplate::new(401).set_body_json(json!({"detail": "UNAUTHORIZED"}));
    let _initiate = answers(&server, KEY, "/initiate", refused).await;
    let answer = sign_in(&alice, "my-club", "ada@example.org").await;
    assert_ne!(
        answer.json()["code"],
        "INVALID_CREDENTIALS",
        "{}",
        answer.text()
    );
    assert!(!answer.status.is_success());
}

#[tokio::test]
async fn a_code_is_not_sent_to_what_took_the_connectors_place_nor_after_a_final_refusal() {
    let server = MockServer::start().await;
    let serves = |manifest: Value| {
        let mock = Mock::given(method("GET")).and(path("/manifest"));
        mock.respond_with(ok(manifest)).mount_as_scoped(&server)
    };
    let first = serves(manifest()).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, _) = member(&app, "alice").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let waits = answers(&server, KEY, "/complete", refusal(429, "RATE_LIMITED")).await;
    let complete = async |process_id: &Value| {
        let body = json!({"processId": process_id, "code": CODE});
        let route = "/api/external-connectors/my-club/auth/complete";
        code_of(&alice.post(route).json(&body).send().await)
    };
    let expired = (422, json!("AUTH_ATTEMPT_EXPIRED"));

    // A wait to observe leaves the attempt open; a refusal a new code would only meet again ends it.
    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    assert_eq!(
        complete(&started["processId"]).await,
        (422, json!("RATE_LIMITED"))
    );
    drop(waits);
    let _complete = answers(&server, KEY, "/complete", refusal(403, "CAPTCHA_BLOCKED")).await;
    assert_eq!(
        complete(&started["processId"]).await,
        (422, json!("CAPTCHA_BLOCKED"))
    );
    assert_eq!(complete(&started["processId"]).await, expired);

    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    drop(first);
    let mut renamed = manifest();
    renamed["name"] = json!("Another Club");
    let _second = serves(renamed).await;
    app.clock.advance(Duration::from_secs(11 * 60));
    assert_eq!(complete(&started["processId"]).await, expired);
    assert_eq!(received(&server, "/complete").await.len(), 2);
}

#[tokio::test]
async fn a_session_opened_during_a_removal_is_not_sent_to_what_took_the_connectors_place() {
    let server = MockServer::start().await;
    let serves = |manifest: Value| {
        let mock = Mock::given(method("GET")).and(path("/manifest"));
        mock.respond_with(ok(manifest)).mount_as_scoped(&server)
    };
    let first = serves(manifest()).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (alice, alice_id) = member(&app, "alice").await;
    let slow = ok(json!({"sessionState": SESSION})).set_delay(Duration::from_millis(1500));
    let _initiate = answers(&server, KEY, "/initiate", slow).await;
    let _logout = answers(&server, KEY, "/logout", ResponseTemplate::new(204)).await;

    let replaced = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let route = "/api/external-connectors/my-club/session";
        assert_eq!(alice.delete(route).send().await.status, 204);
        drop(first);
        let mut renamed = manifest();
        renamed["name"] = json!("Another Club");
        let second = serves(renamed).await;
        app.clock.advance(Duration::from_secs(11 * 60));
        second
    };
    let (signed_in, _second) =
        tokio::join!(sign_in(&alice, "my-club", "ada@example.org"), replaced);

    assert_eq!(code_of(&signed_in), (422, json!("AUTH_ATTEMPT_EXPIRED")));
    assert_eq!(received(&server, "/initiate").await.len(), 1);
    assert!(stored(&app, "my-club", alice_id).await.is_none());
    assert!(received(&server, "/logout").await.is_empty());
}

#[tokio::test]
async fn a_second_factor_is_sent_once_however_many_times_the_app_asks() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let slow = ok(json!({"sessionState": SESSION})).set_delay(Duration::from_millis(1000));
    let _complete = answers(&server, KEY, "/complete", slow).await;
    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    let body = json!({"processId": started["processId"], "code": CODE});
    let complete = || {
        let route = "/api/external-connectors/my-club/auth/complete";
        alice.post(route).json(&body).send()
    };

    let again = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        complete().await
    };
    let (first, second) = tokio::join!(complete(), again);

    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(code_of(&second), (422, json!("RATE_LIMITED")));
    assert_eq!(received(&server, "/complete").await.len(), 1);
    assert!(stored(&app, "my-club", alice_id).await.is_some());
}

#[tokio::test]
async fn a_second_factor_asked_again_while_its_session_is_stored_is_not_over() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    let challenge = json!({"mfaRequired": true, "processId": "their-process-1", "mfaType": "OTP"});
    let _initiate = answers(&server, KEY, "/initiate", ok(challenge)).await;
    let opened = ok(json!({"sessionState": SESSION}));
    let _complete = answers(&server, KEY, "/complete", opened).await;
    let started = sign_in(&alice, "my-club", "ada@example.org").await.json();
    let body = json!({"processId": started["processId"], "code": CODE});
    let complete = || {
        let route = "/api/external-connectors/my-club/auth/complete";
        alice.post(route).json(&body).send()
    };

    // Another write of the member's holds what the session is stored under.
    let mut busy = app.state.db.begin().await.unwrap();
    lock_or_throw(&mut busy, alice_id).await.unwrap();
    let again = async {
        tokio::time::sleep(Duration::from_millis(600)).await;
        let answer = complete().await;
        busy.rollback().await.unwrap();
        answer
    };
    let (first, second) = tokio::join!(complete(), again);

    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(code_of(&second), (422, json!("RATE_LIMITED")));
    assert_eq!(received(&server, "/complete").await.len(), 1);
}

#[tokio::test]
async fn an_answer_too_large_for_a_session_is_refused() {
    let (server, app) = my_club().await;
    let (alice, alice_id) = member(&app, "alice").await;
    for size in [300 * 1024, 600 * 1024] {
        let huge = ok(json!({"sessionState": "x".repeat(size)}));
        let _initiate = answers(&server, KEY, "/initiate", huge).await;
        let refused = sign_in(&alice, "my-club", "ada@example.org").await;
        assert_eq!(refused.status, 422, "{size}");
    }
    assert!(stored(&app, "my-club", alice_id).await.is_none());
}

#[tokio::test]
async fn sign_ins_are_limited_by_address_and_connector() {
    let club = connector(KEY, ok(manifest())).await;
    let other = connector(OTHER_KEY, ok(manifest())).await;
    let app = app(&[
        ("my-club", &club.uri(), KEY),
        ("other", &other.uri(), OTHER_KEY),
    ])
    .await;
    let (alice, _) = member(&app, "alice").await;
    let _a = answers(&club, KEY, "/initiate", refusal(401, "INVALID_CREDENTIALS")).await;
    let _b = answers(
        &other,
        OTHER_KEY,
        "/initiate",
        refusal(403, "CAPTCHA_BLOCKED"),
    )
    .await;

    for _ in 0..3 {
        assert_eq!(
            sign_in(&alice, "my-club", "ada@example.org").await.status,
            422
        );
    }
    let limited = sign_in(&alice, "my-club", "ada@example.org").await;

    assert_eq!(limited.status, 429, "{}", limited.text());
    assert_eq!(limited.header("retry-after"), Some("900"));
    assert_eq!(received(&club, "/initiate").await.len(), 3);
    // The budget of one connector is not another's.
    let elsewhere = sign_in(&alice, "other", "ada@example.org").await;
    assert_eq!(
        (elsewhere.status.as_u16(), elsewhere.json()["code"].clone()),
        (422, json!("CAPTCHA_BLOCKED"))
    );
    app.clock.advance(Duration::from_secs(15 * 60));
    assert_eq!(
        sign_in(&alice, "my-club", "ada@example.org").await.status,
        422
    );
}
