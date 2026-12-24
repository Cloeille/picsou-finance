//! Savings endpoints and the quinzaine interest projection.

use picsou::ledger::accounts::NewAccount;
use picsou::ledger::model::AccountType;
use picsou::wealth::savings::interest::project;
use picsou::wealth::savings::model::{RateBasis, SavingsConfig, SavingsProduct};
use serde_json::json;

use super::goals::Fixture;
use super::support::{account, d, day};

fn config(
    product: SavingsProduct,
    rate: &str,
    basis: RateBasis,
    tax: Option<&str>,
) -> SavingsConfig {
    SavingsConfig {
        account_id: 1,
        product,
        annual_rate: d(rate),
        rate_basis: basis,
        tax_rate_pct: tax.map(d),
        ceiling: None,
    }
}

#[test]
fn a_flat_year_at_three_percent_earns_three_hundred() {
    let p = project(
        &config(SavingsProduct::LivretA, "3.00", RateBasis::Net, None),
        d("10000"),
        &[],
        day("2025-12-31"),
    );
    assert_eq!(p.estimated_interest_ytd, d("300.00"));
    assert_eq!(p.projected_interest_full_year, d("300.00"));
    assert_eq!(p.next_capitalization_date, day("2025-12-31"));
    assert!(p.net_of_tax);
}

#[test]
fn a_deposit_earns_from_the_next_quinzaine() {
    let p = project(
        &config(SavingsProduct::LivretA, "3.00", RateBasis::Net, None),
        d("10000"),
        &[(day("2025-01-20"), d("1200"))],
        day("2025-12-31"),
    );
    assert_eq!(p.estimated_interest_ytd, d("333.00"));
}

#[test]
fn a_gross_commercial_rate_loses_the_flat_tax() {
    let p = project(
        &config(
            SavingsProduct::Commercial,
            "4.00",
            RateBasis::Gross,
            Some("30.00"),
        ),
        d("5000"),
        &[],
        day("2025-12-31"),
    );
    assert_eq!(p.estimated_interest_ytd, d("140.00"));
    assert_eq!(p.annual_rate_pct, d("2.80"));
    assert!(!p.net_of_tax);
}

#[tokio::test]
async fn suggestions_list_synced_unconfigured_books_by_name() {
    let f = Fixture::new().await;
    let mut synced = NewAccount::new(f.member, "LIVRET A M DUPONT", AccountType::Checking);
    synced.is_manual = false;
    let synced = account(&f.app, synced).await.id;
    let mut manual = NewAccount::new(f.member, "Livret A", AccountType::Checking);
    manual.is_manual = true;
    account(&f.app, manual).await;
    let body = f.admin.get("/api/savings/suggestions").send().await.json();
    let rows = body.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{body}");
    assert_eq!(rows[0]["accountId"], synced);
    assert_eq!(rows[0]["suggestedProduct"], "LIVRET_A");
}

#[tokio::test]
async fn the_config_is_upserted_retypes_the_account_and_is_member_scoped() {
    let f = Fixture::new().await;
    let id = f.account(f.member, AccountType::Checking, "1000").await;
    let put = |body: serde_json::Value| {
        let client = &f.admin;
        async move {
            client
                .put(&format!("/api/accounts/{id}/savings-config"))
                .json(&body)
                .send()
                .await
        }
    };
    let response = put(json!({"product": "LIVRET_A", "annualRate": 3, "rateBasis": "GROSS"})).await;
    assert_eq!(response.status, 400);
    assert!(
        response.json()["detail"]
            .as_str()
            .unwrap()
            .starts_with("Regulated savings products (LIVRET_A)")
    );

    let response =
        put(json!({"product": "LEP", "annualRate": 4, "rateBasis": "NET", "ceiling": 10000})).await;
    assert_eq!(response.status, 200, "{}", response.text());
    let response = put(json!({"product": "LEP", "annualRate": 3.5, "rateBasis": "NET"})).await;
    assert_eq!(response.status, 200);
    let rows: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM savings_interest_config WHERE account_id = $1",
    )
    .bind(id)
    .fetch_one(&f.app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, 1);
    let kind: String = picsou::db::query_scalar("SELECT type::text FROM account WHERE id = $1")
        .bind(id)
        .fetch_one(&f.app.state.db)
        .await
        .unwrap();
    assert_eq!(kind, "LEP");

    let response = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    assert_eq!(response.json()["basis"], "NET");

    let response = f
        .admin
        .delete(&format!("/api/accounts/{id}/savings-config"))
        .send()
        .await;
    assert_eq!(response.status, 204);
    let response = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await;
    assert_eq!(response.status, 404);

    let (_, other) = f.app.create_member("other", "password-1234").await;
    let foreign = f.account(other, AccountType::Savings, "10").await;
    let response = f
        .admin
        .delete(&format!("/api/accounts/{foreign}/savings-config"))
        .send()
        .await;
    assert_eq!(response.status, 404);
}

