//! CSV import of trades and of bank and card statement lines (TransactionImportServiceTest,
//! TransactionRowMapperTest, LedgerRowMapperTest).

use picsou::ledger::model::AccountType;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::support::{account, admin_member, file};

const CSV: &str = "Date;Sens;Ticker;Nom;Quantité;Prix;Frais;Devise\n\
15/01/2020;ACHAT;CW8.PA;Amundi MSCI World;3;412,50;1,99;EUR\n\
20/02/2020;ACHAT;CW8.PA;Amundi MSCI World;2;398,10;1,99;EUR\n\
10/03/2020;VENTE;CW8.PA;Amundi MSCI World;1;350;0;EUR\n";

async fn preview(client: &Client, account_id: i64, content: &str) -> picsou::testing::Response {
    let (content_type, body) = file("ordres.csv", "text/csv", content.as_bytes());
    client
        .post(&format!(
            "/api/accounts/{account_id}/transactions/import/preview"
        ))
        .body(&content_type, body)
        .allow_decimal_strings()
        .send()
        .await
}

fn commit(preview: &Value, mapping: Value) -> Value {
    json!({
        "fileToken": preview["fileToken"],
        "mapping": mapping,
        "dialect": preview["dialect"],
        "hasHeaderRow": preview["hasHeaderRow"],
        "feesIncludedInAmount": false,
        "sideValueMap": {"ACHAT": "BUY", "VENTE": "SELL"},
    })
}

fn full_mapping() -> Value {
    json!({"date": 0, "side": 1, "tickerOrIsin": 2, "name": 3, "quantity": 4, "unitPrice": 5, "fees": 6, "currency": 7})
}

async fn rows(
    app: &TestApp,
    account_id: i64,
) -> Vec<(String, Decimal, Option<Decimal>, Option<String>)> {
    picsou::db::query_as(
        "SELECT tx_type, amount, price_per_unit, ticker FROM \"transaction\" WHERE account_id = $1 ORDER BY date",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn preview_detects_the_dialect_and_mapping_then_import_writes_trades_and_holdings() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;

    let response = preview(&client, cto.id, CSV).await;
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(
        body["dialect"],
        json!({"delimiter": ";", "decimal": "COMMA", "dateFormat": "dd/MM/yyyy"})
    );
    assert_eq!(body["hasHeaderRow"], true);
    assert_eq!(body["mode"], "TRADES");
    assert_eq!(body["totalRows"], 3);
    assert_eq!(body["suggestedMapping"], full_mapping());
    assert_eq!(body["sampleRows"][0][5], "412,50");

    let response = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(response.status, 201);
    assert_eq!(
        response.json(),
        json!({"imported": 3, "skipped": 0, "errors": [], "duplicates": 0})
    );

    let stored = rows(&app, cto.id).await;
    assert_eq!(stored.len(), 3);
    assert_eq!(stored[0].0, "BUY");
    assert_eq!(stored[0].1, "-1239.49".parse::<Decimal>().unwrap());
    assert_eq!(stored[2].0, "SELL");
    assert_eq!(stored[2].1, "350".parse::<Decimal>().unwrap());
    let quantity: Decimal = picsou::db::query_scalar(
        "SELECT quantity FROM account_holding WHERE account_id = $1 AND ticker = 'CW8.PA'",
    )
    .bind(cto.id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(quantity, Decimal::from(4));

    let replay = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(replay.status, 400);
    assert_eq!(
        replay.json()["detail"],
        "Preview expired or invalid -- please re-upload the file"
    );
}

#[tokio::test]
async fn invalid_rows_are_reported_and_valid_ones_still_imported() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let pea = account(&app, admin_member(&app).await, AccountType::Pea, true).await;
    let csv = "date,side,ticker,qty,price,fees,amount\n\
2024-01-02,buy,AIR.PA,2,100.5,1,\n\
,buy,AIR.PA,2,100,0,\n\
2024-01-03,buy,AIR.PA,0,100,0,\n\
2024-01-04,buy,,1,100,0,\n\
2024-01-05,buy,AIR.PA,1,100,-1,\n\
2024-01-06,souscription,AIR.PA,1,,0,\n\
2024-01-07,,AIR.PA,4,,2,-402\n\
2024-13-07,buy,AIR.PA,1,1,0,\n";
    let body = preview(&client, pea.id, csv).await.json();
    assert_eq!(body["dialect"]["delimiter"], ",");
    let mapping = json!({"date": 0, "side": 1, "tickerOrIsin": 2, "quantity": 3, "unitPrice": 4, "fees": 5, "amount": 6});
    let request = json!({
        "fileToken": body["fileToken"], "mapping": mapping,
        "dialect": {"delimiter": ",", "decimal": "DOT", "dateFormat": "yyyy-MM-dd"},
        "hasHeaderRow": true, "feesIncludedInAmount": true,
    });
    let response = client
        .post(&format!("/api/accounts/{}/transactions/import", pea.id))
        .json(&request)
        .send()
        .await;
    assert_eq!(response.status, 201);
    assert_eq!(
        response.json(),
        json!({"imported": 2, "skipped": 6, "duplicates": 0, "errors": [
            {"rowNumber": 3, "message": "Missing date"},
            {"rowNumber": 4, "message": "Missing or non-positive quantity"},
            {"rowNumber": 5, "message": "Missing ticker/ISIN"},
            {"rowNumber": 6, "message": "Fees cannot be negative"},
            {"rowNumber": 7, "message": "Cannot determine BUY/SELL"},
            {"rowNumber": 9, "message": "Invalid date '2024-13-07'"},
        ]})
    );
    let stored = rows(&app, pea.id).await;
    assert_eq!(stored[0].1, "-202.0".parse::<Decimal>().unwrap());
    assert_eq!(stored[1].0, "BUY");
    assert_eq!(stored[1].2, Some("100.00000000".parse().unwrap()));
}

#[tokio::test]
async fn figures_too_large_for_a_decimal_are_reported_on_their_row() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let pea = account(&app, admin_member(&app).await, AccountType::Pea, true).await;
    let csv = "date,side,ticker,qty,price,fees,amount\n\
2024-01-02,buy,AIR.PA,1000000000000000,1000000000000000,0,\n\
2024-01-03,buy,AIR.PA,0.0000000001,,0,-100000000000000000000\n\
2024-01-04,buy,AIR.PA,1,10,0,\n";
    let body = preview(&client, pea.id, csv).await.json();
    let mapping = json!({"date": 0, "side": 1, "tickerOrIsin": 2, "quantity": 3, "unitPrice": 4, "fees": 5, "amount": 6});
    let request = json!({
        "fileToken": body["fileToken"], "mapping": mapping,
        "dialect": {"delimiter": ",", "decimal": "DOT", "dateFormat": "yyyy-MM-dd"},
        "hasHeaderRow": true, "feesIncludedInAmount": true,
    });

    let response = client
        .post(&format!("/api/accounts/{}/transactions/import", pea.id))
        .json(&request)
        .send()
        .await;

    assert_eq!(response.status, 201);
    assert_eq!(
        response.json(),
        json!({"imported": 1, "skipped": 2, "duplicates": 0, "errors": [
            {"rowNumber": 2, "message": "Amount out of range"},
            {"rowNumber": 3, "message": "Amount out of range"},
        ]})
    );
}

