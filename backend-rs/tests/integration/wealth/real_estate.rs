//! Real estate summary (shares, linked loans, SCPI paper line), valuation history, geocoding.

use picsou::ledger::accounts::NewAccount;
use picsou::ledger::model::AccountType;
use picsou::testing::{Client, TestApp};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::support::{account, d};
use crate::writer_free::{Slow, stays_writable_while};

async fn admin_member(app: &TestApp) -> i64 {
    picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_summary_weighs_properties_loans_and_scpi_by_the_members_share() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member = admin_member(&app).await;
    let mut flat = NewAccount::new(member, "Appartement", AccountType::RealEstate);
    flat.is_manual = true;
    flat.current_balance = d("300000");
    let flat = account(&app, flat).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, notary_fees, city, rental_income, valuation_mode) \
         VALUES ($1, $2, 250000, 20000, 'Lyon', 900, 'MANUAL')",
    )
    .bind(flat)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut loan = NewAccount::new(member, "Prêt immo", AccountType::Loan);
    loan.is_manual = true;
    loan.current_balance = d("120000");
    let loan = account(&app, loan).await.id;
    picsou::db::query(
        "INSERT INTO debt (member_id, account_id, linked_account_id, borrowed_amount, lender_name, monthly_payment) \
         VALUES ($1, $2, $3, 150000, 'Banque', 800)",
    )
    .bind(member)
    .bind(loan)
    .bind(flat)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut scpi = NewAccount::new(member, "CORUM XL", AccountType::Scpi);
    scpi.is_manual = true;
    scpi.current_balance = d("5000");
    let scpi = account(&app, scpi).await.id;
    picsou::db::query("INSERT INTO scpi_position (account_id, member_id, share_count, management_company) VALUES ($1, $2, 25, 'CORUM')")
        .bind(scpi)
        .bind(member)
        .execute(&app.state.db)
        .await
        .unwrap();

    let response = admin.get("/api/real-estate/summary").send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    let body = response.json();
    assert_eq!(body["grossValue"].to_string(), "300000.00");
    assert_eq!(body["outstandingDebt"].to_string(), "120000.00");
    assert_eq!(body["netValue"].to_string(), "180000.00");
    assert_eq!(body["costBasis"].to_string(), "270000.00");
    assert_eq!(body["unrealizedGainPercent"].to_string(), "11.11");
    assert_eq!(body["loanToValue"].to_string(), "40.00");
    assert_eq!(body["monthlyRentalIncome"].to_string(), "900.00");
    let property = &body["properties"][0];
    assert_eq!(property["city"], "Lyon");
    assert_eq!(property["valuationMode"], "MANUAL");
    assert_eq!(property["loans"][0]["lenderName"], "Banque");
    assert_eq!(property["loans"][0]["monthlyPayment"].to_string(), "800.00");
    assert_eq!(body["paperGross"].to_string(), "5000.00");
    assert_eq!(body["paper"][0]["managementCompany"], "CORUM");
    assert_eq!(body["paper"][0]["valuationStatus"], "PRICE_INCOMPLETE");

    // A member who cannot read the property sees an empty summary and a 404 on its history.
    app.create_member("other", "password-1234").await;
    let other = app.login("other", "password-1234").await;
    let body = other.get("/api/real-estate/summary").send().await.json();
    assert_eq!(body["properties"], json!([]));
    assert!(body.get("loanToValue").is_none());
    assert_eq!(
        other
            .get(&format!("/api/real-estate/{flat}/valuations"))
            .send()
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn each_linked_loan_keeps_its_own_visibility_and_ownership() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member = admin_member(&app).await;
    let (_, other) = app.create_member("other", "password-1234").await;
    let property = account(
        &app,
        NewAccount::new(member, "House", AccountType::RealEstate),
    )
    .await
    .id;
    let db = &app.state.db;
    for (owner, name, share) in [
        (member, "First", None),
        (other, "Shared", Some(25i32)),
        (other, "Private", None),
    ] {
        let mut loan = NewAccount::new(owner, name, AccountType::Loan);
        loan.current_balance = d("200");
        let id = account(&app, loan).await.id;
        picsou::db::query("INSERT INTO debt (member_id, account_id, linked_account_id, borrowed_amount) VALUES ($1, $2, $3, 200)")
            .bind(owner).bind(id).bind(property).execute(db).await.unwrap();
        if let Some(percent) = share {
            picsou::db::query("INSERT INTO account_ownership (account_id, member_id, share_percent) VALUES ($1, $2, $3)")
                .bind(id).bind(member).bind(percent).execute(db).await.unwrap();
        }
    }
    let body = admin.get("/api/real-estate/summary").send().await.json();
    let loans = &body["properties"][0]["loans"];
    assert_eq!(loans.as_array().unwrap().len(), 2);
    assert_eq!(loans[0]["name"], "First");
    assert_eq!(loans[1]["name"], "Shared");
    assert_eq!(body["outstandingDebt"].to_string(), "250.00");
}

