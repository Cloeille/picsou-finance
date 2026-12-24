//! Finary XLSX import (FinaryImportServiceTest, FinaryPersistenceHelperTest, FinaryAccountMatcherTest
//! as the file import reaches them).

use chrono::{Duration, NaiveDate};
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::AccountType;
use picsou::testing::{Client, Response, TestApp};
use rust_decimal::Decimal;
use rust_xlsxwriter::Workbook;
use serde_json::{Value, json};

use super::support::{admin_member, file, now};

enum C {
    S(&'static str),
    N(f64),
    Empty,
}

/// An XLSX with the given sheets; strings go through the shared-strings table.
fn xlsx(sheets: &[(&str, Vec<Vec<C>>)]) -> Vec<u8> {
    let mut workbook = Workbook::new();
    for (name, rows) in sheets {
        let sheet = workbook.add_worksheet();
        sheet.set_name(*name).unwrap();
        for (r, row) in rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                match cell {
                    C::S(s) => {
                        sheet.write_string(r as u32, c as u16, *s).unwrap();
                    }
                    C::N(n) => {
                        sheet.write_number(r as u32, c as u16, *n).unwrap();
                    }
                    C::Empty => {}
                }
            }
        }
    }
    workbook.save_to_buffer().unwrap()
}

fn header() -> Vec<C> {
    vec![
        C::S("Name"),
        C::S("Institution"),
        C::S("Balance"),
        C::S("Currency"),
    ]
}

fn account_row(name: &'static str, balance: f64, currency: &'static str) -> Vec<C> {
    vec![C::S(name), C::S("Bank"), C::N(balance), C::S(currency)]
}

fn tx_row(date: String, label: &'static str, amount: f64, account: &'static str) -> Vec<C> {
    let date: &'static str = Box::leak(date.into_boxed_str());
    vec![
        C::S("cat"),
        C::S(date),
        C::S(label),
        C::N(amount),
        C::S("debit"),
        C::S(account),
        C::S("Bank"),
        C::S("EUR"),
    ]
}

fn day(app: &TestApp, offset: i64) -> NaiveDate {
    app.state.clock.today() + Duration::days(offset)
}

async fn preview(client: &Client, bytes: &[u8]) -> Response {
    let (content_type, body) = file(
        "finary.xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        bytes,
    );
    client
        .post("/api/finary/preview")
        .body(&content_type, body)
        .send()
        .await
}

async fn import(client: &Client, body: Value) -> Response {
    client.post("/api/finary/import").json(&body).send().await
}

async fn manual_account(app: &TestApp, member: i64, name: &str, kind: AccountType) -> i64 {
    let mut draft = NewAccount::new(member, name, kind);
    draft.current_balance = Decimal::from(100);
    accounts::insert(&app.state.db, &draft, now())
        .await
        .unwrap()
        .id
}