#[tokio::test]
async fn header_only_file_has_no_data_rows_and_an_empty_file_is_refused() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;
    let body = preview(&client, cto.id, "Date;Ticker;Quantité\n")
        .await
        .json();
    assert_eq!(body["totalRows"], 0);
    assert_eq!(body["sampleRows"], json!([]));

    let empty = preview(&client, cto.id, "  \n").await;
    assert_eq!(empty.status, 400);
    assert_eq!(empty.json()["detail"], "The file is empty");

    let no_header = preview(&client, cto.id, "2024-01-02,AIR.PA,2\n")
        .await
        .json();
    assert_eq!(no_header["hasHeaderRow"], false);
    assert_eq!(
        no_header["detectedColumns"],
        json!(["Column 1", "Column 2", "Column 3"])
    );
    assert_eq!(no_header["suggestedMapping"], json!({}));
}

#[tokio::test]
async fn trades_need_an_owned_manual_investment_account_and_loans_are_refused() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let admin = admin_member(&app).await;
    let synced = account(&app, admin, AccountType::Pea, false).await;
    let loan = account(&app, admin, AccountType::Loan, true).await;
    let peer_loan = account(&app, admin, AccountType::PeerLoan, true).await;
    let (_, other) = app.create_member("bob", "password-1234").await;
    let foreign = account(&app, other, AccountType::Pea, true).await;

    let r = preview(&client, synced.id, CSV).await;
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json()["detail"],
        "CSV trade import is only available for manual investment accounts"
    );
    for refused in [&loan, &peer_loan] {
        let r = preview(&client, refused.id, CSV).await;
        assert_eq!(r.status, 400);
        assert_eq!(
            r.json()["detail"],
            "CSV transaction import is not available for loans"
        );
    }
    let r = preview(&client, foreign.id, CSV).await;
    assert_eq!(r.status, 404);
    assert_eq!(r.json()["detail"], "Account not found");
}

const STATEMENT: &str = "Date;Libellé;Débit;Crédit\n\
02/11/2024;CB CARREFOUR;45,30;\n\
03/11/2024;VIR SALAIRE;;2 100,00\n\
05/11/2024;CB BOULANGERIE;3,20;\n";

