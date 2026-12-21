//! A line that follows another instrument's price (#1034) charts that instrument's prices: the
//! daily history and the day's hourly series of /api/prices/{ticker}.

use picsou::testing::TestApp;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::analysis_support::{get_json, holding, share, signed_in, simple, sql};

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

async fn priced(app: &TestApp, ticker: &str, days: &[(&str, &str)]) {
    for (date, eur) in days {
        sql(
            app,
            &format!(
                "INSERT INTO price_snapshot (ticker, date, price_eur) \
                 VALUES ('{ticker}', '{date}', {eur})"
            ),
        )
        .await;
    }
}

/// Each point as (date, price, followed), the price as its JSON text.
fn points(history: &Value) -> Vec<(String, String, Option<String>)> {
    history
        .as_array()
        .expect("an array")
        .iter()
        .map(|p| {
            (
                p["date"].as_str().unwrap().to_owned(),
                p["priceEur"].to_string(),
                p["followed"].as_str().map(str::to_owned),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_line_that_follows_another_price_charts_it_and_its_own_price_wins() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;
    priced(
        &app,
        ORDINARY,
        &[
            ("2026-01-12", "180.5"),
            ("2026-01-13", "181"),
            ("2026-01-14", "182"),
        ],
    )
    .await;
    priced(&app, LOYALTY, &[("2026-01-13", "199")]).await;

    let expected = vec![
        (
            "2026-01-12".to_owned(),
            "180.5".to_owned(),
            Some(ORDINARY.to_owned()),
        ),
        ("2026-01-13".to_owned(), "199".to_owned(), None),
        (
            "2026-01-14".to_owned(),
            "182".to_owned(),
            Some(ORDINARY.to_owned()),
        ),
    ];
    for path in [
        format!("/api/prices/{LOYALTY}/history?accountId={pea}"),
        format!(
            "/api/prices/{}/history?accountId={pea}&line={}",
            LOYALTY.to_lowercase(),
            LOYALTY.to_lowercase()
        ),
    ] {
        let history = get_json(&client, &path).await;
        let got: Vec<_> = points(&history)
            .into_iter()
            .map(|(d, p, f)| {
                (
                    d,
                    p.trim_end_matches('0').trim_end_matches('.').to_owned(),
                    f,
                )
            })
            .collect();
        assert_eq!(got, expected, "{path}");
    }
    // A request that does not name the account (an older panel) keeps the instrument's own.
    let legacy = get_json(&client, &format!("/api/prices/{LOYALTY}/history")).await;
    assert_eq!(points(&legacy).len(), 1);
    assert_eq!(points(&legacy)[0].2, None);
    // The instrument followed charts its own prices, unmarked: one hop, not the other way.
    let ordinary = get_json(&client, &format!("/api/prices/{ORDINARY}/history")).await;
    assert!(points(&ordinary).iter().all(|(_, _, f)| f.is_none()));
    assert_eq!(points(&ordinary).len(), 3);
}

#[tokio::test]
async fn a_line_asked_by_its_isin_follows_the_alias_of_its_ticker() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    holding(&app, cto, "AIPRIME", "4", None).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = '{LOYALTY}' WHERE ticker = 'AIPRIME'"),
    )
    .await;
    alias(&app, alice, "AIPRIME", ORDINARY).await;
    // An alias keyed on the ISIN string loses to the line's own: the one that values the line.
    alias(&app, alice, LOYALTY, "PSY").await;
    priced(&app, ORDINARY, &[("2026-01-14", "182")]).await;
    priced(&app, "PSY", &[("2026-01-14", "7")]).await;

    let history = get_json(
        &client,
        &format!("/api/prices/{LOYALTY}/history?accountId={cto}"),
    )
    .await;
    assert_eq!(history[0]["followed"], json!(ORDINARY));
    assert_eq!(history.as_array().unwrap().len(), 1);

    // Another listing of the same security on the account, following another price: each
    // panel names its line, and draws that line's alias, whatever their shared ISIN.
    holding(&app, cto, "AIOTHER", "1", None).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = '{LOYALTY}' WHERE ticker = 'AIOTHER'"),
    )
    .await;
    alias(&app, alice, "AIOTHER", "PSZ").await;
    priced(&app, "PSZ", &[("2026-01-14", "9")]).await;
    for (line, target) in [("AIPRIME", ORDINARY), ("aiother", "PSZ")] {
        let history = get_json(
            &client,
            &format!("/api/prices/{LOYALTY}/history?accountId={cto}&line={line}"),
        )
        .await;
        assert_eq!(history[0]["followed"], json!(target), "{line}");
    }
    // A panel requests the ISIN, but the history can have an own quote under the ticker.
    priced(&app, "AIPRIME", &[("2026-01-14", "186.5")]).await;
    let quoted = get_json(
        &client,
        &format!("/api/prices/{LOYALTY}/history?accountId={cto}&line=aiprime"),
    )
    .await;
    assert_eq!(quoted[0]["priceEur"].as_f64(), Some(186.5));
    assert!(quoted[0].get("followed").is_none());
    // A named line the account does not hold borrows nothing.
    let absent = get_json(
        &client,
        &format!("/api/prices/{LOYALTY}/history?accountId={cto}&line=NOTHELD"),
    )
    .await;
    assert_eq!(absent, json!([]));
}

