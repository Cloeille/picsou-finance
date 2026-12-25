//! What a pushed snapshot says of its lines (#1264): a sector, a country and a tier. They are
//! written for a line no market quotes, counted and left out for a listed one, and the
//! member's own classification wins.

use picsou::testing::{Client, TestApp};
use reqwest::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::snapshot_hook::{d, envelope, push};

pub(super) const LISTED: &str = "FR0019990001";

pub(super) struct Fixture {
    pub(super) app: TestApp,
    pub(super) alice: Client,
    pub(super) key: String,
}

pub(super) async fn fixture() -> Fixture {
    let app = TestApp::with_admin().await;
    let (user_id, _) = app.create_member("alice", "password-1234").await;
    let key = app.create_access_key(user_id, &["accounts:write"]).await;
    let alice = app.login("alice", "password-1234").await;
    Fixture { app, alice, key }
}

/// A portfolio worth 3000: a deal no market quotes, worth 1000, and a listed line worth 2000.
/// `said` is what the snapshot says of each.
pub(super) fn portfolio(said_of_the_deal: Value, said_of_the_listed_line: Value) -> Value {
    let mut deal =
        json!({"id": "deal-1", "name": "Acme Robotics", "quantity": "10", "value": "1000.00"});
    let mut listed = json!({"id": "line-2", "name": "Northwind Energy", "isin": LISTED,
        "quantity": "20", "value": "2000.00"});
    for (line, said) in [
        (&mut deal, said_of_the_deal),
        (&mut listed, said_of_the_listed_line),
    ] {
        line.as_object_mut()
            .unwrap()
            .extend(said.as_object().unwrap().clone());
    }
    envelope(json!([{
        "id": "portfolio", "name": "My Club portfolio", "type": "BROKERAGE", "currency": "EUR",
        "balance": "3000.00", "holdings": [deal, listed],
    }]))
}