#[tokio::test]
async fn the_valuation_history_is_newest_first() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let member = admin_member(&app).await;
    let flat = account(
        &app,
        NewAccount::new(member, "Maison", AccountType::RealEstate),
    )
    .await
    .id;
    for (date, value) in [("2024-06-01", "200000"), ("2025-06-01", "210000")] {
        picsou::db::query(
            "INSERT INTO property_valuation (account_id, member_id, valued_at, estimated_value, provider, confidence, sample_size) \
             VALUES ($1, $2, $3::date, $4::numeric, 'CEREMA_DVF', 'MEDIUM', 12)",
        )
        .bind(flat)
        .bind(member)
        .bind(date)
        .bind(value)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    let summary = admin.get("/api/real-estate/summary").send().await.json();
    assert_eq!(summary["properties"][0]["lastValuedAt"], "2025-06-01");
    assert_eq!(summary["properties"][0]["lastConfidence"], "MEDIUM");
    let body = admin
        .get(&format!("/api/real-estate/{flat}/valuations"))
        .send()
        .await
        .json();
    assert_eq!(body[0]["valuedAt"], "2025-06-01");
    assert_eq!(body[0]["estimatedValue"].to_string(), "210000.00000000");
    assert_eq!(body[0]["confidence"], "MEDIUM");
    assert_eq!(body[1]["valuedAt"], "2024-06-01");
}

#[tokio::test]
async fn geocoding_maps_features_skips_short_queries_and_is_rate_limited() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .and(query_param("q", "8 bd du port"))
        .and(query_param("limit", "10"))
        .and(query_param("index", "address"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"features":[
                {"geometry":{"coordinates":[2.290084,49.897443]},"properties":{"label":"8 Boulevard du Port 80000 Amiens","score":0.49159121588068583,"citycode":"80021","postcode":"80000","city":"Amiens"}},
                {"properties":{"label":"no place"}}
            ]}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("GEOCODING_API_URL", server.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;

    assert_eq!(
        admin.get("/api/geocode?q=ab").send().await.json(),
        json!([])
    );
    let body = admin
        .get("/api/geocode?q=%208%20bd%20du%20port%20&limit=50")
        .send()
        .await
        .json();
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(body[0]["inseeCode"], "80021");
    assert_eq!(body[0]["latitude"].to_string(), "49.897443");
    assert_eq!(body[0]["score"].to_string(), "0.49159121588068583");
    assert_eq!(admin.get("/api/geocode").send().await.status, 400);

    for _ in 0..59 {
        admin.get("/api/geocode?q=rue").send().await;
    }
    let limited = admin.get("/api/geocode?q=rue").send().await;
    assert_eq!(limited.status, 429);
    assert!(limited.body.is_empty());
}

#[tokio::test]
async fn geocode_rate_limit_cannot_be_bypassed_by_rotating_member_id() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(r#"{"features":[]}"#, "application/json"),
        )
        .mount(&server)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("GEOCODING_API_URL", server.uri())
        .spawn()
        .await;
    let managed = app.create_managed_member("Kid").await;
    let admin = app.login_admin().await;

    for i in 0..60 {
        let target = if i % 2 == 0 { managed } else { 10_000 + i };
        let resp = admin
            .get(&format!("/api/geocode?q=rue&memberId={target}"))
            .send()
            .await;
        assert_eq!(resp.status, 200);
    }
    for target in [managed, 99_999] {
        let limited = admin
            .get(&format!("/api/geocode?q=rue&memberId={target}"))
            .send()
            .await;
        assert_eq!(limited.status, 429);
        assert!(limited.body.is_empty());
    }
}