async fn statement_import(
    client: &Client,
    account_id: i64,
    content: &str,
    invert_sign: bool,
) -> picsou::testing::Response {
    let body = preview(client, account_id, content).await.json();
    let mut request = commit(&body, body["suggestedMapping"].clone());
    request["sideValueMap"] = Value::Null;
    request["invertSign"] = json!(invert_sign);
    client
        .post(&format!("/api/accounts/{account_id}/transactions/import"))
        .json(&request)
        .send()
        .await
}

async fn lines(
    app: &TestApp,
    account_id: i64,
) -> Vec<(String, Decimal, String, Option<String>, bool)> {
    picsou::db::query_as(
        "SELECT description, amount, native_currency, tx_type, is_manual FROM \"transaction\" \
         WHERE account_id = $1 ORDER BY date, id",
    )
    .bind(account_id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn balance(app: &TestApp, account_id: i64) -> Decimal {
    picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
        .bind(account_id)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn editing_an_imported_description_refreshes_the_list_label_and_brand_only() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    let content = "Date;Libellé;Débit;Crédit\n02/11/2024;CB CARREFOUR MARCH�;45,30;\n";
    let import = statement_import(&client, checking.id, content, false).await;
    assert_eq!(import.status, 201, "{}", import.text());
    let path = format!("/api/accounts/{}/transactions", checking.id);
    let list = client.get(&path).send().await.json();
    let original = &list[0];
    assert!(original["merchantBrandId"].is_number());
    assert!(original["categoryId"].is_number());
    let id = original["id"].as_i64().unwrap();
    // Renaming to a local shop must also clear the old logo. A later rename may match again.
    for (description, label, branded) in [
        ("CB MARCHÉ BLEU", "Marché Bleu", false),
        ("CB CARREFOUR MARCHÉ", "Carrefour Marché", true),
    ] {
        let response = client
            .put(&format!("{path}/{id}"))
            .json(&json!({"description":description, "date":"2024-11-02", "amount":-45.30}))
            .send()
            .await;
        assert_eq!(response.status, 200, "{}", response.text());
        let refreshed = client.get(&path).send().await.json();
        for row in [&response.json(), &refreshed[0]] {
            assert_eq!(row["description"], description);
            assert_eq!(row["merchantLabel"], label);
            assert_eq!(row["merchantBrandId"].is_number(), branded);
            assert_eq!(row["categoryId"], original["categoryId"]);
        }
    }
}

#[tokio::test]
async fn a_statement_preview_on_a_checking_account_guesses_label_debit_and_credit() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;

    let body = preview(&client, checking.id, STATEMENT).await.json();

    assert_eq!(body["mode"], "CASH");
    assert_eq!(
        body["suggestedMapping"],
        json!({"date": 0, "description": 1, "debit": 2, "credit": 3})
    );
    assert_eq!(body["dialect"]["decimal"], "COMMA");
}

#[tokio::test]
async fn previews_pick_the_mode_of_the_account_type() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let admin = admin_member(&app).await;
    for (account_type, mode) in [
        (AccountType::Savings, "CASH"),
        (AccountType::CreditCard, "CASH"),
        (AccountType::Scpi, "CASH"),
        (AccountType::Per, "TRADES"),
    ] {
        let target = account(&app, admin, account_type, true).await;
        let r = preview(&client, target.id, STATEMENT).await;
        assert_eq!(r.status, 200, "{account_type}");
        assert_eq!(r.json()["mode"], mode, "{account_type}");
    }
}

#[tokio::test]
async fn a_manual_checking_gets_signed_lines_and_its_balance_from_them() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;

    let r = statement_import(&client, checking.id, STATEMENT, false).await;

    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(
        r.json(),
        json!({"imported": 3, "skipped": 0, "errors": [], "duplicates": 0})
    );
    let dec = |s: &str| s.parse::<Decimal>().unwrap();
    assert_eq!(
        lines(&app, checking.id).await,
        vec![
            (
                "CB CARREFOUR".into(),
                dec("-45.30"),
                "EUR".into(),
                Some("WITHDRAWAL".into()),
                true
            ),
            (
                "VIR SALAIRE".into(),
                dec("2100"),
                "EUR".into(),
                Some("DEPOSIT".into()),
                true
            ),
            (
                "CB BOULANGERIE".into(),
                dec("-3.20"),
                "EUR".into(),
                Some("WITHDRAWAL".into()),
                true
            ),
        ]
    );
    assert_eq!(balance(&app, checking.id).await, dec("2051.50"));
}

