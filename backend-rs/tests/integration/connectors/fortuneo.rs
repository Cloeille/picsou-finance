//! FortuneoController and FortuneoSyncService over HTTP, the sidecar stubbed.

use picsou::ledger::sidecar::{SidecarBank, SidecarErrorCode};
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{
    admin, answer, app_with_sidecar, check_kept_by_hand, count, d, fail, member, n, session_of,
    settle, store_session,
};

const URL: &str = "FORTUNEO_AUTH_URL";
const BANK: SidecarBank = SidecarBank::Fortuneo;

/// type, tx_type, ticker, name, quantity, price per unit, fees.
type LedgerRow = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<Decimal>,
    Option<Decimal>,
    Option<Decimal>,
);

fn position(isin: Option<&str>, symbol: &str, quantity: &str, value: &str) -> Value {
    json!({
        "isin": isin, "symbol": symbol, "label": format!("{symbol} SA"), "quantity": n(quantity),
        "buyingPriceEur": 80, "currentPrice": 100, "quoteCurrency": "EUR",
        "currentValueEur": n(value), "pnlEur": 200
    })
}

fn pea(positions: Vec<Value>, balance: &str, cash: &str, transactions: Vec<Value>) -> Value {
    json!({
        "externalId": "pea-1", "name": "PEA", "type": "PEA", "balanceEur": n(balance),
        "cashBalance": n(cash), "positions": positions, "transactions": transactions,
        "snapshotComplete": true
    })
}

fn checking(balance: &str, transactions: Vec<Value>) -> Value {
    json!({
        "externalId": "chk-1", "name": "Compte courant", "type": "CHECKING", "balanceEur": n(balance),
        "cashBalance": n(balance), "positions": [], "transactions": transactions,
        "snapshotComplete": true
    })
}

fn balance_only(kind: &str, balance: &str, positions: Option<Vec<Value>>) -> Value {
    json!({
        "externalId": format!("{kind}-1"), "name": kind, "type": kind, "balanceEur": n(balance),
        "cashBalance": null, "positions": positions, "transactions": [], "snapshotComplete": true
    })
}

fn tx(id: Option<&str>, date: &str, label: &str, amount: &str) -> Value {
    json!({ "externalId": id, "date": date, "label": label, "amount": n(amount) })
}

async fn status(client: &Client) -> Value {
    client.get("/api/fortuneo/status").send().await.json()
}

struct Synced {
    app: TestApp,
    client: Client,
    member_id: i64,
    sidecar: MockServer,
}

impl Synced {
    async fn new() -> Self {
        let sidecar = MockServer::start().await;
        let app = app_with_sidecar(URL, &sidecar).await;
        Self::signed_in(app, sidecar).await
    }

    /// With justETF as the source of the ISIN daily histories the sync backfills.
    async fn with_justetf(justetf: &MockServer) -> Self {
        let sidecar = MockServer::start().await;
        let app = TestApp::builder()
            .with_admin()
            .env(URL, sidecar.uri())
            .env("JUSTETF_BASE_URL", justetf.uri())
            .spawn()
            .await;
        Self::signed_in(app, sidecar).await
    }

    async fn signed_in(app: TestApp, sidecar: MockServer) -> Self {
        let (client, member_id) = admin(&app).await;
        store_session(&app, BANK, member_id, "plain-state").await;
        Self {
            app,
            client,
            member_id,
            sidecar,
        }
    }

    /// Answers /accounts with `body` for the next sync only, runs it and returns the status.
    async fn sync(&self, body: Value) -> Value {
        Mock::given(method("POST"))
            .and(path("/accounts"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .up_to_n_times(1)
            .mount(&self.sidecar)
            .await;
        let queued = self.client.post("/api/fortuneo/sync").send().await;
        assert_eq!(queued.status, 202, "{}", queued.text());
        settle(&self.app).await;
        status(&self.client).await
    }

    async fn account_id(&self) -> i64 {
        picsou::db::query_scalar("SELECT id FROM account WHERE member_id = $1 ORDER BY id LIMIT 1")
            .bind(self.member_id)
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }

    async fn rows(&self) -> Vec<(Option<String>, String, String, Decimal)> {
        picsou::db::query_as(
            "SELECT external_id, date::text, description, amount FROM \"transaction\" ORDER BY date, id",
        )
        .fetch_all(&self.app.state.db)
        .await
        .unwrap()
    }

    fn today(&self) -> chrono::NaiveDate {
        self.app.state.clock.today()
    }
}

fn day(date: chrono::NaiveDate, days_ago: u64) -> String {
    (date - chrono::Days::new(days_ago)).to_string()
}

#[tokio::test]
async fn status_without_a_session_is_inactive_and_idle() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    assert_eq!(
        status(&client).await,
        json!({ "isActive": false, "syncStatus": "IDLE" })
    );
}

#[tokio::test]
async fn an_mfa_login_relays_the_challenge_then_completes_with_the_code() {
    let sidecar = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/initiate"))
        .and(body_json(json!({ "login": "jdoe", "password": "secret" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "processId": "ft-p-1", "mfaRequired": true, "mfaType": "sms"
        })))
        .mount(&sidecar)
        .await;
    Mock::given(method("POST"))
        .and(path("/complete"))
        .and(body_json(
            json!({ "processId": "ft-p-1", "code": "123456" }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "sessionState": "plain-state" })),
        )
        .mount(&sidecar)
        .await;
    answer(&sidecar, "/accounts", json!([checking("10", vec![])])).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let initiated = client
        .post("/api/fortuneo/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "secret" }))
        .send()
        .await;
    assert_eq!(
        initiated.json(),
        json!({ "processId": "ft-p-1", "mfaRequired": true, "mfaType": "sms" })
    );
    assert!(session_of(&app, BANK, member_id).await.is_none());
    let completed = client
        .post("/api/fortuneo/auth/complete")
        .json(&json!({ "processId": "ft-p-1", "code": "123456" }))
        .send()
        .await;
    settle(&app).await;

    assert_eq!(completed.status, 200, "{}", completed.text());
    assert_eq!(completed.json()["isActive"], true);
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "plain-state"
    );
    assert!(
        session.encrypted_credentials.is_none(),
        "Fortuneo keeps no credentials"
    );
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");
}

#[tokio::test]
async fn a_rejected_code_keeps_its_stable_invalid_otp_code() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/complete", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let response = client
        .post("/api/fortuneo/auth/complete")
        .json(&json!({ "processId": "ft-p-2", "code": "123456" }))
        .send()
        .await;

    assert_eq!(response.status, 422);
    assert_eq!(response.json()["code"], "INVALID_OTP");
    assert_eq!(
        response.json()["detail"],
        BANK.message(SidecarErrorCode::InvalidOtp).unwrap()
    );
}

#[tokio::test]
async fn payload_validation_rejects_an_oversized_login_and_a_malformed_code() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;

    let initiate = client
        .post("/api/fortuneo/auth/initiate")
        .json(&json!({ "login": "x".repeat(101), "password": "secret" }))
        .send()
        .await;
    let complete = client
        .post("/api/fortuneo/auth/complete")
        .json(&json!({ "processId": "ft-p-3", "code": "12a456" }))
        .send()
        .await;

    assert_eq!(initiate.status, 422);
    assert_eq!(
        initiate.json()["errors"]["login"],
        "size must be between 0 and 100"
    );
    assert_eq!(complete.status, 422);
    assert_eq!(complete.json()["errors"]["code"], r#"must match "\d{6}""#);
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_sixth_authentication_attempt_is_rate_limited_and_sync_is_not() {
    let sidecar = MockServer::start().await;
    fail(&sidecar, "/initiate", 401, json!({})).await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    for _ in 0..5 {
        let response = client
            .post("/api/fortuneo/auth/initiate")
            .json(&json!({ "login": "jdoe", "password": "wrong" }))
            .send()
            .await;
        assert_eq!(response.json()["code"], "INVALID_CREDENTIALS");
    }

    let limited = client
        .post("/api/fortuneo/auth/initiate")
        .json(&json!({ "login": "jdoe", "password": "wrong" }))
        .send()
        .await;

    assert_eq!(limited.status, 429);
    assert_eq!(
        limited.json()["detail"],
        "Too many Fortuneo authentication attempts. Please wait before retrying."
    );
    for _ in 0..12 {
        assert_eq!(client.post("/api/fortuneo/sync").send().await.status, 422);
    }
}

#[tokio::test]
async fn a_mixed_portfolio_commits_every_account_with_its_snapshot() {
    let s = Synced::new().await;

    let after = s
        .sync(json!([
            pea(
                vec![position(Some("FR0000120271"), "ACME", "10", "1000")],
                "1250",
                "250",
                vec![]
            ),
            checking("300", vec![]),
        ]))
        .await;

    assert_eq!(after["syncStatus"], "SUCCESS");
    let accounts: Vec<(String, String, Decimal, String)> = picsou::db::query_as(
        "SELECT external_account_id, type::text, cash_balance, color FROM account ORDER BY id",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        accounts,
        vec![
            ("ft_pea-1".into(), "PEA".into(), d("250"), "#10b981".into()),
            (
                "ft_chk-1".into(),
                "CHECKING".into(),
                d("300"),
                "#f59e0b".into()
            ),
        ]
    );
    let snapshots: Vec<(Decimal, Decimal)> = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot ORDER BY account_id",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![(d("1250"), d("1050")), (d("300"), d("300"))]
    );
    let holding: (String, Decimal, Option<String>) =
        picsou::db::query_as("SELECT ticker, provider_value_eur, isin FROM account_holding")
            .fetch_one(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        holding,
        (
            "FR0000120271".into(),
            d("1000"),
            Some("FR0000120271".into())
        )
    );
}

