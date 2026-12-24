//! EnableBankingBankConnectorTest: signing, the institution catalog and the balance selection.

use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use super::support::{APP_ID, bank, keys};

fn verify(authorization: &str) -> (jsonwebtoken::Header, Value) {
    verify_with_key(authorization, &keys().public_pem)
}

fn verify_with_key(authorization: &str, public_pem: &str) -> (jsonwebtoken::Header, Value) {
    let token = authorization.strip_prefix("Bearer ").expect("bearer token");
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_audience(&["api.enablebanking.com"]);
    validation.validate_exp = false;
    let decoded = jsonwebtoken::decode::<Value>(
        token,
        &DecodingKey::from_rsa_pem(public_pem.as_bytes()).unwrap(),
        &validation,
    )
    .expect("a JWT signed with the configured key");
    (decoded.header, decoded.claims)
}

fn legacy_key() -> rsa::PrivateKey {
    use num_bigint::BigUint;
    use rsa::BoxedUint;

    // Synthetic primes just below powers of two give a reproducible 2048-bit modulus
    // with 1025- and 1023-bit factors, without checking in a private key.
    let p = (BigUint::from(1u8) << 1025usize) - 2673u32;
    let q = (BigUint::from(1u8) << 1023usize) - 361u32;
    let e = BigUint::from(65537u32);
    let d = e.modinv(&((&p - 1u32) * (&q - 1u32))).unwrap();
    let uint = |v: BigUint| BoxedUint::from_be_slice_vartime(&v.to_bytes_be());
    rsa::PrivateKey::from_components_with_wide_primes(
        uint(&p * &q),
        uint(e),
        uint(d),
        vec![uint(p), uint(q)],
    )
    .unwrap()
}

#[tokio::test]
async fn legacy_unbalanced_key_survives_import_reload_and_both_signing_paths() {
    use picsou::testing::TestApp;
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};

    let key = legacy_key();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let public = key
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let dir = std::env::temp_dir().join(format!("picsou-eb-{}", uuid::Uuid::new_v4()));
    let file = dir.join("eb.pem");
    let server = wiremock::MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": []})))
        .mount(&server)
        .await;
    let builder = || {
        TestApp::builder()
            .env("ENABLEBANKING_APPLICATION_ID", APP_ID)
            .env("ENABLEBANKING_BASE_URL", server.uri())
            .env("ENABLEBANKING_PRIVATE_KEY_PATH", file.display().to_string())
    };
    let setup = builder().spawn().await;
    let client = setup.client();
    let imported = client
        .post("/api/setup/integrations/enablebanking/keypair/import")
        .json(&json!({"privatePem": pem.as_str()}))
        .send()
        .await;
    assert_eq!(imported.status, StatusCode::OK);
    assert_eq!(imported.json()["publicKeyPem"], public);
    let test = client
        .post("/api/setup/integrations/enablebanking/test")
        .send()
        .await;
    assert_eq!(test.json()["ok"], true);
    drop(setup);

    let app = builder().with_admin().spawn().await;
    let admin = app.login_admin().await;
    let again = admin
        .post("/api/admin/settings/enablebanking/keypair")
        .send()
        .await;
    assert_eq!(
        again.json(),
        json!({"publicKeyPem": public, "regenerated": false})
    );
    assert_eq!(
        admin.get("/api/sync/institutions").send().await.json(),
        json!([])
    );
    std::fs::remove_dir_all(dir).unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for (request, lifetime) in requests.iter().zip([60, 3600]) {
        let auth = request
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap();
        let (header, claims) = verify_with_key(auth, &public);
        assert_eq!(header.kid.as_deref(), Some(APP_ID));
        assert_eq!(claims["iss"], APP_ID);
        assert_eq!(
            claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
            lifetime
        );
    }
}

#[tokio::test]
async fn institutions_are_filtered_deduplicated_and_signed_with_the_configured_key() {
    let b = bank().await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .and(query_param("country", "FR"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": [
            {"name": "Swan", "country": "FR", "psu_types": ["business"], "bic": "SWNBFR22"},
            {"name": "Swan", "country": "FR", "psu_types": ["business"], "logo": "https://logo.test/swan.png"},
            {"name": "Crédit Mutuel", "country": "FR", "psu_types": ["business", "personal"]},
            {"name": "Odd Bank", "psu_types": ["corporate"]},
            {"name": "BoursoBank", "country": "FR", "psu_types": ["personal"]}
        ]})))
        .mount(&b.server)
        .await;
    let response = b.admin.get("/api/sync/institutions?query=").send().await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(
        response.json(),
        json!([
            {"id": "Swan::FR::business", "name": "Swan", "logoUrl": "https://logo.test/swan.png", "country": "FR", "psuType": "business"},
            {"id": "Crédit Mutuel::FR::personal", "name": "Crédit Mutuel", "country": "FR", "psuType": "personal"},
            {"id": "Odd Bank::FR::corporate", "name": "Odd Bank", "country": "FR", "psuType": "corporate"},
            {"id": "BoursoBank::FR::personal", "name": "BoursoBank", "country": "FR", "psuType": "personal"}
        ])
    );
    let filtered = b
        .admin
        .get("/api/sync/institutions?query=bourso&country=FR")
        .send()
        .await
        .json();
    assert_eq!(filtered.as_array().unwrap().len(), 1);

    let request = &b.server.received_requests().await.unwrap()[0];
    let authorization = request
        .headers
        .get("authorization")
        .unwrap()
        .to_str()
        .unwrap();
    let (header, claims) = verify(authorization);
    assert_eq!(
        header.kid.as_deref(),
        Some(APP_ID),
        "the kid falls back to the application id"
    );
    assert_eq!(header.alg, Algorithm::RS256);
    let now = b.app.state.clock.now().timestamp();
    assert_eq!(claims["iss"], APP_ID);
    assert_eq!(claims["iat"], now);
    assert_eq!(claims["exp"], now + 3600);
}

