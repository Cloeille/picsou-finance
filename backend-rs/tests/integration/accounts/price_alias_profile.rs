//! A line that follows another instrument's price (#1034) and has no profile of its own is
//! classified like that instrument, and shows its mark: one hop, the line's own profile or mark
//! and the member's manual classification first.

use picsou::testing::TestApp;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::analysis_support::{get_json, holding, num, price, share, signed_in, simple, sql};

const LOYALTY: &str = "FR0014010OO5";
const ORDINARY: &str = "FR0000120073";

async fn alias(app: &TestApp, member: i64, line: &str, target: &str) {
    picsou::db::query(
        "INSERT INTO price_alias (member_id, ticker, target, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(member)
    .bind(line)
    .bind(target)
    .execute(&app.state.db)
    .await
    .expect("alias");
}

/// The loyalty line has a looked-up profile with nothing in it, the ordinary share a full one.
async fn profiles(app: &TestApp) {
    sql(
        app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, isin, sector_key, country_key, status, \
             created_at, updated_at) VALUES \
             ('{LOYALTY}', 'UNKNOWN', '{LOYALTY}', NULL, NULL, 'NO_DATA', now(), now()), \
             ('{ORDINARY}', 'STOCK', '{ORDINARY}', 'basic-materials', 'FR', 'OK', now(), now()), \
             ('OWNSHARE', 'STOCK', NULL, 'technology', 'US', 'OK', now(), now())"
        ),
    )
    .await;
}

/// The (label, value) of each slice of an axis.
fn slices(axis: &Value) -> Vec<(String, String)> {
    axis["slices"]
        .as_array()
        .expect("slices")
        .iter()
        .map(|s| (s["label"].as_str().unwrap().to_owned(), num(&s["valueEur"])))
        .collect()
}

#[tokio::test]
async fn a_line_without_a_profile_is_classified_like_the_instrument_it_follows() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    holding(&app, pea, "OWNSHARE", "1", None).await;
    price(&app, LOYALTY, "180").await;
    price(&app, "OWNSHARE", "100").await;
    profiles(&app).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;
    // A line with a profile of its own keeps it, whatever it follows.
    alias(&app, alice, "OWNSHARE", ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(body["unclassified"], json!([]));
    assert_eq!(
        slices(&body["sectors"]),
        [
            ("basic-materials".to_owned(), "1800.00".to_owned()),
            ("technology".to_owned(), "100.00".to_owned())
        ]
    );
    assert_eq!(
        slices(&body["countries"]),
        [
            ("FR".to_owned(), "1800.00".to_owned()),
            ("US".to_owned(), "100.00".to_owned())
        ]
    );

    // The window says where the automatic values come from; nothing manual is created.
    let view = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/{LOYALTY}/classification"),
    )
    .await;
    assert_eq!(view["inferredSectorKey"], "basic-materials");
    assert_eq!(view["inferredCountryKey"], "FR");
    assert_eq!(view["inferredSectorFrom"], ORDINARY);
    assert_eq!(view["inferredCountryFrom"], ORDINARY);
    assert_eq!(view["profileLooked"], true);
    assert_eq!(view["sectorKey"], Value::Null);
    let own = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/OWNSHARE/classification"),
    )
    .await;
    assert_eq!(own["inferredSectorKey"], "technology");
    assert!(own.get("inferredSectorFrom").is_none(), "{own}");
    assert!(own.get("inferredCountryFrom").is_none(), "{own}");
    let manual: i64 = picsou::db::query_scalar("SELECT count(*) FROM holding_classification")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(manual, 0);

    // The member's own verdict still wins, field by field.
    let saved = client
        .put(&format!(
            "/api/accounts/{pea}/holdings/{LOYALTY}/classification"
        ))
        .json(&json!({"sectorKey": "energy"}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let after = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(
        slices(&after["sectors"])[0],
        ("energy".to_owned(), "1800.00".to_owned())
    );
    assert_eq!(
        slices(&after["countries"])[0],
        ("FR".to_owned(), "1800.00".to_owned())
    );

    // A co-owner reads the account through its owner's alias, as the valuation does.
    share(&app, pea, alice, "50").await;
    share(&app, pea, bob, "50").await;
    let shared = get_json(&bob_client, "/api/analysis/diversification").await;
    assert_eq!(shared["unclassified"], json!([]));
    assert_eq!(
        slices(&shared["countries"])[0],
        ("FR".to_owned(), "900.00".to_owned())
    );
    // The co-owner's editor names the followed instrument of a line the account holds, but
    // never reveals the owner's alias of a line it does not hold.
    alias(&app, alice, "PRIVATE", ORDINARY).await;
    let held = get_json(
        &bob_client,
        &format!("/api/accounts/{pea}/holdings/{LOYALTY}/classification"),
    )
    .await;
    assert_eq!(held["inferredSectorFrom"], ORDINARY);
    let probed = get_json(
        &bob_client,
        &format!("/api/accounts/{pea}/holdings/PRIVATE/classification"),
    )
    .await;
    assert!(probed.get("inferredSectorFrom").is_none(), "{probed}");
    assert!(probed.get("inferredSectorKey").is_none(), "{probed}");
}

#[tokio::test]
async fn a_followed_instrument_without_a_found_profile_leaves_the_line_unclassified() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    price(&app, LOYALTY, "180").await;
    sql(
        &app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) VALUES \
             ('{LOYALTY}', 'UNKNOWN', '{LOYALTY}', 'NO_DATA', now(), now()), \
             ('{ORDINARY}', 'UNKNOWN', '{ORDINARY}', 'NO_DATA', now(), now())"
        ),
    )
    .await;
    alias(&app, alice, LOYALTY, ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    let unclassified = body["unclassified"].as_array().unwrap();
    assert_eq!(unclassified.len(), 1);
    assert_eq!(unclassified[0]["ticker"], LOYALTY);
    // The line's own lookup is what it reports, not the followed instrument's.
    assert_eq!(unclassified[0]["profileLooked"], true);
    assert_eq!(body["sectors"]["unclassified"][0]["reason"], "NO_DATA");

    // Axis by axis: the line's own country stays, the sector it lacks comes from the followed one.
    sql(
        &app,
        &format!(
            "UPDATE security_profile SET status = 'OK', asset_type = 'STOCK', country_key = 'BE' WHERE ticker = '{LOYALTY}';              UPDATE security_profile SET status = 'OK', sector_key = 'basic-materials', country_key = 'FR'              WHERE ticker = '{ORDINARY}'"
        ),
    )
    .await;
    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(body["unclassified"], json!([]));
    assert_eq!(
        slices(&body["sectors"]),
        [("basic-materials".to_owned(), "1800.00".to_owned())]
    );
    assert_eq!(
        slices(&body["countries"]),
        [("BE".to_owned(), "1800.00".to_owned())]
    );
    let view = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/{LOYALTY}/classification"),
    )
    .await;
    assert_eq!(view["inferredSectorKey"], "basic-materials");
    assert_eq!(view["inferredCountryKey"], "BE");
    // Only the axis the followed instrument gave names it.
    assert_eq!(view["inferredSectorFrom"], ORDINARY);
    assert!(view.get("inferredCountryFrom").is_none(), "{view}");
}