#[tokio::test]
async fn a_life_insurance_and_a_per_are_stored_with_their_balance_only() {
    let s = Synced::new().await;

    let after = s
        .sync(json!([
            balance_only("ASSURANCE_VIE", "2500.50", None),
            balance_only("PER", "800", None),
        ]))
        .await;

    assert_eq!(after["syncStatus"], "SUCCESS");
    let accounts: Vec<(String, Option<Decimal>, String)> =
        picsou::db::query_as("SELECT type::text, cash_balance, color FROM account ORDER BY id")
            .fetch_all(&s.app.state.db)
            .await
            .unwrap();
    // No cash leg is invented for a product that reports a single balance.
    assert_eq!(
        accounts,
        vec![
            ("ASSURANCE_VIE".into(), None, "#8b5cf6".into()),
            ("PER".into(), None, "#8b5cf6".into()),
        ]
    );
    let balances: Vec<Decimal> =
        picsou::db::query_scalar("SELECT balance FROM balance_snapshot ORDER BY account_id")
            .fetch_all(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(balances, vec![d("2500.50"), d("800")]);
    assert_eq!(
        count(&s.app, "SELECT count(*) FROM account_holding").await,
        0
    );
}

#[tokio::test]
async fn a_life_insurance_with_funds_keeps_them_and_derives_its_invested_amount() {
    let s = Synced::new().await;
    let mut euro = position(None, "EURO-FUND", "1000", "1000");
    euro["buyingPriceEur"] = json!(1);
    euro["currentPrice"] = json!(1);
    euro["pnlEur"] = Value::Null;
    let mut unit = position(None, "UNIT-FUND", "10", "1100");
    unit["buyingPriceEur"] = json!(100);
    unit["currentPrice"] = json!(110);
    unit["pnlEur"] = json!(100);

    let after = s
        .sync(json!([balance_only(
            "ASSURANCE_VIE",
            "2100",
            Some(vec![euro, unit])
        )]))
        .await;

    assert_eq!(after["syncStatus"], "SUCCESS");
    assert_eq!(
        count(&s.app, "SELECT count(*) FROM account_holding").await,
        2
    );
    let snapshot: (Decimal, Decimal) =
        picsou::db::query_as("SELECT balance, invested_amount FROM balance_snapshot")
            .fetch_one(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(snapshot, (d("2100"), d("2000")));

    // A later balance-only fallback (positions: null) keeps the stored holdings and cost basis.
    let fallback = s
        .sync(json!([balance_only("ASSURANCE_VIE", "2150", None)]))
        .await;
    assert_eq!(fallback["syncStatus"], "SUCCESS");
    assert_eq!(
        count(&s.app, "SELECT count(*) FROM account_holding").await,
        2
    );
    let after_fallback: (Decimal, Decimal) =
        picsou::db::query_as("SELECT balance, invested_amount FROM balance_snapshot")
            .fetch_one(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(after_fallback, (d("2150"), d("2000")));
}

#[tokio::test]
async fn funds_that_do_not_add_up_to_the_balance_refuse_the_whole_snapshot() {
    let s = Synced::new().await;
    let after = s
        .sync(json!([balance_only(
            "ASSURANCE_VIE",
            "500",
            Some(vec![position(None, "A", "1", "100")])
        )]))
        .await;

    assert_eq!(after["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(count(&s.app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn funds_off_by_fifty_euros_on_a_large_contract_refuse_the_snapshot() {
    let s = Synced::new().await;
    let after = s
        .sync(json!([balance_only(
            "ASSURANCE_VIE",
            "100000",
            Some(vec![position(None, "A", "1", "99950")])
        )]))
        .await;

    assert_eq!(after["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(count(&s.app, "SELECT count(*) FROM account").await, 0);
}

#[tokio::test]
async fn an_empty_fund_list_for_a_non_zero_contract_refuses_the_snapshot() {
    let s = Synced::new().await;
    let ok = s
        .sync(json!([balance_only(
            "ASSURANCE_VIE",
            "2100",
            Some(vec![position(None, "A", "1", "2100")])
        )]))
        .await;
    assert_eq!(ok["syncStatus"], "SUCCESS");

    let after = s
        .sync(json!([balance_only("ASSURANCE_VIE", "2100", Some(vec![]))]))
        .await;

    assert_eq!(after["lastSyncError"], "PORTFOLIO_INCOMPLETE");
    assert_eq!(
        count(&s.app, "SELECT count(*) FROM account_holding").await,
        1
    );
}

#[tokio::test]
async fn every_invalid_snapshot_is_refused_before_anything_is_replaced() {
    let mut cash_with_positions = checking("1000", vec![]);
    cash_with_positions["positions"] = json!([position(None, "A", "1", "1000")]);
    let mut mismatch = checking("1000", vec![]);
    mismatch["cashBalance"] = json!(900);
    let mut no_currency = position(None, "ACME", "10", "1000");
    no_currency["quoteCurrency"] = Value::Null;
    let mut unsupported = checking("1", vec![]);
    unsupported["type"] = json!("LIVRET_A");
    let mut unknown_type = tx(Some("op-1"), "2024-01-02", "X", "1");
    unknown_type["txType"] = json!("TRANSFER");
    let mut incomplete_tx = tx(Some("op-1"), "2024-01-02", "X", "1");
    incomplete_tx["amount"] = Value::Null;
    let cases = [
        (json!([cash_with_positions]), "INVALID_DATA"),
        (json!([mismatch]), "INVALID_DATA"),
        (
            json!([pea(vec![no_currency], "1000", "0", vec![])]),
            "INVALID_DATA",
        ),
        (
            json!([pea(
                vec![position(None, "A", "10", "1000")],
                "3000",
                "0",
                vec![]
            )]),
            "PORTFOLIO_INCOMPLETE",
        ),
        (json!([unsupported]), "INVALID_DATA"),
        (
            json!([checking("1", vec![]), checking("1", vec![])]),
            "INVALID_DATA",
        ),
        (json!([checking("1", vec![unknown_type])]), "INVALID_DATA"),
        (json!([checking("1", vec![incomplete_tx])]), "INVALID_DATA"),
    ];
    let s = Synced::new().await;
    assert_eq!(
        s.sync(json!([pea(
            vec![position(None, "KEEP", "1", "100")],
            "100",
            "0",
            vec![]
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );
    for (body, code) in cases {
        let after = s.sync(body.clone()).await;
        assert_eq!(after["lastSyncError"], code, "{body}");
        assert_eq!(after["isActive"], true, "{body}");
        assert_eq!(
            count(&s.app, "SELECT count(*) FROM account").await,
            1,
            "{body}"
        );
        assert_eq!(
            count(
                &s.app,
                "SELECT count(*) FROM account_holding WHERE ticker = 'KEEP'"
            )
            .await,
            1,
            "{body}"
        );
    }
}

#[tokio::test]
async fn rows_without_ids_replace_only_the_trailing_ninety_day_window() {
    let s = Synced::new().await;
    let today = s.today();
    let first = vec![
        tx(None, &day(today, 200), "OLD", "-1"),
        tx(None, &day(today, 10), "RECENT", "-2"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", first.clone())])).await["syncStatus"],
        "SUCCESS"
    );
    let account_id = s.account_id().await;
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
         VALUES ($1, $2, 'MANUAL', 5, 'EUR', true, now())",
    )
    .bind(account_id)
    .bind(today - chrono::Days::new(5))
    .execute(&s.app.state.db)
    .await
    .unwrap();

    let second = vec![
        tx(None, &day(today, 200), "OLD", "-1"),
        tx(None, &day(today, 3), "NEWER", "-3"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", second)])).await["syncStatus"],
        "SUCCESS"
    );

    let rows: Vec<String> = s.rows().await.into_iter().map(|r| r.2).collect();
    assert_eq!(
        rows,
        vec!["MANUAL", "NEWER"],
        "the old row is outside the window both times"
    );
}

#[tokio::test]
async fn a_replaced_row_keeps_its_recurring_series() {
    let s = Synced::new().await;
    let sync = async |id: Option<&str>| {
        let rent = tx(id, &day(s.today(), 10), "RENT", "-700");
        let after = s.sync(json!([checking("100", vec![rent])])).await;
        assert_eq!(after["syncStatus"], "SUCCESS");
    };
    sync(None).await;
    for sql in [
        "INSERT INTO recurring_series (member_id, label, expected_amount, cadence) SELECT member_id, 'Rent', -700, 'MONTHLY' FROM account",
        "UPDATE \"transaction\" SET recurring_series_id = (SELECT id FROM recurring_series)",
    ] {
        picsou::db::query(sql)
            .execute(&s.app.state.db)
            .await
            .unwrap();
    }
    let linked = "SELECT count(*) FROM \"transaction\" WHERE recurring_series_id IS NOT NULL";
    // Replaced in the window, then replaced once more when the provider starts to send ids.
    for id in [None, Some("op-1")] {
        sync(id).await;
        assert_eq!(count(&s.app, linked).await, 1, "{id:?}");
    }
}

#[tokio::test]
async fn identified_rows_import_the_whole_history_and_update_in_place() {
    let s = Synced::new().await;
    let today = s.today();
    let first = vec![
        tx(Some("op-1"), &day(today, 400), "FIRST", "-1"),
        tx(Some("op-2"), &day(today, 10), "SECOND", "-2"),
        tx(Some("op-2"), &day(today, 10), "SECOND REPEATED", "-2"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", first)])).await["syncStatus"],
        "SUCCESS"
    );
    let before: Vec<i64> = picsou::db::query_scalar("SELECT id FROM \"transaction\" ORDER BY date")
        .fetch_all(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(before.len(), 2, "a repeated id collapses to one row");

    let second = vec![
        tx(Some("op-1"), &day(today, 400), "FIRST RENAMED", "-1"),
        tx(Some("op-2"), &day(today, 10), "SECOND", "-2"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", second)])).await["syncStatus"],
        "SUCCESS"
    );

    let after: Vec<i64> = picsou::db::query_scalar("SELECT id FROM \"transaction\" ORDER BY date")
        .fetch_all(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(after, before, "updated in place");
    let rows = s.rows().await;
    assert_eq!(rows[0].2, "FIRST RENAMED");
    assert_eq!(rows[1].2, "SECOND");
}

#[tokio::test]
async fn identified_rows_delete_only_inside_the_range_they_cover() {
    let s = Synced::new().await;
    let today = s.today();
    let first = vec![
        tx(Some("op-1"), &day(today, 400), "ANCIENT", "-1"),
        tx(Some("op-2"), &day(today, 20), "GONE", "-2"),
        tx(Some("op-3"), &day(today, 1), "STALE", "-3"),
        tx(Some("op-4"), &day(today, 30), "KEPT", "-4"),
    ];
    s.sync(json!([checking("100", first)])).await;

    let second = vec![tx(Some("op-4"), &day(today, 30), "KEPT", "-4")];
    assert_eq!(
        s.sync(json!([checking("100", second)])).await["syncStatus"],
        "SUCCESS"
    );

    let rows: Vec<String> = s.rows().await.into_iter().map(|r| r.2).collect();
    assert_eq!(
        rows,
        vec!["ANCIENT", "KEPT"],
        "older than the response is kept, newer than anything reported is a stale leftover"
    );
}

#[tokio::test]
async fn an_empty_answer_leaves_history_alone_and_mixed_or_blank_ids_fall_back_to_the_window() {
    let s = Synced::new().await;
    let today = s.today();
    s.sync(json!([checking(
        "100",
        vec![tx(Some("op-1"), &day(today, 300), "KEEP", "-1")]
    )]))
    .await;
    s.sync(json!([checking("100", vec![])])).await;
    assert_eq!(s.rows().await.len(), 1);

    let mixed = vec![
        tx(Some("op-2"), &day(today, 2), "WITH ID", "-2"),
        tx(Some("  "), &day(today, 1), "BLANK ID", "-3"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", mixed)])).await["syncStatus"],
        "SUCCESS"
    );

    let rows = s.rows().await;
    assert_eq!(
        rows.iter()
            .map(|r| (r.0.clone(), r.2.clone()))
            .collect::<Vec<_>>(),
        vec![
            (Some("op-1".into()), "KEEP".into()),
            (None, "WITH ID".into()),
            (None, "BLANK ID".into()),
        ],
        "the window import stores no id"
    );
}

#[tokio::test]
async fn securities_ledger_fields_are_stored_on_the_holdings_ticker() {
    let s = Synced::new().await;
    let today = s.today();
    let buy = json!({
        "externalId": "op-1", "date": day(today, 5), "label": "ACHAT ACME", "amount": n("-1002.50"),
        "type": " BUY_ORDER ", "txType": "BUY", "quantity": n("10"), "unitPrice": n("100"),
        "fees": n("2.50"), "isin": "fr0000120271"
    });
    let untyped = json!({
        "externalId": "op-2", "date": day(today, 4), "label": "FRAIS", "amount": n("-1"), "type": "  "
    });

    let after = s
        .sync(json!([pea(
            vec![position(Some("FR0000120271"), "ACME", "10", "1000")],
            "1250",
            "250",
            vec![buy, untyped]
        )]))
        .await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    let rows: Vec<LedgerRow> =
        picsou::db::query_as(
            "SELECT type, tx_type, ticker, name, quantity, price_per_unit, fees FROM \"transaction\" ORDER BY date",
        )
        .fetch_all(&s.app.state.db)
        .await
        .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                Some("BUY_ORDER".into()),
                Some("BUY".into()),
                Some("FR0000120271".into()),
                Some("ACHAT ACME".into()),
                Some(d("10")),
                Some(d("100")),
                Some(d("2.50"))
            ),
            (None, None, None, None, None, None, None),
        ]
    );
}

fn operation(
    id: Option<&str>,
    date: &str,
    label: &str,
    amount: &str,
    tx_type: Option<&str>,
) -> Value {
    let mut row = tx(id, date, label, amount);
    row["type"] = json!(label);
    row["txType"] = json!(tx_type);
    row
}

fn on_instrument(mut row: Value, quantity: &str) -> Value {
    row["isin"] = json!("FR0000120271");
    row["quantity"] = n(quantity);
    row
}

/// One row per kind of securities operation, and whether it stays inside the account.
fn securities_ledger(today: chrono::NaiveDate, with_ids: bool) -> Vec<(Value, bool)> {
    let row = |i: u64, label: &str, amount: &str, tx_type: Option<&str>| {
        let id = format!("op-{i}");
        operation(
            with_ids.then_some(id.as_str()),
            &day(today, i),
            label,
            amount,
            tx_type,
        )
    };
    vec![
        (
            on_instrument(row(1, "ACHAT", "-1000", Some("BUY")), "10"),
            true,
        ),
        (
            on_instrument(row(2, "VENTE", "500", Some("SELL")), "5"),
            true,
        ),
        (on_instrument(row(3, "TAXE", "-3", Some("FEE")), "10"), true),
        (row(4, "TAXE SANS TITRE", "-4", Some("FEE")), true),
        (on_instrument(row(5, "ECHANGE", "0", None), "10"), true),
        (on_instrument(row(6, "INDEMNISATION", "2", None), "0"), true),
        (row(7, "OST SANS TITRE", "0", None), true),
        (
            on_instrument(row(8, "COUPON", "12", Some("DIVIDEND")), "10"),
            false,
        ),
        (
            on_instrument(row(9, "ANNUL. COUPON", "-12", Some("DIVIDEND")), "10"),
            false,
        ),
        (row(10, "VERSEMENT", "300", Some("DEPOSIT")), false),
        (row(11, "RETRAIT", "-40", Some("WITHDRAWAL")), false),
        (row(12, "MOUVEMENT INCONNU", "-7", None), false),
    ]
}

fn expected_flags(ledger: &[(Value, bool)]) -> Vec<(String, bool)> {
    let mut flags: Vec<(String, bool)> = ledger
        .iter()
        .map(|(row, internal)| (row["label"].as_str().unwrap().to_owned(), *internal))
        .collect();
    flags.sort();
    flags
}

async fn neutral_flags(s: &Synced) -> Vec<(String, bool)> {
    let mut flags: Vec<(String, bool)> =
        picsou::db::query_as("SELECT description, budget_neutral FROM \"transaction\"")
            .fetch_all(&s.app.state.db)
            .await
            .unwrap();
    flags.sort();
    flags
}

async fn labels_at(s: &Synced, url: &str) -> Vec<String> {
    let answer = s.client.get(url).send().await;
    assert_eq!(answer.status, 200, "{}", answer.text());
    let mut labels: Vec<String> = answer
        .json()
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["description"].as_str().unwrap().to_owned())
        .collect();
    labels.sort();
    labels
}

#[tokio::test]
async fn operations_inside_a_securities_account_stay_out_of_the_budget() {
    for with_ids in [true, false] {
        let s = Synced::new().await;
        let ledger = securities_ledger(s.today(), with_ids);
        let rows: Vec<Value> = ledger.iter().map(|(row, _)| row.clone()).collect();

        let after = s.sync(json!([pea(vec![], "250", "250", rows)])).await;

        assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
        assert_eq!(
            neutral_flags(&s).await,
            expected_flags(&ledger),
            "ids: {with_ids}"
        );
        assert_eq!(
            labels_at(&s, "/api/transactions/uncategorized").await,
            [
                "ANNUL. COUPON",
                "COUPON",
                "MOUVEMENT INCONNU",
                "RETRAIT",
                "VERSEMENT"
            ],
            "the queue to file lists only what counts"
        );
        let received = s.client.get("/api/dividends/received").send().await;
        assert_eq!(received.status, 200, "{}", received.text());
        assert!(
            received.text().contains("\"amount\":12"),
            "the dividend views keep the dividend: {}",
            received.text()
        );
    }
}

#[tokio::test]
async fn a_cash_account_keeps_every_row_in_the_budget() {
    let s = Synced::new().await;
    let ledger = securities_ledger(s.today(), true);
    let rows: Vec<Value> = ledger.iter().map(|(row, _)| row.clone()).collect();

    let after = s.sync(json!([checking("250", rows)])).await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    let flags = neutral_flags(&s).await;
    assert_eq!(flags.len(), ledger.len());
    assert!(flags.iter().all(|(_, neutral)| !neutral));
}

#[tokio::test]
async fn the_next_sync_takes_stored_internal_operations_out_of_the_budget() {
    let s = Synced::new().await;
    let today = s.today();
    let buy = |i: u64, label: &str| {
        let id = format!("buy-{i}");
        on_instrument(
            operation(Some(&id), &day(today, i), label, "-100", Some("BUY")),
            "1",
        )
    };
    let dividend = |i: u64, label: &str| {
        let id = format!("div-{i}");
        operation(Some(&id), &day(today, i), label, "5", Some("DIVIDEND"))
    };
    let rows = vec![
        buy(1, "STORED BUY"),
        buy(2, "FILED BY HAND"),
        dividend(3, "LEFT OUT BEFORE"),
        dividend(4, "COUNTED"),
        operation(Some("fixed"), &day(today, 5), "RETYPED", "8", Some("SELL")),
        operation(
            Some("filed"),
            &day(today, 6),
            "FILED THEN RETYPED",
            "9",
            Some("SELL"),
        ),
    ];
    let body = |rows: Vec<Value>| json!([pea(vec![], "250", "250", rows)]);
    s.sync(body(rows.clone())).await;
    let account = s.account_id().await;
    let db = &s.app.state.db;
    // What the versions before the flag stored, and a flag set outside the sync.
    picsou::db::query("UPDATE \"transaction\" SET budget_neutral = false WHERE tx_type = 'BUY'")
        .execute(db)
        .await
        .unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET category_manual = true \
         WHERE description IN ('FILED BY HAND', 'FILED THEN RETYPED')",
    )
    .execute(db)
    .await
    .unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET budget_neutral = true WHERE description = 'LEFT OUT BEFORE'",
    )
    .execute(db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, created_at, is_manual, tx_type) \
         VALUES ($1, $2, 'MANUAL BUY', -10, 'EUR', $3, true, 'BUY')",
    )
    .bind(account)
    .bind(today - chrono::Days::new(1))
    .bind(s.app.state.clock.now())
    .execute(db)
    .await
    .unwrap();

    let mut rows = rows;
    rows[4]["txType"] = json!("DIVIDEND");
    rows[5]["txType"] = json!("DIVIDEND");
    let after = s.sync(body(rows)).await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    let flags: Vec<(String, bool)> = [
        ("COUNTED", false),
        ("FILED BY HAND", false),
        ("FILED THEN RETYPED", false),
        ("LEFT OUT BEFORE", true),
        ("MANUAL BUY", false),
        ("RETYPED", false),
        ("STORED BUY", true),
    ]
    .map(|(label, neutral)| (label.to_owned(), neutral))
    .into();
    assert_eq!(neutral_flags(&s).await, flags);
}

#[tokio::test]
async fn a_deposit_still_pairs_with_the_current_account() {
    let s = Synced::new().await;
    let today = s.today();
    let deposit = operation(Some("in"), &day(today, 2), "VERSEMENT", "300", None);
    // The same amount, sold the same day: left out, it no longer makes the pair ambiguous.
    let sale = on_instrument(
        operation(Some("sale"), &day(today, 2), "VENTE", "300", Some("SELL")),
        "3",
    );

    s.sync(json!([
        checking(
            "100",
            vec![tx(Some("out"), &day(today, 3), "VIREMENT PEA", "-300")]
        ),
        pea(vec![], "250", "250", vec![deposit, sale])
    ]))
    .await;

    let paired: Vec<String> = picsou::db::query_scalar(
        "SELECT t.description FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
         WHERE c.kind = 'TRANSFER' ORDER BY t.description",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(paired, ["VERSEMENT", "VIREMENT PEA"]);
}

#[tokio::test]
async fn a_window_import_keeps_a_dividend_recognised_before() {
    let s = Synced::new().await;
    let today = s.today();
    let coupon = vec![tx(None, &day(today, 3), "COUPON ACME", "12.30")];
    s.sync(json!([checking("100", coupon.clone())])).await;
    picsou::db::query(
        "UPDATE \"transaction\" SET tx_type = 'DIVIDEND', ticker = 'ACME', name = 'Acme SA', category_manual = true",
    )
    .execute(&s.app.state.db)
    .await
    .unwrap();

    s.sync(json!([checking(
        "100",
        vec![tx(None, &day(today, 3), "COUPON ACME", "12.300")]
    )]))
    .await;

    let row: (Option<String>, Option<String>, Option<String>, bool) =
        picsou::db::query_as("SELECT tx_type, ticker, name, category_manual FROM \"transaction\"")
            .fetch_one(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        row,
        (
            Some("DIVIDEND".into()),
            Some("ACME".into()),
            Some("Acme SA".into()),
            true
        )
    );
}

#[tokio::test]
async fn a_provider_type_other_than_a_credit_drops_the_automatic_dividend_category() {
    let s = Synced::new().await;
    let today = s.today();
    s.sync(json!([checking(
        "100",
        vec![tx(Some("op-1"), &day(today, 3), "COUPON", "5")]
    )]))
    .await;
    let category: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, name, slug, kind, color, is_default, archived, sort_order) \
         VALUES ($1, 'Revenus du capital', 'revenus-capital', 'INCOME', '#000000', false, false, 0) \
         ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(s.member_id)
    .fetch_optional(&s.app.state.db)
    .await
    .unwrap()
    .unwrap_or_default();
    let category = if category == 0 {
        picsou::db::query_scalar(
            "SELECT id FROM category WHERE member_id = $1 AND slug = 'revenus-capital'",
        )
        .bind(s.member_id)
        .fetch_one(&s.app.state.db)
        .await
        .unwrap()
    } else {
        category
    };
    picsou::db::query(
        "UPDATE \"transaction\" SET tx_type = 'DIVIDEND', ticker = 'ACME', category_id = $1",
    )
    .bind(category)
    .execute(&s.app.state.db)
    .await
    .unwrap();
    let mut fee = tx(Some("op-1"), &day(today, 3), "COUPON", "5");
    fee["txType"] = json!("FEE");

    s.sync(json!([checking("100", vec![fee])])).await;

    let row: (Option<String>, Option<i64>) =
        picsou::db::query_as("SELECT tx_type, category_id FROM \"transaction\"")
            .fetch_one(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(row, (Some("FEE".into()), None));
}

#[tokio::test]
async fn the_cash_history_is_reconstructed_from_the_ledger_without_overwriting() {
    let s = Synced::new().await;
    let today = s.today();
    let rows = vec![
        tx(Some("op-1"), &day(today, 5), "IN", "50"),
        tx(Some("op-2"), &day(today, 2), "OUT", "-20"),
        tx(Some("op-3"), &day(today, 2), "OUT 2", "-10"),
    ];

    s.sync(json!([checking("100", rows)])).await;

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            (day(today, 5), d("130"), d("130")),
            (day(today, 2), d("100"), d("100")),
            (today.to_string(), d("100"), d("100")),
        ],
        "the end of each day is today's balance minus what came after"
    );
}

#[tokio::test]
async fn the_securities_history_is_valued_from_recorded_prices() {
    let s = Synced::new().await;
    let today = s.today();
    for (days_ago, price) in [(3, "100"), (2, "110"), (1, "120")] {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ('FR0000120271', $1, $2, now())",
        )
        .bind(today - chrono::Days::new(days_ago))
        .bind(d(price))
        .execute(&s.app.state.db)
        .await
        .unwrap();
    }
    let buy = |days_ago: u64, quantity: &str, kind: &str| {
        json!({
            "externalId": format!("op-{days_ago}"), "date": day(today, days_ago), "label": "ACME",
            "amount": n("-1"), "txType": kind, "quantity": n(quantity), "unitPrice": n("90"),
            "fees": n("1"), "isin": "FR0000120271"
        })
    };

    s.sync(json!([pea(
        vec![position(Some("FR0000120271"), "ACME", "5", "600")],
        "600",
        "0",
        vec![buy(3, "10", "BUY"), buy(2, "5", "SELL")]
    )]))
    .await;

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot WHERE date < $1 ORDER BY date",
    )
    .bind(today)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            (day(today, 3), d("1000"), d("901")),
            (day(today, 2), d("550"), d("450.5")),
            (day(today, 1), d("600"), d("450.5")),
        ],
        "cost is quantity x price plus fees, a sale removes it at the average"
    );
}

#[tokio::test]
async fn an_expired_session_is_deactivated_and_stays_observable() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/accounts",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;

    client.post("/api/fortuneo/sync").send().await;
    settle(&app).await;

    let after = status(&client).await;
    assert_eq!(after["isActive"], false);
    assert_eq!(after["lastSyncError"], "SESSION_EXPIRED");
    let again = client.post("/api/fortuneo/sync").send().await;
    assert_eq!(again.status, 422);
    assert_eq!(
        again.json()["detail"],
        "The Fortuneo session expired. Please reconnect."
    );
}

#[tokio::test]
async fn status_and_clear_use_only_the_current_member() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (owner, owner_id) = admin(&app).await;
    let (other, _) = member(&app, "bob").await;
    store_session(&app, BANK, owner_id, "plain-state").await;

    assert_eq!(status(&other).await["isActive"], false);
    assert_eq!(
        other.delete("/api/fortuneo/session").send().await.status,
        204
    );
    assert_eq!(status(&owner).await["isActive"], true);
    assert_eq!(
        owner.delete("/api/fortuneo/session").send().await.status,
        204
    );
    assert!(session_of(&app, BANK, owner_id).await.is_none());
}

#[tokio::test]
async fn interrupted_syncs_become_retryable_failures() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let id = store_session(&app, BANK, member_id, "plain-state").await;
    picsou::db::query("UPDATE sidecar_session SET sync_status = 'QUEUED' WHERE id = $1")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(
        client.post("/api/fortuneo/sync").send().await.status,
        202,
        "an import in flight is left alone"
    );

    let recovered = picsou::connectors::fortuneo::recover_interrupted_syncs(&app.state)
        .await
        .unwrap();

    assert_eq!(recovered, 1);
    assert_eq!(status(&client).await["lastSyncError"], "INTERNAL_ERROR");
}

#[tokio::test]
async fn cash_reconstruction_handles_overdraft_quiet_days_manual_rows_and_future_transactions() {
    let s = Synced::new().await;
    let today = s.today();
    // Establish the account first so we can add a manual annotation and an existing snapshot.
    assert_eq!(
        s.sync(json!([checking("-50", vec![])])).await["syncStatus"],
        "SUCCESS"
    );
    let account_id = s.account_id().await;
    // Manual annotation on a synced account must never affect reconstructed balances.
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, created_at) \
         VALUES ($1, $2, 'MANUAL NOTE', 500, 'EUR', true, now())",
    )
    .bind(account_id)
    .bind(today - chrono::Days::new(3))
    .execute(&s.app.state.db)
    .await
    .unwrap();
    // Existing snapshot on day -4 with a distinct invested_amount must be preserved.
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, 30, 777, now(), 'MANUAL')",
    )
    .bind(account_id)
    .bind(today - chrono::Days::new(4))
    .execute(&s.app.state.db)
    .await
    .unwrap();

    // Synced ledger: day -7 (+30), quiet days -6..-5, day -4 (0 net via +10/-10), quiet day -3,
    // day -2 (-80 -> overdraft -50), quiet day -1, future day +3 (-999, must be ignored).
    let rows = vec![
        tx(Some("op-1"), &day(today, 7), "INIT", "30"),
        tx(Some("op-2"), &day(today, 4), "IN", "10"),
        tx(Some("op-3"), &day(today, 4), "OUT", "-10"),
        tx(Some("op-4"), &day(today, 2), "OVERDRAFT", "-80"),
        tx(
            Some("op-future"),
            &(today + chrono::Days::new(3)).to_string(),
            "FUTURE",
            "-999",
        ),
    ];
    assert_eq!(
        s.sync(json!([checking("-50", rows)])).await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            (day(today, 7), d("30"), d("30")),
            (day(today, 4), d("30"), d("777")),
            (day(today, 2), d("-50"), d("-50")),
            (today.to_string(), d("-50"), d("-50")),
        ],
        "quiet days get no row, manual annotations and future rows are ignored, existing row stays"
    );
}