#[tokio::test]
async fn property_valuation_adjusts_reindexes_geocodes_and_respects_manual_lock() {
    use picsou::ledger::model::{ValuationMode, ValuationStatus};
    use picsou::wealth::real_estate::valuation::{
        FullMetadata, compute_adjustments, estimate, refresh_all_for_member,
    };

    // Pure adjustments: capped additive extras reconcile with added_amount, energy supersedes era,
    // bounds bracket the adjusted estimate.
    let hoarder = FullMetadata {
        id: 1,
        member_id: 1,
        account_id: 1,
        purchase_price: d("300000"),
        agency_fees: None,
        notary_fees: None,
        works_cost: None,
        property_type: Some("HOUSE".to_owned()),
        address: None,
        postal_code: None,
        city: None,
        country: Some("FR".to_owned()),
        insee_code: Some("33063".to_owned()),
        latitude: None,
        longitude: None,
        surface_area: Some(d("100")),
        land_area: Some(d("100000")),
        construction_year: Some(1960),
        rooms: None,
        bathrooms: Some(2),
        floor_number: Some(0),
        floors_total: None,
        has_elevator: None,
        garage_count: 20,
        parking_count: 20,
        has_garden: false,
        has_terrace: false,
        has_balcony: false,
        energy_class: Some("A".to_owned()),
        valuation_mode: ValuationMode::Estimated,
    };
    let adj = compute_adjustments(&hoarder, d("400000"), Some(d("4000")));
    assert!(!adj.applied.iter().any(|a| a.code.starts_with("ERA_")));
    assert_eq!(adj.added_amount.to_string(), "240000");
    let disclosed_additive: rust_decimal::Decimal = adj
        .applied
        .iter()
        .filter(|a| a.sqm.is_some())
        .filter_map(|a| a.amount)
        .sum();
    assert_eq!(disclosed_additive.to_string(), "240000.00");
    let low = adj.apply_to(Some(d("340000"))).unwrap();
    let high = adj.apply_to(Some(d("470000"))).unwrap();
    assert!(adj.value >= low && adj.value <= high);

    // End-to-end estimate over wiremocked IGN + Cerema + INSEE.
    let geocode_srv = MockServer::start().await;
    let cerema_srv = MockServer::start().await;
    let insee_srv = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/search"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"features":[{"geometry":{"coordinates":[-0.58,44.84]},
               "properties":{"label":"10 Rue Test 33000 Bordeaux","score":0.95,"citycode":"33063","postcode":"33000","city":"Bordeaux"}}]}"#,
        ))
        .mount(&geocode_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/indicateurs/dv3f/prix/annuel/"))
        .and(query_param("code", "33063"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"results":[{"annee":"2024","echelle":"communes","code":"33063",
               "nbtrans_cod111":200,"pxm2_median_cod111":4000.00,"pxm2_q25_cod111":3500.00,"pxm2_q75_cod111":4700.00}]}"#,
        ))
        .mount(&cerema_srv)
        .await;
    Mock::given(method("GET"))
        .and(path("/data/SERIES_BDM/010567060"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<DataSet><Obs TIME_PERIOD="2024-Q3" OBS_VALUE="100.0"/><Obs TIME_PERIOD="2025-Q4" OBS_VALUE="105.0"/></DataSet>"#,
        ))
        .mount(&insee_srv)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("GEOCODING_API_URL", geocode_srv.uri())
        .env("CEREMA_API_URL", cerema_srv.uri())
        .env("INSEE_API_URL", insee_srv.uri())
        .spawn()
        .await;
    let member = admin_member(&app).await;

    // ESTIMATED house without insee_code -> geocodes, values, re-indexes (+5%), writes balance.
    let mut est_acc = NewAccount::new(member, "Maison", AccountType::RealEstate);
    est_acc.is_manual = true;
    est_acc.current_balance = d("300000");
    let est_id = account(&app, est_acc).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, property_type, address, city, surface_area, valuation_mode) \
         VALUES ($1, $2, 300000, 'HOUSE', '10 Rue Test', 'Bordeaux', 100, 'ESTIMATED')",
    )
    .bind(est_id)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();

    // MANUAL house -> computes & stores valuation, leaves current_balance untouched.
    let mut man_acc = NewAccount::new(member, "Manuel", AccountType::RealEstate);
    man_acc.is_manual = true;
    man_acc.current_balance = d("250000");
    let man_id = account(&app, man_acc).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, property_type, insee_code, surface_area, valuation_mode) \
         VALUES ($1, $2, 250000, 'HOUSE', '33063', 100, 'MANUAL')",
    )
    .bind(man_id)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();

    // Uncovered area (Strasbourg 67482) with 0 balance -> returns UNSUPPORTED_AREA and seeds cost_basis floor.
    let mut alsace = NewAccount::new(member, "Strasbourg", AccountType::RealEstate);
    alsace.is_manual = true;
    alsace.current_balance = d("0");
    let alsace_id = account(&app, alsace).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, notary_fees, property_type, insee_code, surface_area, valuation_mode) \
         VALUES ($1, $2, 200000, 15000, 'HOUSE', '67482', 80, 'ESTIMATED')",
    )
    .bind(alsace_id)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();

    let est_resp = estimate(&app.state, est_id, member).await.unwrap();
    assert_eq!(est_resp.status, ValuationStatus::Ok);
    assert!(est_resp.applied_to_balance);
    assert_eq!(est_resp.estimated_value.unwrap().to_string(), "420000.00");
    assert_eq!(est_resp.reindex_ratio.unwrap().to_string(), "1.050000");

    let new_bal: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(est_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(new_bal.to_string(), "420000.00000000");

    let man_resp = estimate(&app.state, man_id, member).await.unwrap();
    assert_eq!(man_resp.status, ValuationStatus::Ok);
    assert!(!man_resp.applied_to_balance);
    let man_bal: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(man_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(man_bal.to_string(), "250000.00000000");

    let alsace_resp = estimate(&app.state, alsace_id, member).await.unwrap();
    assert_eq!(alsace_resp.status, ValuationStatus::UnsupportedArea);
    let floor_bal: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(alsace_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(floor_bal.to_string(), "215000.00000000");

    // Scheduled refresh handles all 3 independently and returns 2 OK (Maison + Manuel).
    assert_eq!(refresh_all_for_member(&app.state, member).await, 2);
}

#[tokio::test]
async fn estimate_handles_non_ascii_insee_code_without_panicking() {
    use picsou::wealth::real_estate::valuation::estimate;

    let cerema_srv = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&cerema_srv)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("CEREMA_API_URL", cerema_srv.uri())
        .spawn()
        .await;
    let member = admin_member(&app).await;
    let mut prop = NewAccount::new(member, "Bien", AccountType::RealEstate);
    prop.is_manual = true;
    prop.current_balance = d("200000");
    let prop_id = account(&app, prop).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, property_type, insee_code, surface_area, valuation_mode) \
         VALUES ($1, $2, 200000, 'HOUSE', '97é', 80, 'ESTIMATED')",
    )
    .bind(prop_id)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();

    let resp = estimate(&app.state, prop_id, member).await;
    assert!(
        resp.is_ok(),
        "non-ASCII INSEE code must not panic: {resp:?}"
    );
}