async fn balance_of(app: &TestApp, id: i64) -> (Decimal, String) {
    picsou::db::query_as("SELECT current_balance, currency FROM account WHERE id = $1")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

async fn snapshots(app: &TestApp, id: i64) -> Vec<(NaiveDate, Decimal, String)> {
    picsou::db::query_as(
        "SELECT date, balance, source FROM balance_snapshot WHERE account_id = $1 ORDER BY date DESC",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

fn mapping(row: &Value, action: &str) -> Value {
    json!({
        "finaryId": row["finaryId"],
        "finaryName": row["finaryName"],
        "finaryCategory": row["finaryCategory"],
        "action": action,
    })
}

#[tokio::test]
async fn preview_reports_rows_and_import_maps_the_balance_and_rebuilds_end_of_day_history() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let existing = manual_account(&app, member, "Compte courant", AccountType::Checking).await;
    let (d1, d2) = (day(&app, -1), day(&app, -2));
    let bytes = xlsx(&[
        (
            "Checkings",
            vec![header(), account_row("Compte courant", 1000.0, "EUR")],
        ),
        (
            "SAVINGS",
            vec![header(), account_row("Livret", 1234.5600000000001, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(d2.to_string(), "Deposit", 200.0, "compte COURANT"),
                tx_row(d1.to_string(), "Withdrawal", -50.0, "Compte courant"),
                tx_row("2024/01/01".into(), "Bad date", 1.0, "Compte courant"),
                vec![
                    C::S("x"),
                    C::S("2024-01-02"),
                    C::S("No amount"),
                    C::Empty,
                    C::Empty,
                    C::S("Compte courant"),
                ],
            ],
        ),
    ]);

    let response = preview(&client, &bytes).await;
    assert_eq!(response.status, 200, "{}", response.text());
    let body = response.json();
    assert_eq!(body["totalTransactionCount"], 2);
    assert_eq!(body["accounts"][0]["finaryId"], "checkings_compte_courant");
    assert_eq!(body["accounts"][0]["transactionCount"], 2);
    assert_eq!(body["accounts"][0]["currentBalance"].to_string(), "1000.0");
    // The sheet is found ignoring case, the balance printed as Java prints the double.
    assert_eq!(body["accounts"][1]["finaryCategory"], "Savings");
    assert_eq!(body["accounts"][1]["suggestedType"], "SAVINGS");
    assert_eq!(
        body["accounts"][1]["currentBalance"].to_string(),
        "1234.5600000000002"
    );
    assert_eq!(body["autoMapped"], false);
    assert_eq!(body["existingPicsouAccounts"][0]["id"], existing);
    assert_eq!(
        body["existingPicsouAccounts"][0]["currentBalanceEur"].to_string(),
        "100.00000000"
    );
    assert_eq!(body["suggestedMappings"][0]["action"], "MAP_EXISTING");
    assert_eq!(body["suggestedMappings"][0]["targetAccountId"], existing);
    assert_eq!(body["suggestedMappings"][1]["action"], "CREATE_NEW");
    assert!(
        body["suggestedMappings"][1]
            .get("targetAccountId")
            .is_none()
    );

    let mut create = mapping(&body["accounts"][1], "CREATE_NEW");
    create["newAccount"] = json!({"name": "Livret", "type": "SAVINGS", "currency": "EUR"});
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [body["suggestedMappings"][0], create]}),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let result = response.json();
    assert_eq!(result["accountsMapped"], 1);
    assert_eq!(result["accountsCreated"], 1);
    assert_eq!(result["transactionsImported"], 2);
    assert_eq!(result["snapshotsCreated"], 4);
    assert_eq!(result["importedAccounts"][1]["color"], "#8b5cf6");
    assert_eq!(
        result["importedAccounts"][1]["currentBalance"].to_string(),
        "1234.5600000000002"
    );

    assert_eq!(balance_of(&app, existing).await.0, Decimal::from(1000));
    let today = app.state.clock.today();
    let history: Vec<(NaiveDate, Decimal)> = snapshots(&app, existing)
        .await
        .into_iter()
        .map(|(d, b, _)| (d, b))
        .collect();
    // End of yesterday is today's balance; end of two days ago is before the -50.
    assert_eq!(
        history,
        vec![
            (today, Decimal::from(1000)),
            (d1, Decimal::from(1000)),
            (d2, Decimal::from(1050))
        ]
    );
    let created: (i64, Option<String>, bool) = picsou::db::query_as(
        "SELECT id, external_account_id, is_manual FROM account WHERE name = 'Livret'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(created.1.as_deref(), Some("finary_Savings_livret"));
    assert!(created.2);

    // The token is consumed; a new preview finds the created account by its external id.
    let again = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": []}),
    )
    .await;
    assert_eq!(again.status, 400);
    assert_eq!(
        again.json()["detail"],
        "Preview expired or invalid -- please re-upload the file"
    );
    let body = preview(&client, &bytes).await.json();
    assert_eq!(body["suggestedMappings"][1]["targetAccountId"], created.0);
    assert_eq!(body["autoMapped"], true);
}

#[tokio::test]
async fn two_rows_onto_one_account_are_rejected_before_anything_changes() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let target = manual_account(&app, member, "Other", AccountType::Checking).await;
    let bytes = xlsx(&[(
        "Checkings",
        vec![
            header(),
            account_row("Joint", 10.0, "EUR"),
            account_row("Perso", 20.0, "EUR"),
        ],
    )]);
    let body = preview(&client, &bytes).await.json();
    let clash: Vec<Value> = body["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let mut m = mapping(row, "MAP_EXISTING");
            m["targetAccountId"] = json!(target);
            m
        })
        .collect();
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": clash}),
    )
    .await;
    assert_eq!(response.status, 400);
    assert_eq!(
        response.json()["detail"],
        format!(
            "Two Finary accounts are mapped onto the same Picsou account {target} -- pick a different account for one of them"
        )
    );
    assert_eq!(balance_of(&app, target).await.0, Decimal::from(100));
}