#[tokio::test]
async fn a_co_owner_charts_the_owners_alias_and_a_stranger_gets_a_404() {
    let app = TestApp::with_admin().await;
    let (alice, _) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let (_, carol_client) = signed_in(&app, "carol").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    share(&app, pea, alice, "60").await;
    share(&app, pea, bob, "40").await;
    holding(&app, pea, LOYALTY, "10", None).await;
    alias(&app, alice, LOYALTY, ORDINARY).await;
    // Alice's alias of a line her shared account does not hold stays hers.
    alias(&app, alice, "FR0000000001", "PSY").await;
    priced(&app, ORDINARY, &[("2026-01-14", "182")]).await;
    priced(&app, "PSY", &[("2026-01-14", "7")]).await;

    let shared = get_json(
        &bob_client,
        &format!("/api/prices/{LOYALTY}/history?accountId={pea}"),
    )
    .await;
    assert_eq!(shared[0]["followed"], json!(ORDINARY));
    // Bob has no alias of his own: without the account, nothing is borrowed.
    let own = get_json(&bob_client, &format!("/api/prices/{LOYALTY}/history")).await;
    assert_eq!(own, json!([]));
    let probe = get_json(
        &bob_client,
        &format!("/api/prices/FR0000000001/history?accountId={pea}"),
    )
    .await;
    assert_eq!(probe, json!([]));
    // A held ISIN can also be the ticker of a private line. Its alias is keyed by ticker.
    holding(&app, pea, "SHARED", "1", None).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = 'FR0000000001' WHERE account_id = {pea} AND ticker = 'SHARED'"),
    )
    .await;
    let shared_isin = get_json(
        &bob_client,
        &format!("/api/prices/FR0000000001/history?accountId={pea}"),
    )
    .await;
    assert_eq!(shared_isin, json!([]));
    let stranger = carol_client
        .get(&format!("/api/prices/{LOYALTY}/history?accountId={pea}"))
        .send()
        .await;
    assert_eq!(stranger.status, 404);
    let malformed = bob_client
        .get(&format!("/api/prices/{LOYALTY}/history?accountId=x"))
        .send()
        .await;
    assert_eq!(malformed.status, 400);
}