#[tokio::test]
async fn foreign_currency_linked_loan_is_converted_to_eur_in_real_estate_and_pyramid() {
    let yahoo = MockServer::start().await;
    // Seed FX rate: 1 USD = 0.80 EUR (so 100,000 USD mortgage = 80,000 EUR, 1,000 USD/mo = 800 EUR).
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.80},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.80]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let member = admin_member(&app).await;
    let admin = app.login_admin().await;

    let mut prop = NewAccount::new(member, "Appartement", AccountType::RealEstate);
    prop.is_manual = true;
    prop.currency = "USD".to_owned();
    prop.current_balance = d("250000"); // 250,000 USD * 0.80 = 200,000 EUR
    let prop_id = account(&app, prop).await.id;
    picsou::db::query(
        "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, rental_income, valuation_mode) \
         VALUES ($1, $2, 200000, 1500, 'MANUAL')",
    )
    .bind(prop_id)
    .bind(member)
    .execute(&app.state.db)
    .await
    .unwrap();

    let mut loan = NewAccount::new(member, "USD Mortgage", AccountType::Loan);
    loan.is_manual = true;
    loan.currency = "USD".to_owned();
    loan.current_balance = d("100000");
    let loan_id = account(&app, loan).await.id;

    picsou::db::query(
        "INSERT INTO debt (member_id, account_id, linked_account_id, borrowed_amount, lender_name, monthly_payment) \
         VALUES ($1, $2, $3, 100000, 'USD Bank', 1000)",
    )
    .bind(member)
    .bind(loan_id)
    .bind(prop_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    let summary = admin.get("/api/real-estate/summary").send().await.json();
    assert_eq!(summary["grossValue"].to_string(), "200000.00");
    assert_eq!(summary["costBasis"].to_string(), "160000.00");
    assert_eq!(summary["unrealizedGain"].to_string(), "40000.00");
    assert_eq!(summary["monthlyRentalIncome"].to_string(), "1200.00");
    assert_eq!(summary["outstandingDebt"].to_string(), "80000.00");
    assert_eq!(summary["netValue"].to_string(), "120000.00");
    assert_eq!(summary["loanToValue"].to_string(), "40.00");
    assert_eq!(
        summary["properties"][0]["loans"][0]["monthlyPayment"].to_string(),
        "800.00"
    );

    let pyramid = admin.get("/api/analysis/pyramid").send().await.json();
    assert_eq!(pyramid["score"]["loanToValue"].to_string(), "40.00");
}