#[tokio::test]
async fn a_synced_checking_and_an_scpi_keep_their_balance() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let admin = admin_member(&app).await;
    for (account_type, manual) in [(AccountType::Checking, false), (AccountType::Scpi, true)] {
        let target = account(&app, admin, account_type, manual).await;
        picsou::db::query("UPDATE account SET current_balance = 812 WHERE id = $1")
            .bind(target.id)
            .execute(&app.state.db)
            .await
            .unwrap();

        let r = statement_import(&client, target.id, STATEMENT, false).await;

        assert_eq!(r.status, 201, "{account_type}");
        assert_eq!(r.json()["imported"], 3, "{account_type}");
        assert_eq!(lines(&app, target.id).await.len(), 3, "{account_type}");
        assert_eq!(
            balance(&app, target.id).await,
            Decimal::from(812),
            "{account_type}"
        );
    }
}

#[tokio::test]
async fn an_overlapping_statement_leaves_out_the_lines_the_account_holds() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    statement_import(&client, checking.id, STATEMENT, false).await;
    let overlap = "Date;Libellé;Débit;Crédit\n\
02/11/2024;cb  carrefour;45,30;\n\
06/11/2024;CB PHARMACIE;12,00;\n";

    let r = statement_import(&client, checking.id, overlap, false).await;

    assert_eq!(
        r.json(),
        json!({"imported": 1, "skipped": 0, "errors": [], "duplicates": 1})
    );
    assert_eq!(lines(&app, checking.id).await.len(), 4);
}

#[tokio::test]
async fn a_repeat_inside_one_statement_is_kept_and_a_second_import_of_it_is_not() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    let coffees = "Date;Libellé;Montant\n04/11/2024;CB CAFE;-2,50\n04/11/2024;CB CAFE;-2,50\n";

    let first = statement_import(&client, checking.id, coffees, false).await;
    let again = statement_import(&client, checking.id, coffees, false).await;

    assert_eq!(first.json()["imported"], 2);
    assert_eq!(first.json()["duplicates"], 0);
    assert_eq!(again.json()["imported"], 0);
    assert_eq!(again.json()["duplicates"], 2);
    assert_eq!(lines(&app, checking.id).await.len(), 2);
}

#[tokio::test]
async fn repeated_purchases_cross_batch_and_snapshot_boundaries() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    let mut csv = "Date;Libellé;Montant\n".to_owned();
    for day in 1..=105 {
        let date = chrono::NaiveDate::from_yo_opt(2024, day)
            .unwrap()
            .format("%d/%m/%Y");
        csv.push_str(&format!("{date};Cafe;-2,50\n{date};Cafe;-2,50\n"));
    }
    let first = statement_import(&client, checking.id, &csv, false).await;
    let replay = statement_import(&client, checking.id, &csv, false).await;
    assert_eq!(first.json()["imported"], 210);
    assert_eq!(replay.json()["duplicates"], 210);
    assert_eq!(lines(&app, checking.id).await.len(), 210);
    assert_eq!(balance(&app, checking.id).await, Decimal::from(-525));
}

#[tokio::test]
async fn invert_sign_turns_positive_card_purchases_into_outflows() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let card = account(
        &app,
        admin_member(&app).await,
        AccountType::CreditCard,
        true,
    )
    .await;
    let csv =
        "Date;Description;Amount;Currency\n04/11/2024;AMAZON;19,99;eur\n05/11/2024;CAFE;1,00;€\n";

    let r = statement_import(&client, card.id, csv, true).await;

    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.json()["imported"], 2);
    let stored = lines(&app, card.id).await;
    assert_eq!(stored[0].1, "-19.99".parse::<Decimal>().unwrap());
    assert_eq!(stored[0].2, "EUR");
    assert_eq!(stored[1].2, "EUR");
}

#[tokio::test]
async fn invalid_statement_lines_are_reported_by_row_and_valid_ones_still_imported() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    let csv = "Date;Libellé;Montant\n\
02/11/2024;OK;-1,00\n\
;SANS DATE;-1,00\n\
03/11/2024;ZERO;0,00\n\
03/11/2024;VIDE;\n\
03/11/2024;TEXTE;abc\n\
03/11/2024;ENORME;-1000000000000,00\n\
32/11/2024;MAUVAISE DATE;-1,00\n";

    let r = statement_import(&client, checking.id, csv, false).await;

    assert_eq!(r.status, 201);
    assert_eq!(
        r.json(),
        json!({"imported": 1, "skipped": 6, "duplicates": 0, "errors": [
            {"rowNumber": 3, "message": "Missing date"},
            {"rowNumber": 4, "message": "Amount is zero"},
            {"rowNumber": 5, "message": "Missing amount (or debit/credit)"},
            {"rowNumber": 6, "message": "Invalid amount 'abc'"},
            {"rowNumber": 7, "message": "Amount is too large"},
            {"rowNumber": 8, "message": "Invalid date '32/11/2024'"},
        ]})
    );
}

