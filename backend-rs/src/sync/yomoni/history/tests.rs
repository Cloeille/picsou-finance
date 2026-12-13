use super::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const CONTRACT: Uuid = Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
const COMPARTMENT: Uuid = Uuid::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111);

fn jwt(claims: Value) -> String {
    let encode = |v: &Value| URL_SAFE_NO_PAD.encode(serde_json::to_vec(v).unwrap());
    format!(
        "{}.{}.signature",
        encode(&json!({ "alg": "RS256" })),
        encode(&claims)
    )
}

fn positions(value: Value) -> Vec<Position> {
    serde_json::from_value(value).unwrap()
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn user_id_reads_the_yomoni_claim_then_sub() {
    assert_eq!(
        user_id(&jwt(
            json!({ "sub": "cognito-sub", "custom:yomoni_id": "4242" })
        ))
        .as_deref(),
        Some("4242")
    );
    assert_eq!(
        user_id(&jwt(json!({ "sub": "0a1b2c3d-sub" }))).as_deref(),
        Some("0a1b2c3d-sub")
    );
}

#[test]
fn user_id_refuses_what_is_not_a_plain_id_in_a_jwt() {
    assert_eq!(user_id("id-tok-1"), None);
    assert_eq!(user_id("a.not-base64!.c"), None);
    assert_eq!(
        user_id(&jwt(json!({ "email": "fixture@example.com" }))),
        None
    );
    assert_eq!(
        user_id(&jwt(json!({ "custom:yomoni_id": "../admin" }))),
        None
    );
    assert_eq!(user_id(&jwt(json!({ "custom:yomoni_id": "" }))), None);
    assert_eq!(user_id(&jwt(json!({ "custom:yomoni_id": 42 }))), None);
}

#[test]
fn dates_are_a_day_or_a_date_time_on_that_day() {
    assert_eq!(parse_date("2025-03-04"), Some(day(2025, 3, 4)));
    assert_eq!(parse_date("2025-03-04T00:00:00"), Some(day(2025, 3, 4)));
    assert_eq!(parse_date("04/03/2025"), None);
    assert_eq!(parse_date("2025-03-04 00:00"), None);
    assert_eq!(parse_date(""), None);
}

#[test]
fn series_prefers_the_estimate_and_sorts_by_date() {
    let series = parse_series(positions(json!([
        { "date": "2025-01-03", "montantEuros": 110.0, "montantEstimeEuros": null,
          "sommeApport": 100.0, "sommeRetrait": 0.0, "sommeApportRetrait": 100.0 },
        { "date": "2025-01-02", "montantEuros": 100.0, "montantEstimeEuros": 101.5,
          "sommeApport": 100.0, "sommeRetrait": 0.0, "sommeApportRetrait": 100.0 }
    ])))
    .unwrap();
    assert_eq!(
        series,
        vec![
            HistoryPoint {
                date: day(2025, 1, 2),
                balance: Decimal::new(1015, 1),
                invested: Decimal::new(100, 0),
            },
            HistoryPoint {
                date: day(2025, 1, 3),
                balance: Decimal::new(110, 0),
                invested: Decimal::new(100, 0),
            },
        ]
    );
    assert_eq!(parse_series(Vec::new()), Ok(Vec::new()));
}

#[test]
fn one_bad_point_refuses_the_whole_series() {
    let ok = json!({ "date": "2025-01-02", "montantEuros": 1.0, "sommeApportRetrait": 1.0 });
    let cases = [
        (
            json!({ "date": "02/01/2025", "montantEuros": 1.0, "sommeApportRetrait": 1.0 }),
            "unreadable date",
        ),
        (ok.clone(), "duplicate date"),
        (
            json!({ "date": "2025-01-03", "sommeApportRetrait": 1.0 }),
            "missing value",
        ),
        (
            json!({ "date": "2025-01-03", "montantEuros": 1.0 }),
            "missing net invested",
        ),
        (
            json!({ "date": "2025-01-03", "montantEuros": -1.0, "sommeApportRetrait": 1.0 }),
            "negative value",
        ),
        (
            json!({ "date": "2025-01-03", "montantEuros": 1e20, "sommeApportRetrait": 1.0 }),
            "amount out of range",
        ),
    ];
    for (bad, cause) in cases {
        assert_eq!(
            parse_series(positions(json!([ok.clone(), bad]))),
            Err(cause)
        );
    }
}

#[test]
fn a_withdrawn_contract_may_show_a_negative_net_invested() {
    let series = parse_series(positions(json!([
        { "date": "2025-01-02", "montantEuros": 30.0, "sommeApportRetrait": -5.0 }
    ])))
    .unwrap();
    assert_eq!(series[0].invested, Decimal::new(-5, 0));
}

#[tokio::test]
async fn read_returns_the_series_or_none_without_failing() {
    let mock = MockServer::start().await;
    let client = super::super::client::http_client();
    let route = format!(
        "/users/4242/patrimoine/enveloppes/{CONTRACT}/compartiments/{COMPARTMENT}/positions"
    );
    Mock::given(method("GET"))
        .and(path(route.as_str()))
        .and(header("authorization", "Bearer tok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "date": "2025-01-02", "montantEuros": 10.0, "sommeApportRetrait": 9.0 }
        ])))
        .mount(&mock)
        .await;
    let read_with = |user: Option<&'static str>, token: &'static str| {
        let client = client.clone();
        let base = mock.uri();
        async move { read(&client, &base, user, CONTRACT, COMPARTMENT, token).await }
    };

    let series = read_with(Some("4242"), "tok").await.expect("series");
    assert_eq!(series.len(), 1);
    assert_eq!(read_with(None, "tok").await, None);
    // Another user's route is not stubbed: the 404 is logged, not raised.
    assert_eq!(read_with(Some("other"), "tok").await, None);

    mock.reset().await;
    Mock::given(method("GET"))
        .and(path(route.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "unexpected": true })))
        .mount(&mock)
        .await;
    assert_eq!(read_with(Some("4242"), "tok").await, None);

    mock.reset().await;
    Mock::given(method("GET"))
        .and(path(route.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "date": "2025-01-02", "sommeApportRetrait": 9.0 }
        ])))
        .mount(&mock)
        .await;
    assert_eq!(read_with(Some("4242"), "tok").await, None);
}