type Point = (String, rust_decimal::Decimal, rust_decimal::Decimal, String);

/// The account's own points, oldest first: date, balance, invested amount, source. The days carried
/// back before it was added are tested in `accounts::purchase_history`.
async fn points(app: &TestApp, account: i64) -> Vec<Point> {
    picsou::db::query_as(
        "SELECT CAST(date AS TEXT), balance, invested_amount, CAST(source AS TEXT) \
         FROM balance_snapshot WHERE account_id = $1 AND carried_back = FALSE ORDER BY date",
    )
    .bind(account)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

fn derived(date: &str, value: &str) -> Point {
    (date.to_owned(), d(value), d(value), "DERIVED".to_owned())
}

async fn create(admin: &Client, body: serde_json::Value) -> i64 {
    let created = admin.post("/api/accounts").json(&body).send().await;
    assert_eq!(created.status, 201, "{}", created.text());
    created.json()["id"].as_i64().unwrap()
}

async fn put(admin: &Client, path: &str, body: serde_json::Value) {
    let saved = admin.put(path).json(&body).send().await;
    assert_eq!(saved.status, 200, "{}", saved.text());
}

/// Values a 100 m2 house in Bordeaux at 400,000; any other commune has no sales.
async fn app_with_cerema() -> (TestApp, MockServer) {
    let cerema = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/indicateurs/dv3f/prix/annuel/"))
        .and(query_param("code", "33063"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"results":[{"annee":"2026","echelle":"communes","code":"33063",
               "nbtrans_cod111":200,"pxm2_median_cod111":4000.00,"pxm2_q25_cod111":3500.00,"pxm2_q75_cod111":4700.00}]}"#,
        ))
        .mount(&cerema)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("CEREMA_API_URL", cerema.uri())
        .spawn()
        .await;
    (app, cerema)
}

/// Creates a property as the form does (account, then description), its commune already known.
async fn add_house(app: &TestApp, admin: &Client, balance: &str, mode: &str, insee: &str) -> i64 {
    let id = create(
        admin,
        json!({"name": "Maison", "type": "REAL_ESTATE", "currency": "EUR",
               "currentBalance": d(balance), "isManual": true}),
    )
    .await;
    put(
        admin,
        &format!("/api/accounts/{id}/real-estate"),
        json!({"purchasePrice": 300000, "notaryFees": 20000, "propertyType": "HOUSE",
               "surfaceArea": 100, "valuationMode": mode}),
    )
    .await;
    picsou::db::query("UPDATE real_estate_metadata SET insee_code = $2 WHERE account_id = $1")
        .bind(id)
        .bind(insee)
        .execute(&app.state.db)
        .await
        .unwrap();
    id
}

async fn estimate_now(admin: &Client, id: i64) -> serde_json::Value {
    let path = format!("/api/accounts/{id}/valuation/refresh");
    let response = admin.post(&path).send().await;
    assert_eq!(response.status, 200, "{}", response.text());
    response.json()
}