#[tokio::test]
async fn a_stored_key_id_wins_over_the_application_id() {
    let b = bank().await;
    picsou::db::query(
        "INSERT INTO app_setting (setting_key, value) VALUES ('enablebanking.key-id', 'kid-9')",
    )
    .execute(&b.app.state.db)
    .await
    .unwrap();
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": []})))
        .mount(&b.server)
        .await;
    assert_eq!(
        b.admin.get("/api/sync/institutions").send().await.json(),
        json!([])
    );
    let request = &b.server.received_requests().await.unwrap()[0];
    let (header, _) = verify(
        request
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap(),
    );
    assert_eq!(header.kid.as_deref(), Some("kid-9"));
}

#[tokio::test]
async fn institution_search_ignores_accents_but_keeps_distinct_bank_ids() {
    let b = bank().await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .and(query_param("country", "FR"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": [
            {"name": "Crédit Test"}, {"name": "Credit Test"}, {"name": "Other Bank"}
        ]})))
        .mount(&b.server)
        .await;

    // Unaccented, precomposed and decomposed input must return the same two choices.
    for query in ["CREDIT", "cr%C3%A9dit", "cre%CC%81dit"] {
        let response = b
            .admin
            .get(&format!("/api/sync/institutions?query={query}&country=FR"))
            .send()
            .await;
        assert_eq!(response.status, StatusCode::OK);
        let rows = response.json();
        assert_eq!(rows.as_array().unwrap().len(), 2, "{query}");
        assert_eq!(rows[0]["id"], "Crédit Test::FR::personal");
        assert_eq!(rows[0]["name"], "Crédit Test");
        assert_eq!(rows[1]["id"], "Credit Test::FR::personal");
    }

    let marks = b
        .admin
        .get("/api/sync/institutions?query=%CC%81&country=FR")
        .send()
        .await;
    assert_eq!(marks.status, StatusCode::OK);
    assert_eq!(marks.json(), json!([]));
}

#[tokio::test]
async fn institution_search_caps_the_result_at_thirty() {
    let b = bank().await;
    let aspsps: Vec<Value> = (0..40)
        .map(|i| json!({"name": format!("Bank {i}"), "country": "DE", "psu_types": ["personal"]}))
        .collect();
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "aspsps": aspsps })))
        .mount(&b.server)
        .await;
    let found = b
        .admin
        .get("/api/sync/institutions?country=DE")
        .send()
        .await
        .json();
    assert_eq!(found.as_array().unwrap().len(), 30);
}

#[tokio::test]
async fn oversized_response_body_is_rejected_as_a_sync_error() {
    let b = bank().await;
    let body = format!("{}{}", r#"{"aspsps":[]}"#, " ".repeat(8 * 1024 * 1024));
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .mount(&b.server)
        .await;
    let response = b
        .admin
        .get("/api/sync/institutions?country=FR")
        .send()
        .await;
    assert_eq!(response.status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = response.json()["detail"].as_str().unwrap().to_owned();
    assert!(
        detail.starts_with("Failed to fetch institutions: "),
        "{detail}"
    );
}

#[tokio::test]
async fn every_answer_of_enable_banking_reaches_the_admin_call_log() {
    let b = bank().await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .and(query_param("country", "FR"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"aspsps": [
            {"name": "BoursoBank", "country": "FR", "psu_types": ["personal"]}
        ]})))
        .mount(&b.server)
        .await;
    Mock::given(method("GET"))
        .and(path("/aspsps"))
        .and(query_param("country", "DE"))
        .respond_with(ResponseTemplate::new(503).set_body_string("upstream down"))
        .mount(&b.server)
        .await;

    let listed = b
        .admin
        .get("/api/sync/institutions?country=FR")
        .send()
        .await;
    assert_eq!(listed.status, StatusCode::OK);
    b.admin
        .get("/api/sync/institutions?country=DE")
        .send()
        .await;

    let log = b
        .admin
        .get("/api/admin/enablebanking/call-log")
        .send()
        .await
        .json();
    let calls = log.as_array().expect("a list of calls");
    assert_eq!(calls.len(), 2, "{log}");
    let (failed, answered) = (&calls[0], &calls[1]);
    assert_eq!(
        failed["responseStatus"], 503,
        "newest first, errors included"
    );
    assert_eq!(failed["responseBody"], "upstream down");
    assert_eq!(answered["method"], "GET");
    assert_eq!(
        answered["url"],
        format!("{}/aspsps?country=FR", b.server.uri())
    );
    assert_eq!(answered["responseStatus"], 200);
    assert_eq!(answered["requestBody"], "");
    assert!(
        answered["responseBody"]
            .as_str()
            .is_some_and(|body| body.contains("BoursoBank")),
        "{answered}"
    );
}
