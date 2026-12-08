//! The security insight endpoint: crypto registry, quote source, and persisted ISIN forwarding.

use picsou::testing::TestApp;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::analysis_support::{get_json, signed_in};

#[tokio::test]
async fn a_registered_coin_is_crypto_and_anything_else_unknown_without_a_quote_source() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    assert_eq!(
        get_json(&client, "/api/securities/eth/insight").await,
        json!({"ticker": "ETH", "assetType": "CRYPTO"})
    );
    assert_eq!(
        get_json(&client, "/api/securities/PSUNKNOWN/insight?name=Amundi").await,
        json!({"ticker": "PSUNKNOWN", "assetType": "UNKNOWN"})
    );
    assert_eq!(
        app.client()
            .get("/api/securities/ETH/insight")
            .send()
            .await
            .status,
        401
    );
}

/// The insight of a line held under `isin` (#1102) when Yahoo's search answers `quotes` for it and
/// no fund publishes a composition.
async fn insight_by_isin(isin: &str, quotes: serde_json::Value) -> serde_json::Value {
    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", isin))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"quotes": quotes})))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;
    let (_, client) = signed_in(&app, "alice").await;
    get_json(&client, &format!("/api/securities/{isin}/insight")).await
}

#[tokio::test]
async fn a_share_asked_by_its_isin_is_a_stock() {
    let quotes = json!([
        // A match Yahoo does not index itself says nothing about the security.
        {"symbol": "0P0000XXXX", "quoteType": "MUTUALFUND", "isYahooFinance": false},
        {"symbol": "MC.PA", "quoteType": "EQUITY", "isYahooFinance": true, "sector": "Consumer Cyclical"}
    ]);
    assert_eq!(
        insight_by_isin("FR0000121014", quotes).await,
        json!({"ticker": "FR0000121014", "assetType": "STOCK"})
    );
}

#[tokio::test]
async fn an_isin_with_a_fund_listing_is_not_a_stock() {
    // Yahoo files an exchange-traded commodity as a share on one exchange and as a fund on
    // another: it must not get a share's profile (a country read from its ISIN).
    let quotes = json!([
        {"symbol": "PHAU.L", "quoteType": "EQUITY", "isYahooFinance": true},
        {"symbol": "JE00B1VS3770.SG", "quoteType": "MUTUALFUND", "isYahooFinance": true}
    ]);
    assert_eq!(
        insight_by_isin("JE00B1VS3770", quotes).await,
        json!({"ticker": "JE00B1VS3770", "assetType": "ETF"})
    );
}

#[tokio::test]
async fn an_isin_filed_as_equity_without_a_sector_stays_unknown() {
    // An exchange-traded commodity Yahoo files as a share on every exchange. No listing carries
    // the sector a share's listing has, so nothing says it is one.
    let quotes = json!([
        {"symbol": "GBS.L", "quoteType": "EQUITY", "isYahooFinance": true},
        {"symbol": "OGG9.L", "quoteType": "EQUITY", "isYahooFinance": true}
    ]);
    assert_eq!(
        insight_by_isin("GB00B00FHZ82", quotes).await,
        json!({"ticker": "GB00B00FHZ82", "assetType": "UNKNOWN"})
    );
}

#[tokio::test]
async fn insight_endpoint_reads_stored_isin_from_security_profile() {
    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/CW8.PA"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{"meta": {"instrumentType": "ETF"}}], "error": null}
        })))
        .mount(&yahoo)
        .await;
    // Boursorama resolves via the stored ISIN rather than bare ticker.
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .and(query_param("query", "LU1681043599"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/cours/1rTCW8/"))
        .mount(&boursorama)
        .await;
    let html = r#"
        <script>
        {"id":"regional","amChartData":[{"name":"États-Unis","value":70.00}]}
        {"id":"sector","amChartData":[{"name":"Technologie","value":25.00}]}
        </script>
    "#;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/1rTCW8/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(html))
        .mount(&boursorama)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;
    let (_, client) = signed_in(&app, "alice").await;
    picsou::db::query(
        "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
         VALUES ('CW8.PA', 'ETF', 'LU1681043599', 'NEVER_FETCHED', now(), now())",
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    let resp = get_json(&client, "/api/securities/cw8.pa/insight").await;
    assert_eq!(resp["assetType"], "ETF");
    assert_eq!(resp["composition"]["countries"][0]["label"], "US");
    assert_eq!(resp["composition"]["sectors"][0]["label"], "technology");
}