#[tokio::test]
async fn an_estimate_moves_the_derived_point_of_the_application_day_only() {
    let (app, _cerema) = app_with_cerema().await;
    // 23:30 UTC on the 15th is already the 16th in Paris, the default application zone.
    app.clock.set("2026-01-15T23:30:00Z".parse().unwrap());
    let admin = app.login_admin().await;
    let house = add_house(&app, &admin, "320000", "ESTIMATED", "33063").await;
    assert_eq!(points(&app, house).await, [derived("2026-01-16", "320000")]);
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2::date, 305000, 305000, $3, 'DERIVED')",
    )
    .bind(house)
    .bind("2026-01-15")
    .bind(app.state.clock.now())
    .execute(&app.state.db)
    .await
    .unwrap();

    assert_eq!(estimate_now(&admin, house).await["appliedToBalance"], true);
    let expected = [
        derived("2026-01-15", "305000"),
        derived("2026-01-16", "400000"),
    ];
    assert_eq!(points(&app, house).await, expected);

    // A day without a point is left to the daily job, which records the same figures.
    app.clock.set("2026-01-17T02:30:00Z".parse().unwrap());
    let admin = app.login_admin().await;
    estimate_now(&admin, house).await;
    assert_eq!(points(&app, house).await, expected);
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(
        points(&app, house).await[2],
        derived("2026-01-17", "400000")
    );
}

#[tokio::test]
async fn an_estimate_leaves_a_manual_point_and_a_locked_value_alone() {
    let (app, _cerema) = app_with_cerema().await;
    let admin = app.login_admin().await;
    let typed = add_house(&app, &admin, "320000", "ESTIMATED", "33063").await;
    picsou::db::query("UPDATE balance_snapshot SET source = 'MANUAL' WHERE account_id = $1")
        .bind(typed)
        .execute(&app.state.db)
        .await
        .unwrap();
    let before = points(&app, typed).await;
    assert_eq!(before[0].3, "MANUAL");
    assert_eq!(estimate_now(&admin, typed).await["appliedToBalance"], true);
    assert_eq!(points(&app, typed).await, before);

    let locked = add_house(&app, &admin, "320000", "MANUAL", "33063").await;
    assert_eq!(
        estimate_now(&admin, locked).await["appliedToBalance"],
        false
    );
    assert_eq!(
        points(&app, locked).await,
        [derived("2026-01-15", "320000")]
    );
}

#[tokio::test]
async fn lifting_a_property_from_zero_to_its_cost_moves_the_days_point() {
    let (app, _cerema) = app_with_cerema().await;
    let admin = app.login_admin().await;
    // The daily job recorded an undescribed property at zero before the form gave its price.
    let house = create(
        &admin,
        json!({"name": "Maison", "type": "REAL_ESTATE", "currency": "EUR", "isManual": true}),
    )
    .await;
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    assert_eq!(points(&app, house).await, [derived("2026-01-15", "0")]);
    let form = format!("/api/accounts/{house}/real-estate");
    let price = json!({"purchasePrice": 300000, "notaryFees": 20000, "propertyType": "LAND"});
    put(&admin, &form, price).await;
    let cost = [derived("2026-01-15", "320000")];
    assert_eq!(points(&app, house).await, cost);
    // A price corrected later does not move the balance, nor the point.
    put(&admin, &form, json!({"purchasePrice": 280000})).await;
    assert_eq!(points(&app, house).await, cost);

    // The same lift, made by an estimate that finds nothing; SQLite may store the zero scaled.
    for sql in [
        "UPDATE account SET current_balance = '0.00000000' WHERE id = $1",
        "UPDATE balance_snapshot SET balance = 0, invested_amount = 0 WHERE account_id = $1",
    ] {
        picsou::db::query(sql)
            .bind(house)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    assert_eq!(estimate_now(&admin, house).await["status"], "NOT_ESTIMABLE");
    assert_eq!(points(&app, house).await, [derived("2026-01-15", "280000")]);
}

#[tokio::test]
async fn a_loans_schedule_moves_the_days_point_to_what_is_left() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(
        &admin,
        json!({"name": "Prêt", "type": "LOAN", "currency": "EUR",
               "currentBalance": 120000, "isManual": true}),
    )
    .await;
    let form = format!("/api/accounts/{loan}/debt");
    let terms = json!({"borrowedAmount": 120000, "interestRate": 0, "monthlyPayment": 1000,
                       "startDate": "2025-01-15", "endDate": "2035-01-15"});
    put(&admin, &form, json!({"borrowedAmount": 120000})).await;
    assert_eq!(points(&app, loan).await, [derived("2026-01-15", "120000")]);
    put(&admin, &form, terms.clone()).await;
    let after = points(&app, loan).await;
    assert_eq!(after.len(), 1);
    assert_eq!((after[0].1, after[0].2), (d("108000"), d("120000")));

    // The daily job writes the same figures the next day.
    app.clock.set("2026-01-16T10:00:00Z".parse().unwrap());
    let admin = app.login_admin().await;
    picsou::jobs::scheduler::daily_snapshots(&app.state)
        .await
        .unwrap();
    let next = &points(&app, loan).await[1];
    assert_eq!((next.1, next.2), (after[0].1, after[0].2));

    // A synced loan's point is the bank's own figure: the form leaves it alone.
    picsou::db::query("UPDATE account SET is_manual = false WHERE id = $1")
        .bind(loan)
        .execute(&app.state.db)
        .await
        .unwrap();
    let before = points(&app, loan).await;
    let mut shorter = terms;
    shorter["startDate"] = json!("2024-01-15");
    put(&admin, &form, shorter).await;
    assert_eq!(points(&app, loan).await, before);
}