#[tokio::test]
async fn preview_matches_by_own_name_and_type_never_a_connector_account() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let mut savings_emergency = NewAccount::new(member, "Savings Emergency", AccountType::Savings);
    savings_emergency.external_account_id = Some("finary_Savings_savings_emergency".into());
    accounts::insert(&app.state.db, &savings_emergency, now())
        .await
        .unwrap();
    let mut rainy = NewAccount::new(member, "Rainy day", AccountType::Savings);
    rainy.external_account_id = Some("finary_Savings_emergency".into());
    let rainy = accounts::insert(&app.state.db, &rainy, now())
        .await
        .unwrap()
        .id;
    let mut broker = NewAccount::new(member, "Trade Republic", AccountType::CompteTitres);
    broker.is_manual = false;
    broker.external_account_id = Some("tr_portfolio_42".into());
    accounts::insert(&app.state.db, &broker, now())
        .await
        .unwrap();
    manual_account(&app, member, "Livret A", AccountType::Savings).await;
    manual_account(&app, member, "Livret A", AccountType::LivretA).await;
    let pea = manual_account(&app, member, " PEA banque ", AccountType::Pea).await;

    let bytes = xlsx(&[
        (
            "Savings",
            vec![
                header(),
                account_row("Emergency", 1.0, "EUR"),
                account_row("Livret A", 1.0, "EUR"),
            ],
        ),
        (
            "Investments",
            vec![
                header(),
                account_row("Trade Republic", 1.0, "EUR"),
                account_row("PEA BANQUE", 1.0, "EUR"),
            ],
        ),
    ]);
    let body = preview(&client, &bytes).await.json();
    let targets: Vec<Value> = body["suggestedMappings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.get("targetAccountId").cloned().unwrap_or(Value::Null))
        .collect();
    // Emergency: its own id, not the account whose slug ends the same; Livret A: ambiguous;
    // Trade Republic: owned by its connector; the PEA: trimmed name, compatible type.
    assert_eq!(
        targets,
        vec![json!(rainy), Value::Null, Value::Null, json!(pea)]
    );
}

#[tokio::test]
async fn previews_and_accounts_are_scoped_to_the_member() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let (_, other_member) = app.create_member("bob", "bob-password-123").await;
    let bob = app.login("bob", "bob-password-123").await;
    let foreign = manual_account(&app, other_member, "Compte courant", AccountType::Checking).await;
    let bytes = xlsx(&[(
        "Checkings",
        vec![header(), account_row("Compte courant", 5.0, "EUR")],
    )]);

    let body = preview(&admin, &bytes).await.json();
    assert_eq!(body["existingPicsouAccounts"], json!([]));
    assert_eq!(body["suggestedMappings"][0]["action"], "CREATE_NEW");
    let mut onto_foreign = mapping(&body["accounts"][0], "MAP_EXISTING");
    onto_foreign["targetAccountId"] = json!(foreign);
    let request = json!({"fileToken": body["fileToken"], "mappings": [onto_foreign]});

    let stolen = import(&bob, request.clone()).await;
    assert_eq!(stolen.status, 400);
    assert_eq!(
        stolen.json()["detail"],
        "Preview expired or invalid -- please re-upload the file"
    );
    let response = import(&admin, request).await;
    assert_eq!(response.status, 400);
    assert_eq!(
        response.json()["detail"],
        format!("Account {foreign} not found")
    );
    assert_eq!(balance_of(&app, foreign).await.0, Decimal::from(100));
}