#[tokio::test]
async fn cash_reconstruction_survives_an_earlier_intraday_snapshot_and_backdated_settlement() {
    let s = Synced::new().await;
    let today = s.today();
    assert_eq!(
        s.sync(json!([checking("1000", vec![])])).await["syncStatus"],
        "SUCCESS"
    );
    let account_id = s.account_id().await;
    // Simulate a morning sync on day -5 before a -45 debit settled later that same day.
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, 1000, 1000, now(), 'DERIVED')",
    )
    .bind(account_id)
    .bind(today - chrono::Days::new(5))
    .execute(&s.app.state.db)
    .await
    .unwrap();

    let rows = vec![
        tx(Some("op-1"), &day(today, 5), "AFTERNOON DEBIT", "-45"),
        tx(Some("op-2"), &day(today, 3), "GROCERIES", "-20"),
        tx(Some("op-3"), &day(today, 2), "COFFEE", "-10"),
    ];
    assert_eq!(
        s.sync(json!([checking("925", rows)])).await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            (day(today, 5), d("1000"), d("1000")),
            (day(today, 3), d("935"), d("935")),
            (day(today, 2), d("925"), d("925")),
            (today.to_string(), d("925"), d("925")),
        ],
        "an intraday snapshot before a same-day debit must not block reconstructing later holes"
    );
}