#[tokio::test]
async fn a_loan_that_outgrows_a_balance_is_saved_and_keeps_the_days_point() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let loan = create(
        &admin,
        json!({"name": "Prêt", "type": "LOAN", "currency": "EUR",
               "currentBalance": 1000, "isManual": true}),
    )
    .await;
    // 100 % a year and nothing repaid for 24 years.
    let terms = json!({"borrowedAmount": 200000, "interestRate": 1, "monthlyPayment": 0,
                       "startDate": "2002-01-15", "endDate": "2027-01-15"});
    put(&admin, &format!("/api/accounts/{loan}/debt"), terms).await;
    assert_eq!(points(&app, loan).await, [derived("2026-01-15", "1000")]);
}

#[tokio::test]
async fn an_estimate_that_ends_after_the_value_was_locked_is_not_applied() {
    let cerema = MockServer::start().await;
    let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_string(
        r#"{"count":1,"results":[{"annee":"2026","echelle":"communes","code":"33063",
           "nbtrans_cod111":200,"pxm2_median_cod111":4000.00}]}"#,
    ));
    Mock::given(method("GET"))
        .respond_with(slow)
        .mount(&cerema)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("CEREMA_API_URL", cerema.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let house = add_house(&app, &admin, "320000", "ESTIMATED", "33063").await;
    let lock = async {
        asked.notified().await;
        for sql in [
            "UPDATE real_estate_metadata SET valuation_mode = 'MANUAL' WHERE account_id = $1",
            "UPDATE account SET current_balance = 350000 WHERE id = $1",
            "UPDATE balance_snapshot SET balance = 350000, invested_amount = 350000 WHERE account_id = $1",
        ] {
            picsou::db::query(sql)
                .bind(house)
                .execute(&app.state.db)
                .await
                .unwrap();
        }
    };
    let (estimate, ()) = tokio::join!(estimate_now(&admin, house), lock);
    assert_eq!(estimate["status"], "OK");
    assert_eq!(estimate["appliedToBalance"], false);
    assert_eq!(estimate["mode"], "MANUAL");
    assert_eq!(points(&app, house).await, [derived("2026-01-15", "350000")]);
    let balance: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(house)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balance, d("350000"));
}

/// A manual account in francs whose day already has a point at 1 EUR.
async fn in_francs(app: &TestApp, kind: AccountType, balance: &str) -> i64 {
    let mut draft = NewAccount::new(admin_member(app).await, "Francs", kind);
    draft.is_manual = true;
    draft.currency = "CHF".to_owned();
    draft.current_balance = d(balance);
    let id = account(app, draft).await.id;
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2::date, 1, 1, $3, 'DERIVED')",
    )
    .bind(id)
    .bind("2026-01-15")
    .bind(app.state.clock.now())
    .execute(&app.state.db)
    .await
    .unwrap();
    id
}

/// The form each kind of account is saved with, and the request that moves its value.
fn form(kind: AccountType, id: i64) -> (String, serde_json::Value) {
    match kind {
        AccountType::Loan => (
            format!("/api/accounts/{id}/debt"),
            json!({"borrowedAmount": 120000, "interestRate": 0, "monthlyPayment": 1000,
                   "startDate": "2025-01-15", "endDate": "2035-01-15"}),
        ),
        _ => (
            format!("/api/accounts/{id}/real-estate"),
            json!({"purchasePrice": 200000, "propertyType": "LAND"}),
        ),
    }
}