#[tokio::test]
async fn a_missing_rate_aborts_the_import_and_keeps_the_preview() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let bytes = xlsx(&[(
        "Checkings",
        vec![header(), account_row("Dollars", 10.0, "USD")],
    )]);
    let body = preview(&client, &bytes).await.json();
    let mut create = mapping(&body["accounts"][0], "CREATE_NEW");
    create["newAccount"] = json!({"name": "Dollars", "type": "CHECKING", "currency": "USD"});
    let request = json!({"fileToken": body["fileToken"], "mappings": [create.clone()]});

    let response = import(&client, request).await;
    assert_eq!(response.status, 422);
    assert_eq!(
        response.json()["detail"],
        "No EUR rate for USD -- cannot rebuild the balance history, try again once the rate is available"
    );
    let count: i64 = picsou::db::query_scalar("SELECT count(*) FROM account")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(count, 0);
    let skip = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [mapping(&body["accounts"][0], "SKIP")]}),
    )
    .await;
    assert_eq!(skip.status, 200);
    assert_eq!(skip.json()["accountsSkipped"], 1);
}

#[tokio::test]
async fn hand_entered_statements_and_manual_rows_survive_and_dividends_are_restored() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let cto = manual_account(&app, member, "CTO", AccountType::CompteTitres).await;
    let today = app.state.clock.today();
    let (paid, statement, old) = (day(&app, -3), day(&app, -10), day(&app, -20));
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, native_balance) \
         VALUES ($1, $2, 1200, 1200, 'MANUAL', 1200), ($1, $3, 5, 5, 'DERIVED', NULL)",
    )
    .bind(cto)
    .bind(statement)
    .bind(day(&app, -1))
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, is_manual, tx_type, ticker, name) VALUES \
         ($1, $2, 'DIVIDENDE', 59.50, 'EUR', false, 'DIVIDEND', 'TTE.PA', 'TotalEnergies'), \
         ($1, $2, 'Kept by hand', 1, 'EUR', true, NULL, NULL, NULL), \
         ($1, $2, 'Old sync', 3, 'EUR', false, NULL, NULL, NULL)",
    )
    .bind(cto)
    .bind(paid)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO recurring_series (member_id, label, expected_amount, cadence) VALUES ($1, 'Dividende', 59.50, 'MONTHLY')",
    )
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "UPDATE \"transaction\" SET recurring_series_id = (SELECT id FROM recurring_series) WHERE description = 'DIVIDENDE'",
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    let bytes = xlsx(&[
        (
            "Investments",
            vec![header(), account_row("CTO", 1250.0, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(paid.to_string(), "DIVIDENDE", 59.5, "CTO"),
                tx_row(paid.to_string(), "DIVIDENDE", 59.5, "CTO"),
                tx_row(old.to_string(), "Before the statement", 10.0, "CTO"),
            ],
        ),
    ]);
    let body = preview(&client, &bytes).await.json();
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [body["suggestedMappings"][0]]}),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["snapshotsCreated"], 2);

    let history = snapshots(&app, cto).await;
    let dates: Vec<NaiveDate> = history.iter().map(|(d, _, _)| *d).collect();
    assert_eq!(dates, vec![today, paid, statement]);
    assert_eq!(
        history[2],
        (statement, Decimal::from(1200), "MANUAL".to_owned())
    );

    let rows: Vec<(String, bool, Option<String>, Option<String>)> = picsou::db::query_as(
        "SELECT description, is_manual, tx_type, ticker FROM \"transaction\" WHERE account_id = $1 ORDER BY id",
    )
    .bind(cto)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    let described: Vec<(&str, bool, Option<&str>)> = rows
        .iter()
        .map(|(d, m, t, _)| (d.as_str(), *m, t.as_deref()))
        .collect();
    // The stored dividend is one of the two identical credits: the other is new, and plain.
    assert_eq!(
        described,
        vec![
            ("DIVIDENDE", false, Some("DIVIDEND")),
            ("Kept by hand", true, None),
            ("DIVIDENDE", false, None),
            ("Before the statement", false, None),
        ]
    );
    assert_eq!(rows[0].3.as_deref(), Some("TTE.PA"));
    let linked: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM \"transaction\" WHERE recurring_series_id IS NOT NULL",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(linked, 1);
}