#[tokio::test]
async fn a_token_is_bound_to_its_account_and_its_member() {
    let app = TestApp::with_admin().await;
    let admin_client = app.login_admin().await;
    let admin = admin_member(&app).await;
    let first = account(&app, admin, AccountType::Pea, true).await;
    let second = account(&app, admin, AccountType::Pea, true).await;
    let body = preview(&admin_client, first.id, CSV).await.json();

    let r = admin_client
        .post(&format!("/api/accounts/{}/transactions/import", second.id))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json()["detail"],
        "Preview does not belong to this account"
    );

    let (_, bob) = app.create_member("bob", "password-1234").await;
    let bob_account = account(&app, bob, AccountType::Pea, true).await;
    let bob_client = app.login("bob", "password-1234").await;
    let r = bob_client
        .post(&format!(
            "/api/accounts/{}/transactions/import",
            bob_account.id
        ))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "Preview expired or invalid -- please re-upload the file"
    );

    // The token survived both refusals.
    let r = admin_client
        .post(&format!("/api/accounts/{}/transactions/import", first.id))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(r.status, 201);
}

#[tokio::test]
async fn an_invalid_date_pattern_fails_the_import_and_hands_the_preview_back() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;
    let body = preview(&client, cto.id, CSV).await.json();
    let mut request = commit(&body, full_mapping());
    request["dialect"]["dateFormat"] = json!("dd/MM/yyyy bb");
    let r = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&request)
        .send()
        .await;
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json()["detail"],
        "Invalid date format pattern 'dd/MM/yyyy bb'"
    );
    let r = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&commit(&body, full_mapping()))
        .send()
        .await;
    assert_eq!(r.status, 201);
}

#[tokio::test]
async fn date_patterns_with_time_tokens_import_their_calendar_dates() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;
    let csv = "Date,Side,Ticker,Qty,Price,Fees\n\
2024-01-15 14:30:00,BUY,AIR.PA,2,100,1\n\
2024-02-20 09:05:12,BUY,AIR.PA,1,110,1\n\
2024-03-10 25:00:00,BUY,AIR.PA,1,120,1\n";
    let body = preview(&client, cto.id, csv).await.json();
    let request = json!({
        "fileToken": body["fileToken"],
        "mapping": {"date": 0, "side": 1, "tickerOrIsin": 2, "quantity": 3, "unitPrice": 4, "fees": 5},
        "dialect": {"delimiter": ",", "decimal": "DOT", "dateFormat": "yyyy-MM-dd HH:mm:ss"},
        "hasHeaderRow": true,
        "feesIncludedInAmount": false,
    });
    let r = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&request)
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(
        r.json(),
        json!({
            "imported": 2,
            "skipped": 1,
            "duplicates": 0,
            "errors": [{"rowNumber": 4, "message": "Invalid date '2024-03-10 25:00:00'"}],
        })
    );
    let dates: Vec<chrono::NaiveDate> = picsou::db::query_scalar(
        "SELECT date FROM \"transaction\" WHERE account_id = $1 ORDER BY date",
    )
    .bind(cto.id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        dates,
        vec![
            chrono::NaiveDate::from_ymd_opt(2024, 1, 15).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2024, 2, 20).unwrap(),
        ]
    );
}

#[tokio::test]
async fn side_values_map_case_insensitively_and_metals_take_catalogue_tickers() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let metals = account(
        &app,
        admin_member(&app).await,
        AccountType::PreciousMetals,
        true,
    )
    .await;
    let csv = "date;side;ticker;qty;price\n2024-01-02;Achat;gold:napoleon-20f;1;400\n2024-01-03;Achat;NOPE;1;400\n2024-01-04;Weird;GOLD:NAPOLEON-20F;1;400\n";
    let body = preview(&client, metals.id, csv).await.json();
    let request = json!({
        "fileToken": body["fileToken"],
        "mapping": {"date": 0, "side": 1, "tickerOrIsin": 2, "quantity": 3, "unitPrice": 4},
        "dialect": body["dialect"], "hasHeaderRow": true, "feesIncludedInAmount": false,
        "sideValueMap": {"achat": "buy", "weird": "nope"},
    });
    let r = client
        .post(&format!("/api/accounts/{}/transactions/import", metals.id))
        .json(&request)
        .send()
        .await;
    assert_eq!(
        r.json(),
        json!({"imported": 1, "skipped": 2, "duplicates": 0, "errors": [
            {"rowNumber": 3, "message": "'NOPE' is not a precious metals product"},
            {"rowNumber": 4, "message": "No enum constant com.picsou.model.TransactionType.NOPE"},
        ]})
    );
    assert_eq!(
        rows(&app, metals.id).await[0].3.as_deref(),
        Some("GOLD:NAPOLEON-20F")
    );
}