#[tokio::test]
async fn the_profile_refresh_covers_the_instruments_aliases_follow() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;
    let refreshed = client
        .post("/api/analysis/security-profiles/refresh")
        .send()
        .await;
    assert_eq!(refreshed.status, 202);
    assert_eq!(refreshed.json()["queuedTickers"], 2);
    let tickers = picsou::accounts::analysis::profiles::refresh_tickers(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tickers.into_iter().collect::<Vec<_>>(), [ORDINARY, LOYALTY]);
}

#[tokio::test]
async fn a_line_without_a_mark_shows_the_one_of_the_instrument_it_follows() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    holding(&app, pea, "OWNSHARE", "1", None).await;
    holding(&app, pea, "PLAIN", "1", None).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;
    alias(&app, alice, "OWNSHARE", ORDINARY).await;
    picsou::db::query(
        "INSERT INTO instrument_logo (ticker, status, image, content_type, attempted_at, fetched_at) \
         VALUES ($1, 'STORED', $2, 'image/png', $3, $3), ('OWNSHARE', 'STORED', $2, 'image/png', $4, $4)",
    )
    .bind(ORDINARY)
    .bind(vec![0x89u8, b'P', b'N', b'G'])
    .bind(app.state.clock.now())
    .bind(app.state.clock.now() - chrono::Duration::seconds(10))
    .execute(&app.state.db)
    .await
    .expect("logos");
    let at = app.state.clock.now().timestamp();
    let own_at = at - 10;

    let logo_of = |lines: &Value, ticker: &str| {
        lines
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["ticker"] == ticker)
            .map(|l| l["logoUrl"].clone())
            .unwrap()
    };
    for lines in [
        get_json(&client, &format!("/api/accounts/{pea}/holdings")).await,
        get_json(&client, &format!("/api/accounts/holdings?accountIds={pea}")).await
            [pea.to_string()]
        .clone(),
    ] {
        assert_eq!(
            logo_of(&lines, LOYALTY),
            format!("/api/instrument-logos/{ORDINARY}?v={at}")
        );
        assert_eq!(
            logo_of(&lines, "OWNSHARE"),
            format!("/api/instrument-logos/OWNSHARE?v={own_at}")
        );
        assert!(logo_of(&lines, "PLAIN").is_null());
    }
}

#[tokio::test]
async fn the_security_insight_of_a_line_says_nothing_falls_back_to_the_followed_instrument() {
    let yahoo = MockServer::start().await;
    let empty = MockServer::start().await;
    for (isin, quotes) in [
        (LOYALTY, json!([])),
        (
            ORDINARY,
            json!([{"symbol": "AI.PA", "quoteType": "EQUITY", "isYahooFinance": true, "sector": "Basic Materials"}]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/v1/finance/search"))
            .and(query_param("q", isin))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"quotes": quotes})))
            .mount(&yahoo)
            .await;
    }
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", empty.uri())
        .env("JUSTETF_BASE_URL", empty.uri())
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (_, stranger) = signed_in(&app, "bob").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;

    // Without the line, the instrument's own insight only.
    assert_eq!(
        get_json(&client, &format!("/api/securities/{LOYALTY}/insight")).await,
        json!({"ticker": LOYALTY, "assetType": "UNKNOWN"})
    );
    let followed = format!("/api/securities/{LOYALTY}/insight?accountId={pea}&line={LOYALTY}");
    assert_eq!(
        get_json(&client, &followed).await,
        json!({"ticker": LOYALTY, "assetType": "STOCK", "followed": ORDINARY})
    );
    // An account the caller cannot read gives nothing away.
    assert_eq!(stranger.get(&followed).send().await.status, 404);
}