#[tokio::test]
async fn rejects_unreadable_uploads_and_expired_previews() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let garbage = preview(&client, b"not a spreadsheet").await;
    assert_eq!(garbage.status, 400);
    assert_eq!(
        garbage.json()["detail"],
        "That file isn't a valid Excel spreadsheet (.xlsx)."
    );
    let empty = preview(&client, b"").await;
    assert_eq!(empty.status, 400);
    assert_eq!(
        empty.json()["detail"],
        "The supplied file was empty (zero bytes long)"
    );

    let bytes = xlsx(&[(
        "Checkings",
        vec![header(), account_row("Joint", 1.0, "EUR")],
    )]);
    let body = preview(&client, &bytes).await.json();
    app.clock.advance(std::time::Duration::from_secs(30 * 60));
    let client = app.login_admin().await;
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": []}),
    )
    .await;
    assert_eq!(response.status, 400);
    assert_eq!(
        response.json()["detail"],
        "Preview expired or invalid -- please re-upload the file"
    );
}

#[tokio::test]
async fn reimporting_finary_handles_transactions_and_statements_dated_before_2000() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let checking = manual_account(&app, member, "Compte courant", AccountType::Checking).await;
    let today = app.state.clock.today();
    let recent = day(&app, -2);
    let pre_2000_manual = NaiveDate::from_ymd_opt(1999, 1, 10).unwrap();
    let pre_2000_after = NaiveDate::from_ymd_opt(1999, 6, 15).unwrap();
    let pre_2000_before = NaiveDate::from_ymd_opt(1998, 12, 1).unwrap();

    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, native_balance) \
         VALUES ($1, $2, 100, 100, 'MANUAL', 100)",
    )
    .bind(checking)
    .bind(pre_2000_manual)
    .execute(&app.state.db)
    .await
    .unwrap();

    let first_bytes = xlsx(&[
        (
            "Checkings",
            vec![header(), account_row("Compte courant", 500.0, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(
                    pre_2000_after.to_string(),
                    "Post-statement deposit",
                    400.0,
                    "Compte courant",
                ),
                tx_row(
                    pre_2000_before.to_string(),
                    "Pre-statement deposit",
                    50.0,
                    "Compte courant",
                ),
            ],
        ),
    ]);
    let first_preview = preview(&client, &first_bytes).await.json();
    let first_import = import(
        &client,
        json!({
            "fileToken": first_preview["fileToken"],
            "mappings": [first_preview["suggestedMappings"][0]]
        }),
    )
    .await;
    assert_eq!(first_import.status, 200, "{}", first_import.text());
    assert_eq!(
        snapshots(&app, checking).await,
        vec![
            // The balance the file gave is the account's opening statement.
            (today, Decimal::from(500), "MANUAL".to_owned()),
            (pre_2000_after, Decimal::from(500), "DERIVED".to_owned()),
            (pre_2000_manual, Decimal::from(100), "MANUAL".to_owned()),
        ]
    );

    // Re-importing onto the same account must replace the pre-2000 derived snapshot rather than
    // failing on UNIQUE(account_id, date), and keep the pre-2000 manual statement intact.
    let second_bytes = xlsx(&[
        (
            "Checkings",
            vec![header(), account_row("Compte courant", 600.0, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(
                    recent.to_string(),
                    "Recent deposit",
                    100.0,
                    "Compte courant",
                ),
                tx_row(
                    pre_2000_after.to_string(),
                    "Post-statement deposit",
                    400.0,
                    "Compte courant",
                ),
                tx_row(
                    pre_2000_before.to_string(),
                    "Pre-statement deposit",
                    50.0,
                    "Compte courant",
                ),
            ],
        ),
    ]);
    let second_preview = preview(&client, &second_bytes).await.json();
    let second_import = import(
        &client,
        json!({
            "fileToken": second_preview["fileToken"],
            "mappings": [second_preview["suggestedMappings"][0]]
        }),
    )
    .await;
    assert_eq!(second_import.status, 200, "{}", second_import.text());
    assert_eq!(
        snapshots(&app, checking).await,
        vec![
            (today, Decimal::from(600), "MANUAL".to_owned()),
            (recent, Decimal::from(600), "DERIVED".to_owned()),
            (pre_2000_after, Decimal::from(500), "DERIVED".to_owned()),
            (pre_2000_manual, Decimal::from(100), "MANUAL".to_owned()),
        ]
    );
}

#[tokio::test]
async fn a_loan_mapped_from_finary_keeps_its_schedule_before_the_imported_days() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let loan = manual_account(&app, member, "Prêt", AccountType::Loan).await;
    let saved = client
        .put(&format!("/api/accounts/{loan}/debt"))
        .json(&json!({"borrowedAmount": 12000, "interestRate": 0, "startDate": "2024-01-15", "endDate": "2025-01-15"}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let bytes = xlsx(&[
        ("Credits", vec![header(), account_row("Prêt", 500.0, "EUR")]),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row("2024-06-01".into(), "Remboursement", 100.0, "Prêt"),
            ],
        ),
    ]);
    let body = preview(&client, &bytes).await.json();
    let mut onto = mapping(&body["accounts"][0], "MAP_EXISTING");
    onto["targetAccountId"] = json!(loan);
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [onto]}),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());

    let dates: Vec<String> = snapshots(&app, loan)
        .await
        .into_iter()
        .rev()
        .map(|(date, _, _)| date.to_string())
        .collect();
    assert_eq!(
        dates[..6],
        [
            "2024-01-15",
            "2024-02-15",
            "2024-03-15",
            "2024-04-15",
            "2024-05-15",
            "2024-06-01"
        ],
        "{dates:?}"
    );
}