#[tokio::test]
async fn validation_and_missing_file_errors() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;
    let r = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&json!({"fileToken": " "}))
        .send()
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["errors"],
        json!({"fileToken": "must not be blank", "mapping": "must not be null", "dialect": "must not be null"})
    );
    let (content_type, body) = super::support::multipart(&[super::support::Part::Text {
        name: "other",
        value: "x",
    }]);
    let r = client
        .post(&format!(
            "/api/accounts/{}/transactions/import/preview",
            cto.id
        ))
        .body(&content_type, body)
        .send()
        .await;
    assert_eq!(r.status, 400);
    assert_eq!(r.json()["detail"], "Required part 'file' is not present.");
    let r = client
        .post(&format!(
            "/api/accounts/{}/transactions/import/preview",
            cto.id
        ))
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(r.status, 415);
}

/// A broken export is refused or read as it is, never a panic or a parse that does not return.
#[test]
fn csv_parser_never_panics_on_a_mangled_file() {
    use picsou::transfer::csv_import::csv;

    let files = [
        CSV.to_owned(),
        "Date,Montant\n\"01/02/2020\",\"1 234,56 €\"\n\"a\"\"b\",\u{a0}-1\u{202f}000.5\n"
            .to_owned(),
    ];
    crate::native_sidecars_a::assert_never_panics("csv import", &files, |file| {
        let delimiter = csv::detect_delimiter(file);
        let rows = csv::parse(file, delimiter);
        let _ = csv::parse(file, ';');
        let _ = csv::detect_decimal(&rows);
        let _ = csv::detect_date_format(&rows);
        let _ = csv::java_big_decimal(file);
        for cell in rows.iter().flatten() {
            let _ = csv::parse_decimal(Some(cell), csv::DecimalStyle::Comma);
            let _ = csv::parse_decimal(Some(cell), csv::DecimalStyle::Dot);
            let _ = csv::java_big_decimal(cell);
        }
    });
}

#[tokio::test]
async fn the_database_stays_writable_while_a_statement_import_converts_its_currency() {
    use crate::writer_free::{Slow, stays_writable_while};
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let yahoo = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
        "chart": {"result": [{
            "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
            "timestamp": [1768471200],
            "indicators": {"quote": [{"close": [0.9]}]}
        }], "error": null}
    })));
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(slow)
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let client = app.login_admin().await;
    let checking = account(&app, admin_member(&app).await, AccountType::Checking, true).await;
    picsou::db::query("UPDATE account SET currency = 'USD' WHERE id = $1")
        .bind(checking.id)
        .execute(&app.state.db)
        .await
        .unwrap();

    let r = stays_writable_while(
        &app.state.db,
        &asked,
        statement_import(&client, checking.id, STATEMENT, false),
    )
    .await;

    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(lines(&app, checking.id).await.len(), 3);
}

#[tokio::test]
async fn trade_import_rejects_fees_exceeding_amount_oversized_numbers_and_sanitizes_currency() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;

    // Row 1: valid trade with an invalid/overlong currency cell -> falls back to account currency (EUR).
    // Row 2: valid trade with case-sensitive pence currency "GBp" -> preserved verbatim (not uppercased to GBP).
    // Row 3: BUY where fees (50) > amount (10) with feesIncludedInAmount=true -> row error (no negative unit price).
    // Row 4: oversized quantity >= 10^12 -> row error (never aborts tx with HTTP 500).
    let csv = concat!(
        "Date;Sens;Ticker;Nom;Quantite;Montant;Frais;Devise\n",
        "10/01/2026;ACHAT;CW8.PA;Amundi World;2;-205,00;5,00;NOT_A_VALID_CURRENCY_CODE\n",
        "11/01/2026;ACHAT;VWRL.L;Vanguard FTSE;1;-100,00;0;GBp\n",
        "12/01/2026;ACHAT;CW8.PA;Amundi World;1;-10,00;50,00;EUR\n",
        "13/01/2026;ACHAT;CW8.PA;Amundi World;1000000000000;-100,00;0;EUR\n",
    );
    let prev = preview(&client, cto.id, csv).await;
    assert_eq!(prev.status, 200, "{}", prev.text());
    let prev_json = prev.json();

    let payload = json!({
        "fileToken": prev_json["fileToken"],
        "mapping": {"date": 0, "side": 1, "tickerOrIsin": 2, "name": 3, "quantity": 4, "amount": 5, "fees": 6, "currency": 7},
        "dialect": prev_json["dialect"],
        "hasHeaderRow": true,
        "feesIncludedInAmount": true,
        "sideValueMap": {"ACHAT": "BUY", "VENTE": "SELL"},
    });
    let res = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&payload)
        .send()
        .await;
    assert_eq!(res.status, 201, "{}", res.text());
    let body = res.json();
    assert_eq!(body["imported"], 2);
    assert_eq!(body["skipped"], 2);
    let errors: Vec<&str> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message"].as_str().unwrap())
        .collect();
    assert!(
        errors
            .iter()
            .any(|r| r.contains("Fees exceed transaction amount")),
        "expected fees-exceed-amount row error, got {errors:?}"
    );
    assert!(
        errors.iter().any(|r| r.contains("Amount out of range")),
        "expected out-of-range row error, got {errors:?}"
    );

    let saved: Vec<(String, Decimal, String)> = picsou::db::query_as(
        "SELECT tx_type, price_per_unit, native_currency FROM \"transaction\" WHERE account_id = $1 ORDER BY date",
    )
    .bind(cto.id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[0].0, "BUY");
    assert_eq!(saved[0].1, "100".parse::<Decimal>().unwrap());
    assert_eq!(saved[0].2, "EUR");
    assert_eq!(saved[1].2, "GBp");
}