#[tokio::test]
async fn a_line_without_an_hourly_series_draws_the_one_it_follows() {
    let yahoo = MockServer::start().await;
    let coingecko = MockServer::start().await;
    let loomis = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/fr/or/cotation-produits/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<div class="raterow"><a href="/produit/20-francs-napoleon/">N</a>
               <span>Cotation du <span>14/01/2026</span></span><div class="col col_price">709,90&nbsp;€</div></div>"#,
        ))
        .mount(&loomis)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("COINGECKO_BASE_URL", coingecko.uri())
        .env("PRECIOUS_METALS_BASE_URL", loomis.uri())
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    // An hourly series can be available before the first successful daily backfill.
    let coin = "GOLD:NAPOLEON-20F";
    holding(&app, cto, coin, "1", None).await;
    alias(&app, alice, coin, "OTHER").await;
    let own = get_json(
        &client,
        &format!("/api/prices/{coin}/intraday?accountId={cto}"),
    )
    .await;
    assert_eq!(own.as_array().unwrap().len(), 25);
    assert!(
        own.as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("followed").is_none())
    );
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = '{LOYALTY}' WHERE account_id = {cto} AND ticker = '{coin}'"),
    )
    .await;
    let own_by_isin = get_json(
        &client,
        &format!("/api/prices/{LOYALTY}/intraday?accountId={cto}&line={coin}"),
    )
    .await;
    assert_eq!(own_by_isin, own);
    sql(
        &app,
        &format!("DELETE FROM price_alias WHERE member_id = {alice} AND ticker = '{coin}'"),
    )
    .await;

    holding(&app, cto, "COIN", "2", None).await;
    alias(&app, alice, "COIN", "GOLD:NAPOLEON-20F").await;

    let day = get_json(
        &client,
        &format!("/api/prices/COIN/intraday?accountId={cto}"),
    )
    .await;
    let day = day.as_array().unwrap();
    assert_eq!(day.len(), 25);
    assert_eq!(day[0]["priceEur"].to_string(), "709.90");
    assert!(day.iter().all(|p| p["followed"] == "GOLD:NAPOLEON-20F"));
    // The panel names its line: another held line, not listed under COIN, lends nothing.
    holding(&app, cto, "STRAY", "1", None).await;
    alias(&app, alice, "STRAY", "GOLD:NAPOLEON-20F").await;
    let named = get_json(
        &client,
        &format!("/api/prices/COIN/intraday?accountId={cto}&line=coin"),
    )
    .await;
    assert_eq!(named.as_array().unwrap().len(), 25);
    let stray = get_json(
        &client,
        &format!("/api/prices/COIN/intraday?accountId={cto}&line=STRAY"),
    )
    .await;
    assert_eq!(stray, json!([]));
    // A line without an alias still has no series.
    let none = get_json(&client, "/api/prices/OTHER/intraday").await;
    assert_eq!(none, json!([]));
    // A priced line whose market is closed stays empty: another market's day is not its own.
    holding(&app, cto, "PRICED", "1", None).await;
    alias(&app, alice, "PRICED", "GOLD:NAPOLEON-20F").await;
    priced(&app, "PRICED", &[("2026-01-14", "12")]).await;
    let closed = get_json(
        &client,
        &format!("/api/prices/PRICED/intraday?accountId={cto}"),
    )
    .await;
    assert_eq!(closed, json!([]));
    // The panel sends an ISIN when available. It must keep the same closed-market view.
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = '{ORDINARY}' WHERE account_id = {cto} AND ticker = 'PRICED'"),
    )
    .await;
    for suffix in ["&line=priced", ""] {
        let closed_by_isin = get_json(
            &client,
            &format!("/api/prices/{ORDINARY}/intraday?accountId={cto}{suffix}"),
        )
        .await;
        assert_eq!(closed_by_isin, json!([]));
    }
    // The account is checked whatever the series: a stranger gets a 404.
    let (_, carol) = signed_in(&app, "carol").await;
    let stranger = carol
        .get(&format!("/api/prices/OTHER/intraday?accountId={cto}"))
        .send()
        .await;
    assert_eq!(stranger.status, 404);
}