#[tokio::test]
async fn a_category_chosen_by_hand_survives_a_second_file_import() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let checking = manual_account(&app, member, "Current", AccountType::Checking).await;
    let bytes = xlsx(&[
        (
            "Checkings",
            vec![header(), account_row("Current", 1250.0, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(day(&app, -3).to_string(), "BAKERY", -50.0, "Current"),
            ],
        ),
    ]);
    let run = || async {
        let body = preview(&client, &bytes).await.json();
        let mut mapping = body["suggestedMappings"][0].clone();
        mapping["action"] = json!("MAP_EXISTING");
        mapping["targetAccountId"] = json!(checking);
        let r = import(
            &client,
            json!({"fileToken": body["fileToken"], "mappings": [mapping]}),
        )
        .await;
        assert_eq!(r.status, 200, "{}", r.text());
    };
    run().await;
    let id: i64 = picsou::db::query_scalar("SELECT id FROM \"transaction\"")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let categories = client.get("/api/categories").send().await.json();
    let chosen = categories[3]["id"].as_i64().unwrap();
    let r = client
        .put(&format!("/api/transactions/{id}/category"))
        .json(&json!({"categoryId": chosen}))
        .send()
        .await;
    assert_eq!(r.status, 204, "{}", r.text());

    run().await;

    let after: Vec<(Option<i64>, bool)> =
        picsou::db::query_as("SELECT category_id, category_manual FROM \"transaction\"")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(after, vec![(Some(chosen), true)]);
}