#[tokio::test]
async fn an_axis_nothing_gives_keeps_the_lines_own_lookup_state() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    price(&app, LOYALTY, "180").await;
    sql(
        &app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, isin, sector_key, status, created_at, updated_at) VALUES \
             ('{LOYALTY}', 'UNKNOWN', '{LOYALTY}', NULL, 'FAILED', now(), now()), \
             ('{ORDINARY}', 'STOCK', '{ORDINARY}', 'basic-materials', 'OK', now(), now())"
        ),
    )
    .await;
    alias(&app, alice, LOYALTY, ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    // The sector comes from the followed share; the country nobody gives stays the line's
    // failed lookup, to be retried, not a lookup that found nothing.
    assert_eq!(
        slices(&body["sectors"]),
        [("basic-materials".to_owned(), "1800.00".to_owned())]
    );
    assert_eq!(
        body["countries"]["unclassified"][0]["reason"],
        "LOOKUP_FAILED"
    );
    let view = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/{LOYALTY}/classification"),
    )
    .await;
    assert_eq!(view["inferredSectorFrom"], ORDINARY);
    assert_eq!(view["profileLooked"], true);
}

#[tokio::test]
async fn the_viewers_own_alias_decides_a_ticker_held_on_several_owners_accounts() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;
    // Bob's shared account comes first: without the rule, his alias would decide.
    let shared = simple(&app, bob, "PEA", "0").await;
    share(&app, shared, bob, "50").await;
    share(&app, shared, alice, "50").await;
    let own = simple(&app, alice, "PEA", "0").await;
    holding(&app, shared, LOYALTY, "10", None).await;
    holding(&app, own, LOYALTY, "10", None).await;
    price(&app, LOYALTY, "100").await;
    sql(
        &app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, sector_key, country_key, status, created_at, updated_at) VALUES \
             ('{ORDINARY}', 'STOCK', 'basic-materials', 'FR', 'OK', now(), now()), \
             ('OTHER', 'STOCK', 'energy', 'US', 'OK', now(), now())"
        ),
    )
    .await;
    alias(&app, bob, LOYALTY, "OTHER").await;
    alias(&app, alice, LOYALTY, ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(
        slices(&body["sectors"]),
        [("basic-materials".to_owned(), "1500.00".to_owned())]
    );
}

#[tokio::test]
async fn the_viewers_alias_decides_even_when_their_own_line_has_no_value() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;
    let shared = simple(&app, bob, "PEA", "0").await;
    share(&app, shared, bob, "50").await;
    share(&app, shared, alice, "50").await;
    let own = simple(&app, alice, "PEA", "0").await;
    holding(&app, shared, LOYALTY, "10", None).await;
    // No quote anywhere: Alice's line counts for nothing, Bob's for the bank's value.
    holding(&app, own, LOYALTY, "10", None).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET provider_value_eur = 1000 WHERE account_id = {shared}; \
             INSERT INTO security_profile (ticker, asset_type, sector_key, country_key, status, created_at, updated_at) VALUES \
             ('{ORDINARY}', 'STOCK', 'basic-materials', 'FR', 'OK', now(), now()), \
             ('OTHER', 'STOCK', 'energy', 'US', 'OK', now(), now())"
        ),
    )
    .await;
    alias(&app, bob, LOYALTY, "OTHER").await;
    alias(&app, alice, LOYALTY, ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(
        slices(&body["sectors"]),
        [("basic-materials".to_owned(), "500.00".to_owned())]
    );
}

#[tokio::test]
async fn an_alias_that_outlived_the_viewers_line_leaves_a_co_owners_line_alone() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;
    let shared = simple(&app, bob, "PEA", "0").await;
    share(&app, shared, bob, "50").await;
    share(&app, shared, alice, "50").await;
    holding(&app, shared, LOYALTY, "10", None).await;
    price(&app, LOYALTY, "100").await;
    sql(
        &app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, sector_key, country_key, status, created_at, updated_at) VALUES \
             ('{ORDINARY}', 'STOCK', 'basic-materials', 'FR', 'OK', now(), now()), \
             ('OTHER', 'STOCK', 'energy', 'US', 'OK', now(), now())"
        ),
    )
    .await;
    alias(&app, bob, LOYALTY, "OTHER").await;
    // Alice sold her line: she could neither see nor remove this alias from Bob's.
    alias(&app, alice, LOYALTY, ORDINARY).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(
        slices(&body["sectors"]),
        [("energy".to_owned(), "500.00".to_owned())]
    );
}