#[tokio::test]
async fn trade_import_preserves_derived_amount_and_rejects_price_underflow() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let cto = account(
        &app,
        admin_member(&app).await,
        AccountType::CompteTitres,
        true,
    )
    .await;

    // Row 1: quantity rounds to 0.00000001 before deriving price from amount -0.014 -> saved amount stays -0.014.
    // Row 2: positive unit price 0.000000001 rounds to 0 at NUMERIC(20, 8) -> rejected instead of saving 0 cost.
    // Row 3: derived unit price (400 / 100000000000 = 0.000000004) rounds to 0 -> rejected instead of saving 0 cost.
    let csv = concat!(
        "date,side,ticker,qty,price,fees,amount\n",
        "2026-01-10,buy,CW8.PA,0.000000014,,0,-0.014\n",
        "2026-01-11,buy,CW8.PA,100000000000,0.000000001,0,\n",
        "2026-01-12,buy,CW8.PA,100000000000,,0,-400\n",
    );
    let prev = preview(&client, cto.id, csv).await;
    assert_eq!(prev.status, 200, "{}", prev.text());
    let prev_json = prev.json();

    let payload = json!({
        "fileToken": prev_json["fileToken"],
        "mapping": {"date": 0, "side": 1, "tickerOrIsin": 2, "quantity": 3, "unitPrice": 4, "fees": 5, "amount": 6},
        "dialect": {"delimiter": ",", "decimal": "DOT", "dateFormat": "yyyy-MM-dd"},
        "hasHeaderRow": true,
        "feesIncludedInAmount": true,
    });
    let res = client
        .post(&format!("/api/accounts/{}/transactions/import", cto.id))
        .json(&payload)
        .send()
        .await;
    assert_eq!(res.status, 201, "{}", res.text());
    let body = res.json();
    assert_eq!(body["imported"], 1);
    assert_eq!(body["skipped"], 2);
    assert_eq!(body["errors"][0]["message"], "Amount out of range");
    assert_eq!(body["errors"][1]["message"], "Amount out of range");

    let saved: Vec<(Decimal, Decimal, Decimal)> = picsou::db::query_as(
        "SELECT quantity, price_per_unit, amount FROM \"transaction\" WHERE account_id = $1",
    )
    .bind(cto.id)
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0, "0.00000001".parse::<Decimal>().unwrap());
    assert_eq!(saved[0].1, "1400000".parse::<Decimal>().unwrap());
    assert_eq!(saved[0].2, "-0.014".parse::<Decimal>().unwrap());
}

/// The member adds the account at the 1,000 the bank shows, spends 30 in cash, then imports the
/// statement of the month: its payments, those of the day included, are in the 1,000.
#[tokio::test]
async fn a_statement_imported_the_day_the_account_is_added_keeps_the_balance_typed() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let created = client
        .post("/api/accounts")
        .json(
            &json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
                      "currentBalance": 1000}),
        )
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    let spend = async |amount: i64| {
        app.clock.advance(std::time::Duration::from_secs(60));
        let row = client
            .post(&format!("/api/accounts/{id}/transactions"))
            .json(&json!({"date": "2026-01-15", "description": "Entry", "amount": amount}))
            .send()
            .await;
        assert_eq!(row.status, 201, "{}", row.text());
        app.clock.advance(std::time::Duration::from_secs(60));
    };
    spend(-30).await;

    let statement = "Date;Libellé;Débit;Crédit\n\
                     10/01/2026;CB CARREFOUR;45,30;\n\
                     15/01/2026;CB BOULANGERIE;3,20;\n";
    let r = statement_import(&client, id, statement, false).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.json()["imported"], 2);
    assert_eq!(balance(&app, id).await, Decimal::from(970));

    spend(-10).await;
    assert_eq!(balance(&app, id).await, Decimal::from(960));
}