/// Added at 1,000, then mapped the same day onto a file that says 1,500: today's point is the
/// file's, as the account's balance is.
#[tokio::test]
async fn a_file_mapped_the_day_the_account_is_added_draws_its_own_balance() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let created = client
        .post("/api/accounts")
        .json(
            &json!({"name": "Compte courant", "type": "CHECKING", "currency": "EUR",
                      "isManual": true, "currentBalance": 1000}),
        )
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));

    let bytes = xlsx(&[(
        "Checkings",
        vec![header(), account_row("Compte courant", 1500.0, "EUR")],
    )]);
    let body = preview(&client, &bytes).await.json();
    let mut mapped = mapping(&body["accounts"][0], "MAP_EXISTING");
    mapped["targetAccountId"] = json!(id);
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [mapped]}),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());

    assert_eq!(balance_of(&app, id).await.0, Decimal::from(1500));
    let points = snapshots(&app, id).await;
    assert_eq!(
        (points[0].0, points[0].1),
        (day(&app, 0), Decimal::from(1500)),
        "{points:?}"
    );
}

/// The file creates the account at 1,500 and holds its last row only. One expense typed by hand
/// moves the balance; it does not replace it by the sum of the two rows.
#[tokio::test]
async fn a_manual_row_moves_the_balance_a_finary_file_gave() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let bytes = xlsx(&[
        (
            "Checkings",
            vec![header(), account_row("Courant", 1500.0, "EUR")],
        ),
        (
            "Transactions",
            vec![
                vec![C::S("Category")],
                tx_row(day(&app, -1).to_string(), "Withdrawal", -50.0, "Courant"),
            ],
        ),
    ]);
    let body = preview(&client, &bytes).await.json();
    let mut create = mapping(&body["accounts"][0], "CREATE_NEW");
    create["newAccount"] = json!({"name": "Courant", "type": "CHECKING", "currency": "EUR"});
    let response = import(
        &client,
        json!({"fileToken": body["fileToken"], "mappings": [create]}),
    )
    .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let id = response.json()["importedAccounts"][0]["id"]
        .as_i64()
        .unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));

    let row = client
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": day(&app, 0).to_string(), "description": "Entry", "amount": -10}))
        .send()
        .await;
    assert_eq!(row.status, 201, "{}", row.text());

    assert_eq!(balance_of(&app, id).await.0, Decimal::from(1490));
}

/// An account added by hand, mapped onto a file that says 1,500. The bank says 1,480: the member
/// types it over the file's balance, then imports the same file again.
#[tokio::test]
async fn a_statement_typed_over_a_mapped_file_survives_the_next_import() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let created = client
        .post("/api/accounts")
        .json(
            &json!({"name": "Compte courant", "type": "CHECKING", "currency": "EUR",
                      "isManual": true, "currentBalance": 0}),
        )
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    let bytes = xlsx(&[(
        "Checkings",
        vec![header(), account_row("Compte courant", 1500.0, "EUR")],
    )]);
    let run = || async {
        app.clock.advance(std::time::Duration::from_secs(60));
        let body = preview(&client, &bytes).await.json();
        let mut mapped = mapping(&body["accounts"][0], "MAP_EXISTING");
        mapped["targetAccountId"] = json!(id);
        let response = import(
            &client,
            json!({"fileToken": body["fileToken"], "mappings": [mapped]}),
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.text());
    };
    run().await;
    app.clock.advance(std::time::Duration::from_secs(60));
    let typed = client
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"date": day(&app, 0).to_string(), "balance": 1480}))
        .send()
        .await;
    assert_eq!(typed.status, 201, "{}", typed.text());

    run().await;

    let points = snapshots(&app, id).await;
    assert_eq!(
        (points[0].0, points[0].1, points[0].2.as_str()),
        (day(&app, 0), Decimal::from(1480), "MANUAL"),
        "{points:?}"
    );
}