#[tokio::test]
async fn accounts_without_eligible_history_keep_only_the_anchor_snapshot() {
    let s = Synced::new().await;
    let today = s.today();
    let future = (today + chrono::Days::new(2)).to_string();
    let dividend = json!({
        "externalId": "div-1", "date": day(today, 3), "label": "COUPON", "amount": n("12"),
        "txType": "DIVIDEND"
    });
    let today_buy = json!({
        "externalId": "buy-today", "date": today.to_string(), "label": "ACME", "amount": n("-100"),
        "txType": "BUY", "quantity": n("1"), "unitPrice": n("100"), "isin": "FR0000120271"
    });

    assert_eq!(
        s.sync(json!([
            checking("250", vec![tx(Some("f-1"), &future, "SCHEDULED", "-25")]),
            pea(
                vec![position(Some("FR0000120271"), "ACME", "1", "100")],
                "100",
                "0",
                vec![dividend, today_buy]
            ),
        ]))
        .await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot ORDER BY account_id, date",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![(today.to_string(), d("250")), (today.to_string(), d("100")),],
        "neither account has eligible past movements, so only today's anchor rows exist"
    );
}

#[tokio::test]
async fn securities_reconstruction_handles_missing_prices_unknown_basis_and_rebuy() {
    let s = Synced::new().await;
    let today = s.today();
    // Day -4 intentionally has no price_snapshot and must be skipped (never valued at 0).
    for (days_ago, price) in [(5, "100"), (3, "120"), (2, "130"), (1, "140")] {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ('FR0000120271', $1, $2, now())",
        )
        .bind(today - chrono::Days::new(days_ago))
        .bind(d(price))
        .execute(&s.app.state.db)
        .await
        .unwrap();
    }
    let rows = vec![
        // Buy without unitPrice: basis is unknown -> invested equals value.
        json!({
            "externalId": "op-1", "date": day(today, 5), "label": "ACME", "amount": n("-200"),
            "txType": "BUY", "quantity": n("2"), "isin": "FR0000120271"
        }),
        // Full sell on day -3: zero held -> no snapshot on day -3, cost basis resets.
        json!({
            "externalId": "op-2", "date": day(today, 3), "label": "ACME", "amount": n("240"),
            "txType": "SELL", "quantity": n("2"), "unitPrice": n("120"), "isin": "FR0000120271"
        }),
        // Re-buy on day -2 with known unitPrice + fees: fresh basis = 3 * 125 + 2.50 = 377.50.
        json!({
            "externalId": "op-3", "date": day(today, 2), "label": "ACME", "amount": n("-377.50"),
            "txType": "BUY", "quantity": n("3"), "unitPrice": n("125"), "fees": n("2.50"),
            "isin": "FR0000120271"
        }),
    ];

    assert_eq!(
        s.sync(json!([pea(
            vec![position(Some("FR0000120271"), "ACME", "3", "420")],
            "420",
            "0",
            rows
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot WHERE date < $1 ORDER BY date",
    )
    .bind(today)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            (day(today, 5), d("200"), d("200")),
            (day(today, 2), d("390"), d("377.5")),
            (day(today, 1), d("420"), d("377.5")),
        ],
        "missing price day -4 and zero-held day -3 are skipped; re-buy starts a fresh basis"
    );
}

#[tokio::test]
async fn reconstruction_uses_civil_today_from_app_timezone() {
    use chrono::TimeZone;

    let sidecar = MockServer::start().await;
    let app = TestApp::builder()
        .with_admin()
        .env(URL, sidecar.uri())
        .env("APP_TIMEZONE", "Europe/Paris")
        .spawn()
        .await;
    // 23:30 UTC on Jan 15 is 00:30 on Jan 16 in Europe/Paris (UTC+1).
    app.clock.set(
        chrono::Utc
            .with_ymd_and_hms(2026, 1, 15, 23, 30, 0)
            .unwrap(),
    );
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "plain-state").await;

    let body = json!([checking(
        "100",
        vec![
            tx(Some("op-1"), "2026-01-14", "OLD", "50"),
            tx(Some("op-2"), "2026-01-16", "PARIS TODAY", "-20"),
            tx(Some("op-3"), "2026-01-17", "PARIS TOMORROW", "-999"),
        ]
    )]);
    Mock::given(method("POST"))
        .and(path("/accounts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .up_to_n_times(1)
        .mount(&sidecar)
        .await;

    assert_eq!(client.post("/api/fortuneo/sync").send().await.status, 202);
    settle(&app).await;
    assert_eq!(status(&client).await["syncStatus"], "SUCCESS");

    let snapshots: Vec<(String, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance, invested_amount FROM balance_snapshot ORDER BY date",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            ("2026-01-14".into(), d("120"), d("120")),
            ("2026-01-16".into(), d("100"), d("100")),
        ],
        "civil today is 2026-01-16 in Europe/Paris: Jan 16 is reversed, Jan 17 is future"
    );
}

#[tokio::test]
async fn securities_reconstruction_replays_exchange_operations_and_ignores_non_exchange_movements()
{
    let s = Synced::new().await;
    let today = s.today();
    for days_ago in 1..=6 {
        for (isin, price) in [
            ("XX0000000001", "10"),
            ("XX0000000002", "20"),
            ("XX0000000003", "20"),
        ] {
            picsou::db::query(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ($1, $2, $3, now())",
            )
            .bind(isin)
            .bind(today - chrono::Days::new(days_ago))
            .bind(d(price))
            .execute(&s.app.state.db)
            .await
            .unwrap();
        }
    }
    let rows = vec![
        json!({
            "externalId": "op-1", "date": day(today, 6), "label": "OLD STOCK",
            "amount": n("-50"), "type": "Achat Comptant", "txType": "BUY",
            "quantity": n("5"), "unitPrice": n("10"), "isin": "XX0000000001"
        }),
        json!({
            "externalId": "op-2", "date": day(today, 6), "label": "KEPT STOCK",
            "amount": n("-20"), "type": "Achat Comptant", "txType": "BUY",
            "quantity": n("1"), "unitPrice": n("20"), "isin": "XX0000000003"
        }),
        // Fortuneo reports conversions with `"type": "Echange"`, `txType: null`, amount 0, unsigned.
        json!({
            "externalId": "op-3", "date": day(today, 4), "label": "OLD STOCK",
            "amount": n("0"), "type": "Echange", "txType": null,
            "quantity": n("5"), "isin": "XX0000000001"
        }),
        json!({
            "externalId": "op-4", "date": day(today, 4), "label": "NEW LOYALTY",
            "amount": n("0"), "type": "Echange", "txType": null,
            "quantity": n("5"), "isin": "XX0000000002"
        }),
        // Unrelated unsigned bonus-share inflows on day -2 must not be misread as a conversion.
        json!({
            "externalId": "op-5", "date": day(today, 2), "label": "NEW LOYALTY",
            "amount": n("0"), "type": "Attribution gratuite", "txType": null,
            "quantity": n("5"), "isin": "XX0000000002"
        }),
        json!({
            "externalId": "op-6", "date": day(today, 2), "label": "KEPT STOCK",
            "amount": n("0"), "type": "Attribution gratuite", "txType": null,
            "quantity": n("1"), "isin": "XX0000000003"
        }),
    ];

    assert_eq!(
        s.sync(json!([pea(
            vec![
                position(Some("XX0000000002"), "NEW", "10", "200"),
                position(Some("XX0000000003"), "KEPT", "2", "40"),
            ],
            "240",
            "0",
            rows
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE date < $1 ORDER BY date",
    )
    .bind(today)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![
            // Before conversion: 5 OLD (50) + 1 KEPT (20) = 70.
            (day(today, 6), d("70")),
            (day(today, 5), d("70")),
            // From conversion on: 5 NEW (100) + 1 KEPT (20) = 120; bonus inflows on day -2 stay ignored.
            (day(today, 4), d("120")),
            (day(today, 3), d("120")),
            (day(today, 2), d("120")),
            (day(today, 1), d("120")),
        ]
    );
}

#[tokio::test]
async fn securities_reconstruction_ignores_an_exchange_cancelled_later() {
    let s = Synced::new().await;
    let today = s.today();
    for days_ago in 1..=6 {
        for (isin, price) in [
            ("XX0000000001", "10"),
            ("XX0000000002", "20"),
            ("XX0000000003", "20"),
        ] {
            picsou::db::query(
                "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ($1, $2, $3, now())",
            )
            .bind(isin)
            .bind(today - chrono::Days::new(days_ago))
            .bind(d(price))
            .execute(&s.app.state.db)
            .await
            .unwrap();
        }
    }
    let rows = vec![
        json!({
            "externalId": "op-1", "date": day(today, 6), "label": "OLD STOCK",
            "amount": n("-50"), "type": "Achat Comptant", "txType": "BUY",
            "quantity": n("5"), "unitPrice": n("10"), "isin": "XX0000000001"
        }),
        json!({
            "externalId": "op-2", "date": day(today, 6), "label": "KEPT STOCK",
            "amount": n("-20"), "type": "Achat Comptant", "txType": "BUY",
            "quantity": n("1"), "unitPrice": n("20"), "isin": "XX0000000003"
        }),
        json!({
            "externalId": "op-3", "date": day(today, 4), "label": "OLD STOCK",
            "amount": n("0"), "type": "Echange", "txType": null,
            "quantity": n("-5"), "isin": "XX0000000001"
        }),
        json!({
            "externalId": "op-4", "date": day(today, 4), "label": "NEW LOYALTY",
            "amount": n("0"), "type": "Echange", "txType": null,
            "quantity": n("5"), "isin": "XX0000000002"
        }),
        // The exchange is cancelled the next day: neither leg may be replayed.
        json!({
            "externalId": "op-5", "date": day(today, 3), "label": "NEW LOYALTY",
            "amount": n("0"), "type": "ANNUL. Echange", "txType": null,
            "quantity": n("5"), "isin": "XX0000000002"
        }),
        json!({
            "externalId": "op-6", "date": day(today, 3), "label": "OLD STOCK",
            "amount": n("0"), "type": "ANNUL. Echange", "txType": null,
            "quantity": n("5"), "isin": "XX0000000001"
        }),
    ];

    assert_eq!(
        s.sync(json!([pea(
            vec![
                position(Some("XX0000000001"), "OLD", "5", "50"),
                position(Some("XX0000000003"), "KEPT", "1", "20"),
            ],
            "70",
            "0",
            rows
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE date < $1 ORDER BY date",
    )
    .bind(today)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    // 5 OLD (50) + 1 KEPT (20) every day: the cancelled exchange never happened.
    assert_eq!(
        snapshots,
        (1..=6)
            .rev()
            .map(|n| (day(today, n), d("70")))
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn the_fortuneo_sweep_leaves_other_sources_to_the_member_cycle_sweep() {
    let s = Synced::new().await;
    let today = s.today();
    let now = s.app.state.clock.now();

    // Seed an unrelated synced Enable Banking account on the same member with a 90-day ledger.
    let req_id: i64 = picsou::db::query_scalar(
        "INSERT INTO requisition (requisition_id, institution_id, institution_name, status, member_id, created_at, updated_at) \
         VALUES ('r-eb-1', 'EB::FR', 'Some Bank', 'LINKED', $1, now(), now()) RETURNING id",
    )
    .bind(s.member_id)
    .fetch_one(&s.app.state.db)
    .await
    .unwrap();
    let mut eb_draft = picsou::ledger::accounts::NewAccount::new(
        s.member_id,
        "Enable Banking Checking",
        picsou::ledger::model::AccountType::Checking,
    );
    eb_draft.is_manual = false;
    eb_draft.provider = Some("Some Bank".to_owned());
    eb_draft.external_account_id = Some("eb-uid-1".to_owned());
    eb_draft.requisition_id = Some(req_id);
    eb_draft.current_balance = d("500");
    let eb_account = picsou::ledger::accounts::insert(&s.app.state.db, &eb_draft, now)
        .await
        .unwrap();
    picsou::ledger::snapshots::insert(
        &s.app.state.db,
        &picsou::ledger::snapshots::NewSnapshot::derived(eb_account.id, today, d("500"), d("500")),
        now,
    )
    .await
    .unwrap();
    let mut eb_tx = picsou::ledger::model::NewTransaction::new(
        eb_account.id,
        today - chrono::Days::new(4),
        "CARD",
        d("-50"),
    );
    eb_tx.is_manual = false;
    picsou::ledger::transactions::insert(&s.app.state.db, &eb_tx, now)
        .await
        .unwrap();

    // Sync Fortuneo: its post-commit sweep is scoped to its own accounts.
    let rows = vec![
        tx(Some("op-1"), &day(today, 4), "IN", "50"),
        tx(Some("op-2"), &day(today, 2), "OUT", "-20"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", rows)])).await["syncStatus"],
        "SUCCESS"
    );

    // Fortuneo's post-commit pass sweeps only Fortuneo's own accounts: the Enable Banking account
    // is left to the once-per-cycle member-wide sweep.
    let eb_snaps: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(eb_account.id)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(eb_snaps, vec![(today.to_string(), d("500"))]);
    picsou::ledger::reconstruct::reconstruct_member_accounts(&s.app.state, s.member_id)
        .await
        .unwrap();
    let eb_snaps: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(eb_account.id)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        eb_snaps,
        vec![(day(today, 4), d("500")), (today.to_string(), d("500"))],
        "the once-per-cycle sweep reconstructs the non-sidecar accounts of every source"
    );

    let ft_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM account WHERE member_id = $1 AND external_account_id = 'ft_chk-1'",
    )
    .bind(s.member_id)
    .fetch_one(&s.app.state.db)
    .await
    .unwrap();
    let ft_snaps: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(ft_id)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        ft_snaps,
        vec![
            (day(today, 4), d("120")),
            (day(today, 2), d("100")),
            (today.to_string(), d("100")),
        ]
    );
}

#[tokio::test]
async fn window_fallback_without_stable_ids_does_not_reconstruct_history() {
    let s = Synced::new().await;
    let today = s.today();
    // Missing externalId triggers Fortuneo's 90-day rolling-window fallback (truncated ledger).
    let rows = vec![
        tx(None, &day(today, 10), "IN", "50"),
        tx(None, &day(today, 3), "OUT", "-20"),
    ];
    assert_eq!(
        s.sync(json!([checking("100", rows)])).await["syncStatus"],
        "SUCCESS"
    );

    let snapshots: Vec<(String, Decimal)> =
        picsou::db::query_as("SELECT date::text, balance FROM balance_snapshot ORDER BY date")
            .fetch_all(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        snapshots,
        vec![(today.to_string(), d("100"))],
        "a truncated rolling-window fallback is excluded both from Fortuneo's complete-ledger after_commit pass and from the member-wide sweep, so it never back-propagates"
    );
}

#[tokio::test]
async fn shared_fortuneo_account_reconstructs_at_full_balance_and_weights_reads_by_share() {
    let s = Synced::new().await;
    let today = s.today();
    let (_, partner_id) = s.app.create_member("partner", "pw-partner-123").await;
    let partner_client = s.app.login("partner", "pw-partner-123").await;
    let now = s.app.state.clock.now();

    assert_eq!(
        s.sync(json!([checking("200", vec![])])).await["syncStatus"],
        "SUCCESS"
    );
    let account_id = s.account_id().await;

    // Share the account 50/50 between owner and partner.
    for (member, pct) in [(s.member_id, d("50")), (partner_id, d("50"))] {
        picsou::db::query(
            "INSERT INTO account_ownership (account_id, member_id, share_percent, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $4)",
        )
        .bind(account_id)
        .bind(member)
        .bind(pct)
        .bind(now)
        .execute(&s.app.state.db)
        .await
        .unwrap();
    }

    // Owner syncs with full ledger: stored snapshots stay at 100% of the account.
    let rows = vec![
        tx(Some("op-1"), &day(today, 4), "INIT", "100"),
        tx(Some("op-2"), &day(today, 2), "OUT", "-40"),
    ];
    assert_eq!(
        s.sync(json!([checking("200", rows)])).await["syncStatus"],
        "SUCCESS"
    );

    let stored: Vec<(String, Decimal)> = picsou::db::query_as(
        "SELECT date::text, balance FROM balance_snapshot WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        stored,
        vec![
            (day(today, 4), d("240")),
            (day(today, 2), d("200")),
            (today.to_string(), d("200")),
        ],
        "stored snapshots are always at 100% of the shared account"
    );

    // Partner's sweep never touches an account owned by the first member.
    let partner_created =
        picsou::ledger::reconstruct::reconstruct_member_accounts(&s.app.state, partner_id)
            .await
            .unwrap();
    assert_eq!(partner_created, 0);

    // Both owner and partner read the reconstructed curve weighted at their 50% share.
    for client in [&s.client, &partner_client] {
        let resp = client
            .get(&format!("/api/history?accountIds={account_id}&months=1"))
            .send()
            .await;
        assert_eq!(resp.status, 200, "{}", resp.text());
        let body = resp.json();
        let points = body.as_array().expect("history array");
        let by_date: std::collections::HashMap<&str, Decimal> = points
            .iter()
            .filter_map(|p| {
                let date = p["date"].as_str()?;
                let raw = p["total"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| p["total"].as_number().map(std::string::ToString::to_string))?;
                Some((date, raw.parse::<Decimal>().ok()?))
            })
            .collect();
        assert_eq!(by_date.get(day(today, 4).as_str()).copied(), Some(d("120")));
        assert_eq!(by_date.get(day(today, 2).as_str()).copied(), Some(d("100")));
        assert_eq!(
            by_date.get(today.to_string().as_str()).copied(),
            Some(d("100"))
        );
    }
}

/// justETF answers `isin`'s daily closes with `series`, whatever the range asked.
async fn justetf_history(server: &MockServer, isin: &str, series: &[(&str, &str)]) {
    let series: Vec<Value> = series
        .iter()
        .map(|(date, price)| json!({"date": date, "value": {"raw": n(price)}}))
        .collect();
    Mock::given(method("GET"))
        .and(path(format!("/api/etfs/{isin}/performance-chart")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "series": series })))
        .mount(server)
        .await;
}

/// The `dateFrom` of every daily history justETF was asked for `isin`.
async fn history_starts(server: &MockServer, isin: &str) -> Vec<String> {
    let wanted = format!("/api/etfs/{isin}/performance-chart");
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == wanted)
        .filter_map(|request| {
            request
                .url
                .query_pairs()
                .find(|(key, _)| key == "dateFrom")
                .map(|(_, value)| value.into_owned())
        })
        .collect()
}

fn trade(id: &str, date: &str, kind: &str, quantity: &str, price: &str, isin: &str) -> Value {
    json!({
        "externalId": id, "date": date, "label": isin, "amount": n("0"), "txType": kind,
        "quantity": n(quantity), "unitPrice": n(price), "isin": isin
    })
}

async fn snapshots_before(s: &Synced, today: chrono::NaiveDate) -> Vec<(String, Decimal, String)> {
    picsou::db::query_as(
        "SELECT date::text, balance, source FROM balance_snapshot WHERE date < $1 ORDER BY date",
    )
    .bind(today)
    .fetch_all(&s.app.state.db)
    .await
    .unwrap()
}

const ACME: &str = "FR0000120271";

#[tokio::test]
async fn prices_are_asked_from_the_first_operation_and_fill_only_the_empty_days() {
    let justetf = MockServer::start().await;
    let s = Synced::with_justetf(&justetf).await;
    let today = s.today();
    let account = |rows: Vec<Value>| {
        json!([pea(
            vec![position(Some(ACME), "ACME", "10", "1000")],
            "1000",
            "0",
            rows
        )])
    };
    // A first sync whose price source has nothing: no past day is drawn, the account exists.
    let bought = trade("op-1", "2023-03-01", "BUY", "10", "90", ACME);
    assert_eq!(
        s.sync(account(vec![bought.clone()])).await["syncStatus"],
        "SUCCESS"
    );
    assert_eq!(
        history_starts(&justetf, ACME).await,
        vec!["2023-03-01".to_owned()],
        "asked from the line's first operation, not a year back"
    );
    assert_eq!(snapshots_before(&s, today).await, vec![]);
    // Rows already there: one typed by hand, one written by an earlier sync or reconstruction.
    let id = s.account_id().await;
    for (date, balance, source) in [
        ("2023-03-02", "1234", "MANUAL"),
        ("2023-03-03", "4321", "DERIVED"),
    ] {
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ($1, $2, $3, $3, now(), $4)",
        )
        .bind(id)
        .bind(chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap())
        .bind(d(balance))
        .bind(source)
        .execute(&s.app.state.db)
        .await
        .unwrap();
    }

    justetf_history(
        &justetf,
        ACME,
        &[
            ("2023-03-01", "95"),
            ("2023-03-02", "96"),
            ("2023-03-03", "97"),
            ("2023-03-06", "98"),
        ],
    )
    .await;
    assert_eq!(s.sync(account(vec![bought])).await["syncStatus"], "SUCCESS");

    assert_eq!(
        snapshots_before(&s, today).await,
        vec![
            ("2023-03-01".to_owned(), d("950"), "DERIVED".to_owned()),
            ("2023-03-02".to_owned(), d("1234"), "MANUAL".to_owned()),
            ("2023-03-03".to_owned(), d("4321"), "DERIVED".to_owned()),
            ("2023-03-06".to_owned(), d("980"), "DERIVED".to_owned()),
        ],
        "the empty days are drawn, the rows already there are kept"
    );
}

#[tokio::test]
async fn a_delisted_line_without_old_prices_leaves_the_days_it_was_held_undrawn() {
    const DELISTED: &str = "FR0000184798";
    let justetf = MockServer::start().await;
    justetf_history(
        &justetf,
        ACME,
        &[
            ("2023-03-01", "100"),
            ("2024-02-01", "110"),
            ("2024-06-03", "120"),
        ],
    )
    .await;
    // The source keeps only the delisted line's last months.
    justetf_history(&justetf, DELISTED, &[("2024-02-01", "5")]).await;
    let s = Synced::with_justetf(&justetf).await;
    let today = s.today();

    let rows = vec![
        trade("op-1", "2023-03-01", "BUY", "10", "90", ACME),
        trade("op-2", "2023-03-01", "BUY", "100", "20", DELISTED),
        trade("op-3", "2024-03-01", "SELL", "100", "4", DELISTED),
    ];
    assert_eq!(
        s.sync(json!([pea(
            vec![position(Some(ACME), "ACME", "10", "1250")],
            "1250",
            "0",
            rows
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );

    assert_eq!(
        history_starts(&justetf, DELISTED).await,
        vec!["2023-03-01".to_owned()]
    );
    assert_eq!(
        snapshots_before(&s, today)
            .await
            .into_iter()
            .map(|(date, balance, _)| (date, balance))
            .collect::<Vec<_>>(),
        vec![
            ("2024-02-01".to_owned(), d("1600")),
            ("2024-06-03".to_owned(), d("1200")),
        ],
        "a day the delisted line is held without a price is not drawn, never valued at zero"
    );
}

#[tokio::test]
async fn a_line_without_operations_and_an_empty_answer_still_ask_from_the_first_operation() {
    const SOLD: &str = "FR0000184798";
    const TRANSFERRED: &str = "LU1829219390";
    let justetf = MockServer::start().await;
    let s = Synced::with_justetf(&justetf).await;
    let account = |rows: Vec<Value>| {
        json!([pea(
            vec![
                position(Some(ACME), "ACME", "10", "1000"),
                // Shares transferred in: no operation names them.
                position(Some(TRANSFERRED), TRANSFERRED, "10", "50"),
            ],
            "1050",
            "0",
            rows
        )])
    };
    let rows = vec![
        trade("op-1", "2022-01-03", "BUY", "5", "20", SOLD),
        trade("op-2", "2022-06-01", "SELL", "5", "10", SOLD),
        trade("op-3", "2023-03-01", "BUY", "10", "90", ACME),
    ];
    assert_eq!(s.sync(account(rows)).await["syncStatus"], "SUCCESS");
    assert_eq!(
        history_starts(&justetf, TRANSFERRED).await,
        vec!["2022-01-01".to_owned()],
        "from the month of the account's first operation"
    );
    assert_eq!(
        history_starts(&justetf, ACME).await,
        vec!["2023-03-01".to_owned()],
        "a held line traded later keeps its own first operation"
    );

    // An empty ledger leaves the stored one in place: its sold line is still asked for.
    assert_eq!(s.sync(account(vec![])).await["syncStatus"], "SUCCESS");
    assert_eq!(
        history_starts(&justetf, SOLD).await,
        vec!["2022-01-01".to_owned(), "2022-01-01".to_owned()]
    );
}

#[tokio::test]
async fn a_held_line_is_dated_by_its_own_account_only() {
    const SOLD: &str = "FR0000184798";
    let justetf = MockServer::start().await;
    let s = Synced::with_justetf(&justetf).await;
    let cto = json!({
        "externalId": "cto-1", "name": "CTO", "type": "COMPTE_TITRES", "balanceEur": 0,
        "cashBalance": 0, "positions": [], "snapshotComplete": true,
        // Bought here long after the PEA's first operation.
        "transactions": [trade("cto-1", "2024-06-03", "BUY", "5", "90", ACME)]
    });
    // The PEA holds ACME with no operation naming it.
    let pea = pea(
        vec![position(Some(ACME), ACME, "10", "1000")],
        "1000",
        "0",
        vec![
            trade("pea-1", "2022-01-03", "BUY", "5", "20", SOLD),
            trade("pea-2", "2022-06-01", "SELL", "5", "10", SOLD),
        ],
    );

    assert_eq!(s.sync(json!([cto, pea])).await["syncStatus"], "SUCCESS");

    assert_eq!(
        history_starts(&justetf, ACME).await,
        vec!["2022-01-01".to_owned()],
        "the PEA line starts in the month of its first operation, independently of the CTO"
    );
}

#[tokio::test]
async fn a_followed_instrument_is_asked_from_the_following_lines_first_operation() {
    const TARGET: &str = "LU1829219390";
    let justetf = MockServer::start().await;
    let s = Synced::with_justetf(&justetf).await;
    // ACME's line follows the fund's price (#1034).
    picsou::db::query(
        "INSERT INTO price_alias (member_id, ticker, target, created_at, updated_at) \
         VALUES ($1, $2, $3, now(), now())",
    )
    .bind(s.member_id)
    .bind(ACME)
    .bind(TARGET)
    .execute(&s.app.state.db)
    .await
    .unwrap();

    let rows = vec![trade("op-1", "2022-01-03", "BUY", "10", "90", ACME)];
    assert_eq!(
        s.sync(json!([pea(
            vec![position(Some(ACME), ACME, "10", "1000")],
            "1000",
            "0",
            rows
        )]))
        .await["syncStatus"],
        "SUCCESS"
    );

    assert_eq!(
        history_starts(&justetf, TARGET).await,
        vec!["2022-01-01".to_owned()]
    );
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/accounts",
        json!([checking(
            "100",
            vec![tx(Some("op-1"), "2026-01-10", "COFFEE", "-3.50")]
        )]),
    )
    .await;
    check_kept_by_hand(BANK, URL, "/api/fortuneo", &sidecar, "ft_chk-1").await;
}

fn cash_move(id: &str, date: &str, label: &str, amount: &str, kind: Option<&str>) -> Value {
    json!({
        "externalId": format!("ft_c_{id}"), "date": date, "operationDate": date, "label": label,
        "amount": n(amount), "txType": kind
    })
}

/// A PEA holding 5 ACME of the 10 it bought at 90 four days ago, sold two days ago at 100 (its
/// price every day), with the cash movements given, or a cash page that was not read.
async fn sync_pea_with_cash(s: &Synced, cash: &str, movements: Option<Vec<Value>>) {
    let today = s.today();
    let trade = |days_ago: u64, amount: &str, quantity: &str, kind: &str| {
        json!({
            "externalId": format!("op-{days_ago}"), "date": day(today, days_ago), "label": "ACME",
            "amount": n(amount), "txType": kind, "quantity": n(quantity), "unitPrice": n("90"),
            "isin": "FR0000120271"
        })
    };
    let total = (d("500") + d(cash)).to_string();
    let mut account = pea(
        vec![position(Some("FR0000120271"), "ACME", "5", "500")],
        &total,
        cash,
        vec![trade(4, "-900", "10", "BUY"), trade(2, "500", "5", "SELL")],
    );
    account["cashMovements"] = json!(movements);
    let status = s.sync(json!([account])).await;
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
}

async fn price_acme(s: &Synced) {
    for days_ago in 1..=4 {
        picsou::db::query(
            "INSERT INTO price_snapshot (ticker, date, price_eur, created_at) VALUES ('FR0000120271', $1, 100, now())",
        )
        .bind(s.today() - chrono::Days::new(days_ago))
        .execute(&s.app.state.db)
        .await
        .unwrap();
    }
}

/// The PEA's.
async fn balances_before_today(s: &Synced) -> Vec<(Decimal, Decimal)> {
    picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE date < $1 \
         AND account_id IN (SELECT id FROM account WHERE type::text = 'PEA') ORDER BY date",
    )
    .bind(s.today())
    .fetch_all(&s.app.state.db)
    .await
    .unwrap()
}

/// Description, type, transfer category, budget-neutral.
async fn transfers(s: &Synced) -> Vec<(String, String, bool, bool)> {
    picsou::db::query_as(
        "SELECT t.description, t.tx_type::text, COALESCE(c.slug = 'investissement', false), t.budget_neutral \
         FROM \"transaction\" t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.external_id LIKE 'ft\\_c\\_%' ESCAPE '\\' ORDER BY t.date, t.id",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn the_cash_page_fills_the_history_and_brings_the_transfers() {
    let s = Synced::new().await;
    let today = s.today();
    price_acme(&s).await;
    let movements = vec![
        cash_move("sale", &day(today, 2), "vente 5 acme", "500", None),
        cash_move("out", &day(today, 3), "retrait", "-20", Some("WITHDRAWAL")),
        cash_move("buy", &day(today, 4), "achat 10 acme", "-900", None),
        cash_move("in", &day(today, 4), "versement", "1000", Some("DEPOSIT")),
    ];

    sync_pea_with_cash(&s, "580", Some(movements.clone())).await;

    let drawn = vec![
        // The deposit and the purchase of the same day leave its closing cash, 100.
        (d("1100"), d("1000")),
        (d("1080"), d("980")),
        // The sale's proceeds stay in the account.
        (d("1080"), d("1030")),
        (d("1080"), d("1030")),
    ];
    assert_eq!(balances_before_today(&s).await, drawn);
    let expected = vec![
        ("versement".to_owned(), "DEPOSIT".to_owned(), true, false),
        ("retrait".to_owned(), "WITHDRAWAL".to_owned(), true, false),
    ];
    assert_eq!(transfers(&s).await, expected);

    // A sync that could not read the page keeps the transfers, the cash and the days.
    sync_pea_with_cash(&s, "580", None).await;
    assert_eq!(transfers(&s).await, expected);
    assert_eq!(balances_before_today(&s).await, drawn);

    // The category a member chose survives the next read. A transfer the page dropped goes once
    // the page covers more than a week before it.
    picsou::db::query(
        "UPDATE \"transaction\" SET category_id = NULL, category_manual = true WHERE external_id = 'ft_c_in'",
    )
    .execute(&s.app.state.db)
    .await
    .unwrap();
    let mut kept: Vec<Value> = movements
        .into_iter()
        .filter(|m| m["externalId"] != "ft_c_out")
        .collect();
    let chosen = ("versement".to_owned(), "DEPOSIT".to_owned(), false, false);
    sync_pea_with_cash(&s, "600", Some(kept.clone())).await;
    assert_eq!(transfers(&s).await, [chosen.clone(), expected[1].clone()]);
    kept.push(cash_move("old", &day(today, 11), "frais", "-1", None));
    sync_pea_with_cash(&s, "600", Some(kept)).await;
    assert_eq!(transfers(&s).await, [chosen]);
}

#[tokio::test]
async fn a_page_window_that_slides_keeps_the_older_cash_and_transfers() {
    let s = Synced::new().await;
    let today = s.today();
    price_acme(&s).await;
    let sale = cash_move("sale", &day(today, 2), "vente 5 acme", "500", None);
    let older = vec![
        sale.clone(),
        cash_move("buy", &day(today, 4), "achat 10 acme", "-900", None),
        cash_move("in", &day(today, 4), "versement", "1000", Some("DEPOSIT")),
    ];
    sync_pea_with_cash(&s, "600", Some(older)).await;
    let drawn = balances_before_today(&s).await;

    sync_pea_with_cash(&s, "600", Some(vec![sale])).await;

    assert_eq!(balances_before_today(&s).await, drawn);
    assert_eq!(transfers(&s).await.len(), 1);
    let days: Vec<(String, Decimal)> =
        picsou::db::query_as("SELECT date::text, cash_eur FROM account_cash_history ORDER BY date")
            .fetch_all(&s.app.state.db)
            .await
            .unwrap();
    assert_eq!(
        days,
        [(5, "0"), (4, "100"), (3, "100"), (2, "600")]
            .map(|(ago, cash)| (day(today, ago), d(cash)))
    );
}

#[tokio::test]
async fn the_days_before_the_first_movement_read_count_the_securities_only() {
    let s = Synced::new().await;
    price_acme(&s).await;
    // Drawn before the cash was ever read.
    sync_pea_with_cash(&s, "600", None).await;
    let securities = [d("1000"), d("1000"), d("500"), d("500")];
    let balances =
        |rows: Vec<(Decimal, Decimal)>| rows.into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(balances(balances_before_today(&s).await), securities);

    let sale = cash_move("sale", &day(s.today(), 2), "vente 5 acme", "500", None);
    sync_pea_with_cash(&s, "600", Some(vec![sale])).await;

    // Known from the eve of that movement: 100 before the sale.
    assert_eq!(
        balances(balances_before_today(&s).await),
        [d("1000"), d("1100"), d("1100"), d("1100")]
    );
}

#[tokio::test]
async fn a_transfer_the_page_window_may_have_cut_is_kept() {
    let s = Synced::new().await;
    let today = s.today();
    price_acme(&s).await;
    let deposit = cash_move("in", &day(today, 3), "versement", "1000", Some("DEPOSIT"));
    let mut buy = cash_move("buy", &day(today, 4), "achat 10 acme", "-900", None);
    let sale = cash_move("sale", &day(today, 2), "vente 5 acme", "500", None);
    sync_pea_with_cash(&s, "600", Some(vec![sale.clone(), deposit, buy.clone()])).await;

    // The window now starts at an operation of two days ago whose value date is older than the
    // deposit it no longer shows.
    buy["operationDate"] = json!(day(today, 2));
    sync_pea_with_cash(&s, "600", Some(vec![sale, buy])).await;

    assert_eq!(transfers(&s).await.len(), 1);
}

#[tokio::test]
async fn transfers_stay_out_of_income_without_the_investment_category() {
    let s = Synced::new().await;
    let today = s.today();
    let deposit =
        |id: &str, ago| cash_move(id, &day(today, ago), "versement", "600", Some("DEPOSIT"));
    sync_pea_with_cash(&s, "600", Some(vec![deposit("first", 4)])).await;
    picsou::db::query("UPDATE category SET archived = true WHERE slug = 'investissement'")
        .execute(&s.app.state.db)
        .await
        .unwrap();

    sync_pea_with_cash(
        &s,
        "600",
        Some(vec![deposit("second", 3), deposit("first", 4)]),
    )
    .await;

    let slugs: Vec<Option<String>> = picsou::db::query_scalar(
        "SELECT c.slug FROM \"transaction\" t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.tx_type = 'DEPOSIT' ORDER BY t.date",
    )
    .fetch_all(&s.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        slugs,
        [
            Some("investissement".to_owned()),
            Some("virement-interne".to_owned())
        ]
    );
}

#[tokio::test]
async fn the_window_fallback_leaves_the_transfers_alone() {
    let s = Synced::new().await;
    let today = s.today();
    let deposit = cash_move("in", &day(today, 4), "versement", "600", Some("DEPOSIT"));
    sync_pea_with_cash(&s, "600", Some(vec![deposit])).await;

    let after = s
        .sync(json!([pea(
            vec![],
            "600",
            "600",
            vec![tx(None, &day(today, 1), "FRAIS", "-1")]
        )]))
        .await;

    assert_eq!(after["syncStatus"], "SUCCESS", "{after}");
    let labels: Vec<String> = s.rows().await.into_iter().map(|row| row.2).collect();
    assert_eq!(labels, ["versement", "FRAIS"]);
    assert_eq!(transfers(&s).await.len(), 1);
}

/// The cash page goes back two years, further than the pairing's usual 90 days: the current
/// account's side, stored long before by an earlier sync, is paired when the deposit arrives.
#[tokio::test]
async fn an_old_deposit_of_the_cash_page_pairs_once_with_the_debit_stored_before() {
    let s = Synced::new().await;
    let today = s.today();
    price_acme(&s).await;
    let debit = |id: &str, ago| tx(Some(id), &day(today, ago), "VIREMENT PEA", "-1000");
    let legs = async || -> Vec<(Decimal, Option<String>, bool)> {
        picsou::db::query_as(
            "SELECT t.amount, c.slug, t.budget_neutral FROM \"transaction\" t \
             LEFT JOIN category c ON c.id = t.category_id \
             WHERE t.description = 'VIREMENT PEA' OR t.tx_type = 'DEPOSIT' \
             ORDER BY t.account_id, t.date",
        )
        .fetch_all(&s.app.state.db)
        .await
        .unwrap()
    };
    let leg = |amount: &str, slug: Option<&str>| (d(amount), slug.map(str::to_owned), false);
    let later = || s.app.clock.advance(std::time::Duration::from_secs(60));
    let first = s
        .sync(json!([checking("100", vec![debit("first", 201)])]))
        .await;
    assert_eq!(first["syncStatus"], "SUCCESS", "{first}");
    assert_eq!(legs().await, [leg("-1000", None)]);

    let page = |label: &str| {
        Some(vec![
            cash_move("sale", &day(today, 2), "vente 5 acme", "500", None),
            cash_move("buy", &day(today, 4), "achat 10 acme", "-900", None),
            cash_move(label, &day(today, 200), label, "1000", Some("DEPOSIT")),
            cash_move("old", &day(today, 220), "frais", "-1", None),
        ])
    };
    later();
    sync_pea_with_cash(&s, "600", page("versement")).await;

    let paired = [
        leg("-1000", Some("virement-interne")),
        leg("1000", Some("investissement")),
    ];
    assert_eq!(legs().await, paired);
    let drawn = [
        (d("1100"), d("1000")),
        (d("1100"), d("1000")),
        (d("1100"), d("1050")),
        (d("1100"), d("1050")),
    ];
    assert_eq!(balances_before_today(&s).await, drawn);

    // The window import, then the same page, then the deposit stored anew under another id.
    later();
    let fallback = s
        .sync(json!([pea(
            vec![position(Some("FR0000120271"), "ACME", "5", "500")],
            "1100",
            "600",
            vec![tx(None, &day(today, 1), "FRAIS", "-1")]
        )]))
        .await;
    assert_eq!(fallback["syncStatus"], "SUCCESS", "{fallback}");
    assert_eq!(legs().await, paired);
    for label in ["versement", "versement especes"] {
        later();
        sync_pea_with_cash(&s, "600", page(label)).await;
        assert_eq!(legs().await, paired, "{label}");
        assert_eq!(balances_before_today(&s).await, drawn, "{label}");
    }

    // Another debit of the same amount next to it is no second side of that deposit.
    later();
    let last = s
        .sync(json!([checking(
            "100",
            vec![debit("first", 201), debit("second", 199)]
        )]))
        .await;
    assert_eq!(last["syncStatus"], "SUCCESS", "{last}");
    assert_eq!(
        legs().await,
        [paired[0].clone(), leg("-1000", None), paired[1].clone()]
    );
}

/// Another bank's import ends, and pairs the transfers, while Fortuneo is being written. The
/// transfer was paired long ago, so the pairing has nothing to change.
#[tokio::test]
async fn a_pairing_run_during_a_sync_does_not_deadlock_with_it() {
    let s = Synced::new().await;
    let today = s.today();
    let body = json!([
        checking(
            "100",
            vec![
                tx(Some("first"), &day(today, 1), "ACHAT", "-20"),
                tx(Some("out"), &day(today, 3), "VIREMENT PEA", "-300"),
            ]
        ),
        pea(
            vec![],
            "250",
            "250",
            vec![operation(
                Some("in"),
                &day(today, 2),
                "VERSEMENT",
                "300",
                None
            )]
        )
    ]);
    assert_eq!(s.sync(body.clone()).await["syncStatus"], "SUCCESS");
    let paired = count(
        &s.app,
        "SELECT COUNT(*) FROM \"transaction\" t JOIN category c ON c.id = t.category_id \
         WHERE c.kind = 'TRANSFER'",
    )
    .await;
    assert_eq!(paired, 2, "the first import paired the transfer");

    // Holds the sync, which has taken the member row, before it reaches the transfer.
    let mut busy = s.app.state.db.begin().await.unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET description = description WHERE description = 'ACHAT'",
    )
    .execute(&mut busy)
    .await
    .unwrap();
    let (synced, pairing, ()) = tokio::join!(
        s.sync(body),
        async {
            s.app.wait_for_blocked(1).await;
            picsou::ledger::transfers::pair_all(
                &s.app.state.db,
                s.member_id,
                today,
                s.app.state.clock.now(),
            )
            .await
        },
        async {
            s.app.wait_for_blocked(2).await;
            // Past PostgreSQL's deadlock_timeout (1 s): the pairing has then done its only check,
            // so the sync is the one PostgreSQL cancels.
            tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
            busy.commit().await.unwrap();
        },
    );

    assert_eq!(synced["syncStatus"], "SUCCESS", "{synced}");
    assert_eq!(pairing.unwrap(), 0);
}

/// Files the only stored row by hand, and answers the category chosen.
async fn file_by_hand(s: &Synced) -> i64 {
    let id: i64 = picsou::db::query_scalar("SELECT id FROM \"transaction\"")
        .fetch_one(&s.app.state.db)
        .await
        .unwrap();
    let categories = s.client.get("/api/categories").send().await.json();
    let chosen = categories[3]["id"].as_i64().unwrap();
    let r = s
        .client
        .put(&format!("/api/transactions/{id}/category"))
        .json(&json!({"categoryId": chosen}))
        .send()
        .await;
    assert_eq!(r.status, 204, "{}", r.text());
    chosen
}

async fn filed(s: &Synced) -> Vec<(Option<i64>, bool)> {
    picsou::db::query_as("SELECT category_id, category_manual FROM \"transaction\"")
        .fetch_all(&s.app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_window_import_keeps_a_category_chosen_by_hand() {
    let s = Synced::new().await;
    let today = s.today();
    let rows = vec![tx(None, &day(today, 3), "BAKERY", "-12.30")];
    s.sync(json!([checking("100", rows.clone())])).await;
    let chosen = file_by_hand(&s).await;

    s.sync(json!([checking("100", rows)])).await;

    assert_eq!(filed(&s).await, vec![(Some(chosen), true)]);
}

#[tokio::test]
async fn an_operation_sent_again_with_an_id_keeps_a_category_chosen_by_hand() {
    let s = Synced::new().await;
    let today = s.today();
    s.sync(json!([checking(
        "100",
        vec![tx(None, &day(today, 3), "BAKERY", "-12.30")]
    )]))
    .await;
    let chosen = file_by_hand(&s).await;

    s.sync(json!([checking(
        "100",
        vec![tx(Some("op-1"), &day(today, 3), "BAKERY", "-12.30")]
    )]))
    .await;

    assert_eq!(filed(&s).await, vec![(Some(chosen), true)]);
}