#[tokio::test]
async fn non_eur_savings_projection_uses_native_balance_without_mixing_eur_snapshots() {
    let f = Fixture::new().await;
    let id = f.account(f.member, AccountType::Savings, "12000").await;
    picsou::db::query("UPDATE account SET currency = 'USD' WHERE id = $1")
        .bind(id)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    // Configure 2.4% NET rate -> 10,000 USD opening + 2,000 USD deposit on Jan 10 (earns from
    // Jan 16, 23 quinzaines) -> full year = 10000*2.4%/24*24 + 2000*2.4%/24*23 = 240 + 46 = 286.00.
    let resp = f
        .admin
        .put(&format!("/api/accounts/{id}/savings-config"))
        .json(&json!({"product": "COMMERCIAL", "annualRate": 2.4, "rateBasis": "NET"}))
        .send()
        .await;
    assert_eq!(resp.status, 200, "{}", resp.text());
    picsou::db::query(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, created_at, is_manual, budget_neutral) \
         VALUES ($1, '2026-01-10', 'Deposit', 2000, 'USD', now(), true, false)",
    )
    .bind(id)
    .execute(&f.app.state.db)
    .await
    .unwrap();
    // Case 1: EUR-only snapshot (native_balance IS NULL, balance = 9600 EUR != 12000 USD).
    // Must fall back to account.current_balance - movements (10000 USD), NOT 9600 - 2000 = 7600.
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, native_balance, created_at) \
         VALUES ($1, '2026-01-12', 9600, 0, NULL, now())",
    )
    .bind(id)
    .execute(&f.app.state.db)
    .await
    .unwrap();

    let proj_fallback = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await
        .json();
    assert_eq!(
        proj_fallback["projectedInterestFullYear"].to_string(),
        "286.00"
    );

    // Case 2: Snapshot with native_balance = 12000 USD (while EUR balance = 9600 EUR).
    picsou::db::query("UPDATE balance_snapshot SET native_balance = 12000 WHERE account_id = $1")
        .bind(id)
        .execute(&f.app.state.db)
        .await
        .unwrap();
    let proj_native = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await
        .json();
    assert_eq!(
        proj_native["projectedInterestFullYear"].to_string(),
        "286.00"
    );
}

/// A euro book holding 10,000 receives 100,000 yen, 600 EUR at 0.006: it holds 10,600.
#[tokio::test]
async fn a_foreign_deposit_earns_the_interest_of_its_euros() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/JPYEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.006},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.006]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = picsou::testing::TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let member: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let f = Fixture { app, admin, member };
    let id = f.account(f.member, AccountType::Savings, "10000").await;
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, native_balance, \
         created_at, statement_entered_at, source) \
         VALUES ($1, '2026-01-02', 10000, 10000, 10000, $2, $3, 'MANUAL')",
    )
    .bind(id)
    .bind(picsou::testing::epoch())
    .bind(picsou::testing::epoch())
    .execute(&f.app.state.db)
    .await
    .unwrap();
    let configured = f
        .admin
        .put(&format!("/api/accounts/{id}/savings-config"))
        .json(&json!({"product": "COMMERCIAL", "annualRate": 2.4, "rateBasis": "NET"}))
        .send()
        .await;
    assert_eq!(configured.status, 200, "{}", configured.text());

    let deposit = f
        .admin
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(
            &json!({"date": "2026-01-10", "description": "Virement", "amount": 100_000,
                      "txType": "DEPOSIT", "currency": "JPY"}),
        )
        .send()
        .await;
    assert!(deposit.status.is_success(), "{}", deposit.text());
    let account = f
        .admin
        .get(&format!("/api/accounts/{id}"))
        .send()
        .await
        .json();
    assert_eq!(d(&account["currentBalance"].to_string()), d("10600"));

    // 10,000 over 24 fortnights at 0.1% each, then 600 from 16 January, over 23.
    let estimate = f
        .admin
        .get(&format!("/api/accounts/{id}/savings-interest"))
        .send()
        .await
        .json();
    assert_eq!(
        d(&estimate["projectedInterestFullYear"].to_string()),
        d("253.80"),
        "{estimate}"
    );
}