/// The code the deal is stored under: its account's own.
pub(super) async fn deal_code(app: &TestApp, account_id: i64) -> String {
    picsou::db::query_scalar(
        "SELECT ticker FROM account_holding WHERE account_id = $1 AND ticker LIKE 'UNLISTED-%'",
    )
    .bind(account_id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// A slice of a stored profile: its kind, its key and its weight.
type Slice = (String, String, Decimal);
/// A stored profile: its sector, its country and its slices.
type Profile = (Option<String>, Option<String>, Vec<Slice>);

/// The keys of a stored profile, and its slices of each kind in the order they were sent.
async fn profile(app: &TestApp, ticker: &str) -> Option<Profile> {
    let row: Option<(i64, Option<String>, Option<String>)> = picsou::db::query_as(
        "SELECT id, sector_key, country_key FROM security_profile WHERE ticker = $1",
    )
    .bind(ticker)
    .fetch_optional(&app.state.db)
    .await
    .unwrap();
    let (id, sector, country) = row?;
    let slices = picsou::db::query_as(
        "SELECT kind, label, percent FROM security_composition_slice WHERE profile_id = $1 \
         ORDER BY kind, id",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    Some((sector, country, slices))
}

/// The sector slices of the member's diversification, by their key.
async fn sectors(client: &Client) -> Vec<String> {
    let body = client
        .get("/api/analysis/diversification")
        .send()
        .await
        .json();
    body["sectors"]["slices"]
        .as_array()
        .expect("slices")
        .iter()
        .map(|slice| slice["label"].as_str().unwrap().to_owned())
        .collect()
}

fn slice(kind: &str, label: &str, percent: &str) -> Slice {
    (kind.to_owned(), label.to_owned(), d(percent))
}

#[tokio::test]
async fn a_line_no_market_quotes_takes_what_its_source_says_and_a_listed_one_does_not() {
    let f = fixture().await;
    let said = json!({
        "wealthTier": "EQUITY", "sector": "technology",
        "countries": [{"key": "FR", "weight": "70"}, {"key": "DE", "weight": "30"}],
    });
    let of_the_listed = json!({"sector": "energy", "country": "FR"});
    let (status, answer) = push(&f.app, &f.key, &portfolio(said, of_the_listed)).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let account = &answer["accounts"][0];
    let id = account["accountId"].as_i64().unwrap();
    assert_eq!(
        account["classified"],
        json!({"stored": 1, "skippedListed": 1})
    );

    let code = deal_code(&f.app, id).await;
    assert_eq!(
        profile(&f.app, &code).await,
        Some((
            Some("technology".to_owned()),
            None,
            vec![slice("COUNTRY", "FR", "70"), slice("COUNTRY", "DE", "30")]
        ))
    );
    let tier: Option<String> = picsou::db::query_scalar(
        "SELECT provider_wealth_tier FROM account_holding WHERE account_id = $1 AND ticker = $2",
    )
    .bind(id)
    .bind(&code)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(tier.as_deref(), Some("EQUITY"));
    // The listed instrument is every member's: nothing a source says of it is written.
    let listed = profile(&f.app, LISTED).await;
    assert!(listed.is_none_or(|(sector, country, slices)| {
        sector.is_none() && country.is_none() && slices.is_empty()
    }));

    // The analysis reads it.
    assert!(sectors(&f.alice).await.contains(&"technology".to_owned()));

    // What the member classifies themselves wins over the source.
    let typed = f
        .alice
        .put(&format!(
            "/api/accounts/{id}/holdings/{code}/classification"
        ))
        .json(&json!({"sectorKey": "energy"}))
        .send()
        .await;
    assert!(typed.status.is_success(), "{}", typed.text());
    let filed = sectors(&f.alice).await;
    assert!(filed.contains(&"energy".to_owned()), "{filed:?}");
    assert!(!filed.contains(&"technology".to_owned()), "{filed:?}");

    // The source says another sector and nothing of the country: the country stays, since
    // absent never erases.
    let (_, answer) = push(
        &f.app,
        &f.key,
        &portfolio(json!({"sector": "healthcare"}), json!({})),
    )
    .await;
    let account = &answer["accounts"][0];
    assert_eq!(
        account["classified"],
        json!({"stored": 1, "skippedListed": 0})
    );
    assert_eq!(
        profile(&f.app, &code).await,
        Some((
            Some("healthcare".to_owned()),
            None,
            vec![slice("COUNTRY", "FR", "70"), slice("COUNTRY", "DE", "30")]
        ))
    );
    // And the member's own sector still wins.
    assert!(sectors(&f.alice).await.contains(&"energy".to_owned()));

    // A breakdown replaces the key of its axis, and one key replaces a breakdown.
    let said = json!({
        "sectors": [{"key": "technology", "weight": "60"}, {"key": "other", "weight": "40"}],
        "country": "XU",
    });
    let (status, answer) = push(&f.app, &f.key, &portfolio(said, json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        profile(&f.app, &code).await,
        Some((
            None,
            Some("XU".to_owned()),
            vec![
                slice("SECTOR", "technology", "60"),
                slice("SECTOR", "other", "40")
            ]
        ))
    );
}

/// Pushes the portfolio once for each case and expects the 422 that names the field of the deal
/// and holds the word.
pub(super) async fn assert_each_is_refused(f: &Fixture, cases: Vec<(Value, &str, &str)>) {
    let path = "snapshot.accounts[0].holdings[0]";
    for (said, field, word) in cases {
        let (status, answer) = push(&f.app, &f.key, &portfolio(said, json!({}))).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}: {answer}"
        );
        let message = answer["errors"][format!("{path}.{field}")]
            .as_str()
            .unwrap_or_default();
        assert!(message.contains(word), "{field}: {answer}");
    }
}

#[tokio::test]
async fn a_tier_left_out_is_the_one_the_line_has() {
    let f = fixture().await;
    let said = json!({"wealthTier": "ALTERNATIVE"});
    push(&f.app, &f.key, &portfolio(said, json!({}))).await;
    let (status, answer) = push(&f.app, &f.key, &portfolio(json!({}), json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = answer["accounts"][0]["accountId"].as_i64().unwrap();
    let tiers: Vec<(String, Option<String>)> = picsou::db::query_as(
        "SELECT name, provider_wealth_tier FROM account_holding WHERE account_id = $1 ORDER BY name",
    )
    .bind(id)
    .fetch_all(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        tiers,
        [
            ("Acme Robotics".to_owned(), Some("ALTERNATIVE".to_owned())),
            ("Northwind Energy".to_owned(), None)
        ]
    );
}

#[tokio::test]
async fn what_a_line_says_outside_the_contract_names_its_field() {
    let f = fixture().await;
    let share = |key: &str, weight: &str| json!({"key": key, "weight": weight});
    let cases = vec![
        (
            json!({"wealthTier": "GROWTH"}),
            "wealthTier",
            "must be one of",
        ),
        (json!({"sector": "software"}), "sector", "must be one of"),
        (json!({"country": "fr"}), "country", "two capitals"),
        (
            json!({"sector": "energy", "sectors": [share("energy", "100")]}),
            "sector",
            "stated once",
        ),
        (
            json!({"country": "FR", "countries": [share("FR", "100")]}),
            "country",
            "stated once",
        ),
        (json!({"sectors": []}), "sectors", "1 to 20 shares"),
        (
            json!({"sectors": [share("software", "100")]}),
            "sectors[0].key",
            "this axis reads",
        ),
        (
            json!({"countries": [share("France", "100")]}),
            "countries[0].key",
            "this axis reads",
        ),
        (
            json!({"sectors": [share("energy", "50"), share("energy", "50")]}),
            "sectors[1].key",
            "once",
        ),
        (
            json!({"sectors": [share("energy", "0")]}),
            "sectors[0].weight",
            "share in percent",
        ),
        (
            json!({"sectors": [share("energy", "100.5")]}),
            "sectors[0].weight",
            "share in percent",
        ),
        (
            json!({"sectors": [share("energy", "1.0005")]}),
            "sectors[0].weight",
            "share in percent",
        ),
        (
            json!({"sectors": [share("energy", "60"), share("utilities", "41.5")]}),
            "sectors",
            "101 at most",
        ),
    ];
    assert_each_is_refused(&f, cases).await;
}