/// Added at 1,000, typed again at 980 the same day, then mapped onto a file that says 980 too, today's
/// 20 included. Ten more spent leave 970, as when 980 is typed with the account.
#[tokio::test]
async fn a_finary_file_counts_the_rows_of_the_day_a_balance_was_typed_once() {
    for corrected in [false, true] {
        let app = TestApp::with_admin().await;
        let client = app.login_admin().await;
        let created = client
            .post("/api/accounts")
            .json(
                &json!({"name": "Courant", "type": "CHECKING", "currency": "EUR",
                          "isManual": true, "currentBalance": if corrected { 1000 } else { 980 }}),
            )
            .send()
            .await;
        assert_eq!(created.status, 201, "{}", created.text());
        let id = created.json()["id"].as_i64().unwrap();
        app.clock.advance(std::time::Duration::from_secs(60));
        if corrected {
            let typed = client
                .post(&format!("/api/accounts/{id}/history"))
                .json(&json!({"date": day(&app, 0).to_string(), "balance": 980}))
                .send()
                .await;
            assert_eq!(typed.status, 201, "{}", typed.text());
            app.clock.advance(std::time::Duration::from_secs(60));
        }

        let bytes = xlsx(&[
            (
                "Checkings",
                vec![header(), account_row("Courant", 980.0, "EUR")],
            ),
            (
                "Transactions",
                vec![
                    vec![C::S("Category")],
                    tx_row(day(&app, -1).to_string(), "Market", -50.0, "Courant"),
                    tx_row(day(&app, 0).to_string(), "Bakery", -20.0, "Courant"),
                ],
            ),
        ]);
        let body = preview(&client, &bytes).await.json();
        let mut mapped = mapping(&body["accounts"][0], "MAP_EXISTING");
        mapped["targetAccountId"] = json!(id);
        let response = import(
            &client,
            json!({"fileToken": body["fileToken"], "mappings": [mapped]}),
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.text());
        assert_eq!(balance_of(&app, id).await.0, Decimal::from(980));
        app.clock.advance(std::time::Duration::from_secs(60));

        let row = client
            .post(&format!("/api/accounts/{id}/transactions"))
            .json(&json!({"date": day(&app, 0).to_string(), "description": "Entry", "amount": -10}))
            .send()
            .await;
        assert_eq!(row.status, 201, "{}", row.text());

        assert_eq!(
            balance_of(&app, id).await.0,
            Decimal::from(970),
            "typed again: {corrected}"
        );
    }
}

/// The first file gives 1,400 and no transaction; the one of two days later has a transaction of its
/// own day only. What the first said stays.
#[tokio::test]
async fn a_file_keeps_the_balance_the_last_one_gave() {
    let app = TestApp::with_admin().await;
    let member = admin_member(&app).await;
    let current = manual_account(&app, member, "Courant", AccountType::Checking).await;
    let (first, second) = (day(&app, 0), day(&app, 2));
    for (balance, booked) in [(1400.0, None), (1500.0, Some(second))] {
        let client = app.login_admin().await;
        let mut rows = vec![vec![C::S("Category")]];
        if let Some(date) = booked {
            rows.push(tx_row(date.to_string(), "Salary", 60.0, "Courant"));
        }
        let bytes = xlsx(&[
            (
                "Checkings",
                vec![header(), account_row("Courant", balance, "EUR")],
            ),
            ("Transactions", rows),
        ]);
        let body = preview(&client, &bytes).await.json();
        let mut mapped = mapping(&body["accounts"][0], "MAP_EXISTING");
        mapped["targetAccountId"] = json!(current);
        let response = import(
            &client,
            json!({"fileToken": body["fileToken"], "mappings": [mapped]}),
        )
        .await;
        assert_eq!(response.status, 200, "{}", response.text());
        app.clock
            .advance(std::time::Duration::from_secs(2 * 24 * 60 * 60));
    }

    let history: Vec<(NaiveDate, Decimal)> = snapshots(&app, current)
        .await
        .into_iter()
        .map(|(date, balance, _)| (date, balance))
        .collect();
    assert_eq!(
        history,
        [(second, Decimal::from(1500)), (first, Decimal::from(1400))]
    );
}