#[tokio::test]
async fn a_foreign_currency_point_is_converted_without_holding_the_writer() {
    for (kind, typed, value, invested) in [
        (AccountType::Loan, "120000", "97200", "108000"),
        (AccountType::RealEstate, "0", "180000", "180000"),
    ] {
        let yahoo = MockServer::start().await;
        let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.9]}]}
            }], "error": null}
        })));
        Mock::given(method("GET"))
            .and(path("/v8/finance/chart/CHFEUR=X"))
            .respond_with(slow)
            .mount(&yahoo)
            .await;
        let app = TestApp::builder()
            .with_admin()
            .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
            .spawn()
            .await;
        let admin = app.login_admin().await;
        let id = in_francs(&app, kind, typed).await;
        let (path, body) = form(kind, id);
        stays_writable_while(&app.state.db, &asked, put(&admin, &path, body)).await;
        let after = points(&app, id).await;
        assert_eq!((after[0].1, after[0].2), (d(value), d(invested)));
    }
}

#[tokio::test]
async fn without_a_rate_the_days_point_is_kept_rather_than_left_unconverted() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    for (kind, typed) in [
        (AccountType::Loan, "120000"),
        (AccountType::RealEstate, "0"),
    ] {
        let id = in_francs(&app, kind, typed).await;
        let (path, body) = form(kind, id);
        put(&admin, &path, body).await;
        assert_eq!(points(&app, id).await, [derived("2026-01-15", "1")]);
    }
}

#[tokio::test]
async fn a_failed_estimate_keeps_a_value_typed_while_it_ran() {
    let cerema = MockServer::start().await;
    let (slow, asked) =
        Slow::answering(ResponseTemplate::new(200).set_body_string(r#"{"count":0,"results":[]}"#));
    Mock::given(method("GET"))
        .respond_with(slow)
        .mount(&cerema)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("CEREMA_API_URL", cerema.uri())
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let house = add_house(&app, &admin, "320000", "ESTIMATED", "33063").await;
    let set_balance = async |value: &str| {
        picsou::db::query("UPDATE account SET current_balance = $2 WHERE id = $1")
            .bind(house)
            .bind(d(value))
            .execute(&app.state.db)
            .await
            .unwrap();
    };
    set_balance("0").await;
    let typed = async {
        asked.notified().await;
        set_balance("350000").await;
    };
    let (estimate, ()) = tokio::join!(estimate_now(&admin, house), typed);
    assert_eq!(estimate["status"], "NO_COMPARABLE_DATA");
    let balance: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT current_balance FROM account WHERE id = $1")
            .bind(house)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(balance, d("350000"));
}

#[tokio::test]
async fn an_estimate_converts_the_point_without_holding_the_writer() {
    let cerema = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"count":1,"results":[{"annee":"2026","echelle":"communes","code":"33063",
               "nbtrans_cod111":200,"pxm2_median_cod111":4000.00}]}"#,
        ))
        .mount(&cerema)
        .await;
    // Applied (400,000 CHF), then lifted to the cost basis (200,000 CHF) by a failed one.
    for (kind, balance, value) in [("HOUSE", "320000", "360000"), ("LAND", "0", "180000")] {
        let yahoo = MockServer::start().await;
        let (slow, asked) = Slow::answering(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.9]}]}
            }], "error": null}
        })));
        Mock::given(method("GET"))
            .and(path("/v8/finance/chart/CHFEUR=X"))
            .respond_with(slow)
            .mount(&yahoo)
            .await;
        let app = TestApp::builder()
            .with_admin()
            .env("CEREMA_API_URL", cerema.uri())
            .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
            .spawn()
            .await;
        let admin = app.login_admin().await;
        let id = in_francs(&app, AccountType::RealEstate, balance).await;
        picsou::db::query(
            "INSERT INTO real_estate_metadata (account_id, member_id, purchase_price, property_type, insee_code, surface_area, valuation_mode) \
             VALUES ($1, $2, 200000, $3, '33063', 100, 'ESTIMATED')",
        )
        .bind(id)
        .bind(admin_member(&app).await)
        .bind(kind)
        .execute(&app.state.db)
        .await
        .unwrap();
        stays_writable_while(&app.state.db, &asked, estimate_now(&admin, id)).await;
        assert_eq!(points(&app, id).await, [derived("2026-01-15", value)]);
    }
}
