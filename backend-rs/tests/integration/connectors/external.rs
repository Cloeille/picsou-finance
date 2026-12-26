//! Connectors declared outside the repository (#1264): what the operator declared, what each
//! one says of itself, and what the administrator is told when one is wrong.

use picsou::testing::TestApp;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub const KEY: &str = "my-club-key-0123456789abcdef0123456789";
const OTHER_KEY: &str = "other-key-0123456789abcdef0123456789ab";

/// A manifest inside the contract, all invented.
pub fn manifest() -> Value {
    json!({
        "contractVersion": 1,
        "name": "My Club",
        "version": "0.3.1",
        "description": {"en": "Positions held through My Club.", "fr": "Participations via My Club."},
        "category": "investing",
        "keywords": ["club", "private equity"],
        "color": "#0f766e",
        "accountTypes": ["BROKERAGE", "CHECKING"],
        "login": {
            "type": "form",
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
        "timeouts": {"initiateSeconds": 60, "syncSeconds": 120}
    })
}

/// A connector answering `answer` for its manifest, to the key and the contract headers only.
pub async fn connector(key: &str, answer: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    let revision = picsou::connectors::snapshot::REVISION.to_string();
    Mock::given(method("GET"))
        .and(path("/manifest"))
        .and(header("X-Picsou-Sidecar-Key", key))
        .and(header("X-Picsou-Contract-Version", "1"))
        .and(header("X-Picsou-Contract-Revision", revision.as_str()))
        .respond_with(answer)
        .mount(&server)
        .await;
    server
}

pub async fn app(declared: &[(&str, &str, &str)]) -> TestApp {
    let list: Vec<String> = declared
        .iter()
        .map(|(id, url, _)| format!("{id}={url}"))
        .collect();
    let mut builder = TestApp::builder()
        .with_admin()
        .env("APP_EXTERNAL_CONNECTORS", list.join(","));
    for (id, _, key) in declared {
        let var = picsou::config::external_connector_key_var(id);
        builder = builder.env(&var, *key);
    }
    builder.spawn().await
}

async fn listed(app: &TestApp) -> Value {
    let admin = app.login_admin().await;
    let response = admin.get("/api/admin/external-connectors").send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

#[tokio::test]
async fn a_declared_connector_is_listed_with_what_its_manifest_says() {
    let my_club = connector(KEY, ResponseTemplate::new(200).set_body_json(manifest())).await;
    let app = app(&[("my-club", &my_club.uri(), KEY)]).await;
    assert_eq!(
        listed(&app).await,
        json!([{"id": "my-club", "status": "READY", "name": "My Club", "version": "0.3.1", "connections": 0}])
    );
    // A recent read is kept: the connector is not asked at each page.
    listed(&app).await;
    assert_eq!(my_club.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_connector_that_is_wrong_is_said_so_and_stops_no_other() {
    let ready = connector(KEY, ResponseTemplate::new(200).set_body_json(manifest())).await;
    let invalid = connector(
        OTHER_KEY,
        ResponseTemplate::new(200).set_body_json(manifest()),
    )
    .await;
    let app = app(&[
        ("my-club", &ready.uri(), KEY),
        // Declared with a key its connector does not hold: no mock answers, as a wrong key.
        (
            "wrong-key",
            &invalid.uri(),
            "wrong-key-0123456789abcdef0123456789ab",
        ),
        (
            "down",
            "http://127.0.0.1:9",
            "down-key-0123456789abcdef0123456789abc",
        ),
    ])
    .await;
    let list = listed(&app).await;
    let status = |id: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{list}"))["status"]
            .clone()
    };
    assert_eq!(status("my-club"), "READY");
    assert_eq!(status("wrong-key"), "UNREACHABLE");
    assert_eq!(status("down"), "UNREACHABLE");
}

#[tokio::test]
async fn requests_that_come_together_read_the_manifest_once() {
    let slow = ResponseTemplate::new(200)
        .set_body_json(manifest())
        .set_delay(std::time::Duration::from_millis(500));
    let server = connector(KEY, slow).await;
    let app = app(&[("my-club", &server.uri(), KEY)]).await;
    let (first, second) = tokio::join!(listed(&app), listed(&app));
    assert_eq!(first[0]["status"], "READY");
    assert_eq!(first, second);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_manifest_outside_the_contract_names_its_fields() {
    let mut broken = manifest();
    broken["name"] = json!("Trade Republic");
    broken["login"]["fields"][0]["type"] = json!("html");
    broken["accountTypes"] = json!(["LOAN"]);
    broken["timeouts"]["syncSeconds"] = json!(3600);
    // No value of this field could be sent: its only choice is shorter than what it accepts.
    let choices = json!([{"value": "a", "label": {"en": "A"}}]);
    broken["login"]["fields"][1] = json!({"id": "region", "type": "select", "label": {"en": "Region"},
        "minLength": 2, "options": choices});
    let mut unknown = manifest();
    unknown["logo"] = json!("https://example.invalid/logo.png");
    let mut newer = manifest();
    newer["contractVersion"] = json!(2);
    newer["newField"] = json!(true);
    let challenge = ResponseTemplate::new(401).set_body_json(json!({"detail": "UNAUTHORIZED"}));
    let servers = [
        connector(KEY, ResponseTemplate::new(200).set_body_json(broken)).await,
        connector(KEY, ResponseTemplate::new(200).set_body_json(unknown)).await,
        connector(KEY, ResponseTemplate::new(200).set_body_json(newer)).await,
        connector(KEY, challenge).await,
        connector(
            KEY,
            // A manifest inside the contract, but for its size.
            ResponseTemplate::new(200).set_body_string(format!(
                "{}{}",
                manifest(),
                " ".repeat(170_000)
            )),
        )
        .await,
    ];
    let ids = ["broken", "unknown", "newer", "refused", "huge"];
    // One key a connector: each mock above answers to KEY, so declare each alone.
    let mut seen = Vec::new();
    for (id, server) in ids.iter().zip(&servers) {
        let app = app(&[(id, &server.uri(), KEY)]).await;
        seen.push(listed(&app).await[0].clone());
    }
    assert_eq!(seen[0]["status"], "MANIFEST_INVALID");
    let errors = seen[0]["errors"].as_object().unwrap();
    for field in [
        "name",
        "login.fields[0].type",
        "login.fields[1].options[0].value",
        "accountTypes[0]",
        "timeouts.syncSeconds",
    ] {
        assert!(errors.contains_key(field), "{field}: {errors:?}");
    }
    assert_eq!(seen[1]["status"], "MANIFEST_INVALID");
    assert!(seen[1]["errors"].get("logo").is_some(), "{}", seen[1]);
    assert_eq!(
        (&seen[2]["status"], &seen[2]["contractVersion"]),
        (&json!("INCOMPATIBLE"), &json!(2))
    );
    assert_eq!(seen[3]["status"], "UNAUTHORIZED");
    assert_eq!(seen[4]["status"], "MANIFEST_INVALID");
    // Nothing of a manifest is shown before it is accepted.
    assert!(seen.iter().all(|entry| entry.get("name").is_none()));
}

#[tokio::test]
async fn the_list_is_for_the_administrator_and_empty_when_nothing_is_declared() {
    let app = TestApp::with_admin().await;
    assert_eq!(listed(&app).await, json!([]));
    app.create_member("alice", "password-1234").await;
    let alice = app.login("alice", "password-1234").await;
    assert_eq!(
        alice
            .get("/api/admin/external-connectors")
            .send()
            .await
            .status,
        403
    );
}