/// The account is added at zero. The member types the 1,000 the bank shows, as the note on this import
/// asks, then imports the statement of the month: its payment of the day is in the 1,000, as it is
/// when that figure is typed with the account.
#[tokio::test]
async fn a_balance_typed_just_before_a_file_counts_the_rows_of_that_day() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let created = client
        .post("/api/accounts")
        .json(
            &json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
                      "currentBalance": 0}),
        )
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));
    let typed = client
        .post(&format!("/api/accounts/{id}/history"))
        .json(&json!({"date": "2026-01-15", "balance": 1000}))
        .send()
        .await;
    assert_eq!(typed.status, 201, "{}", typed.text());
    app.clock.advance(std::time::Duration::from_secs(60));

    let statement = "Date;Libellé;Débit;Crédit\n\
                     10/01/2026;CB CARREFOUR;45,30;\n\
                     15/01/2026;CB BOULANGERIE;3,20;\n";
    let r = statement_import(&client, id, statement, false).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.json()["imported"], 2);

    assert_eq!(balance(&app, id).await, Decimal::from(1000));
}

/// Added at 1,000, then an entry of 30 by hand and a file with a row of the day. The entry was a
/// mistake: deleting it gives the 30 back, as it did before the file.
#[tokio::test]
async fn a_hand_entry_deleted_after_a_file_gives_its_amount_back() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let created = client
        .post("/api/accounts")
        .json(
            &json!({"name": "Courant", "type": "CHECKING", "currency": "EUR", "isManual": true,
                      "currentBalance": 1000}),
        )
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let id = created.json()["id"].as_i64().unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));
    let entry = client
        .post(&format!("/api/accounts/{id}/transactions"))
        .json(&json!({"date": "2026-01-15", "description": "Entry", "amount": -30}))
        .send()
        .await;
    assert_eq!(entry.status, 201, "{}", entry.text());
    let entry = entry.json()["id"].as_i64().unwrap();
    app.clock.advance(std::time::Duration::from_secs(60));
    let statement = "Date;Libellé;Débit;Crédit\n\
                     10/01/2026;CB CARREFOUR;45,30;\n\
                     15/01/2026;CB BOULANGERIE;3,20;\n";
    let r = statement_import(&client, id, statement, false).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let before = balance(&app, id).await;
    app.clock.advance(std::time::Duration::from_secs(60));

    let deleted = client
        .delete(&format!("/api/accounts/{id}/transactions/{entry}"))
        .send()
        .await;
    assert_eq!(deleted.status, 204, "{}", deleted.text());

    assert_eq!(balance(&app, id).await - before, Decimal::from(30));
}

/// A livret the bank last valued at 1,000 on the morning of 12 January; the daily job repeats that
/// figure. The member takes it over, then imports the statement of the month. Nobody typed a balance
/// on the 12th: the row booked that day came after the sync, as the one of the 13th.
#[tokio::test]
async fn a_file_moves_the_balance_of_an_account_taken_over() {
    let app = TestApp::with_admin().await;
    let client = app.login_admin().await;
    let member = admin_member(&app).await;
    let id = account(&app, member, AccountType::Checking, false).await.id;
    // Bound, as the app stores them: SQLite compares instants as text.
    let at = |instant: &str| instant.parse::<chrono::DateTime<chrono::Utc>>().unwrap();
    let requisition: i64 = picsou::db::query_scalar(
        "INSERT INTO requisition (member_id, requisition_id, institution_id, institution_name, status, \
         created_at, updated_at) \
         VALUES ($1, 'req-example', 'Synthetic Bank::FR::personal', 'Synthetic Bank', 'LINKED', now(), now()) \
         RETURNING id",
    )
    .bind(member)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "UPDATE account SET current_balance = 1000, external_account_id = 'uid-example', \
         requisition_id = $1, last_synced_at = $2 WHERE id = $3",
    )
    .bind(requisition)
    .bind(at("2026-01-15T07:00:00Z"))
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    for day in ["2026-01-12", "2026-01-13", "2026-01-14", "2026-01-15"] {
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ($1, $2, 1000, 1000, $3, 'DERIVED')",
        )
        .bind(id)
        .bind(day.parse::<chrono::NaiveDate>().unwrap())
        .bind(at(&format!("{day}T07:00:00Z")))
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    let taken_over = client
        .put(&format!("/api/accounts/{id}"))
        .json(
            &json!({"name": "Account", "type": "CHECKING", "currency": "EUR", "isManual": true,
                      "currentBalance": 1000}),
        )
        .send()
        .await;
    assert_eq!(taken_over.status, 200, "{}", taken_over.text());
    app.clock.advance(std::time::Duration::from_secs(60));

    let statement = "Date;Libellé;Débit;Crédit\n\
                     12/01/2026;CB CARREFOUR;50,00;\n\
                     13/01/2026;CB BOULANGERIE;30,00;\n";
    let r = statement_import(&client, id, statement, false).await;
    assert_eq!(r.status, 201, "{}", r.text());
    assert_eq!(r.json()["imported"], 2);

    assert_eq!(balance(&app, id).await, Decimal::from(920));
}
