//! The holdings read model and edits, classification overrides and stored instrument logos.

use picsou::testing::TestApp;
use serde_json::json;

use super::analysis_support::{
    Acct, account, get_json, holding, num, price, share, signed_in, simple, sql,
};

#[tokio::test]
async fn another_members_holdings_are_a_404_and_a_co_owner_too_as_in_java() {
    let app = TestApp::with_admin().await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSX", "1", Some("10")).await;

    for client in [&bob_client] {
        assert_eq!(
            client
                .get(&format!("/api/accounts/{pea}/holdings"))
                .send()
                .await
                .status,
            404
        );
        let put = client
            .put(&format!("/api/accounts/{pea}/holdings/PSX"))
            .json(&json!({"quantity": 2}))
            .send()
            .await;
        assert_eq!(put.status, 404);
        assert_eq!(
            client
                .delete(&format!("/api/accounts/{pea}/holdings/PSX"))
                .send()
                .await
                .status,
            404
        );
    }
    // getHoldings is owner-scoped in Java: a co-owner reads the account elsewhere, not here.
    share(&app, pea, alice, "50").await;
    share(&app, pea, bob, "50").await;
    assert_eq!(
        bob_client
            .get(&format!("/api/accounts/{pea}/holdings"))
            .send()
            .await
            .status,
        404
    );
    assert_eq!(
        get_json(&alice_client, &format!("/api/accounts/{pea}/holdings")).await[0]["ticker"],
        "PSX"
    );
}

#[tokio::test]
async fn a_recorded_price_values_the_line_and_marks_it_stale() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSB", "5.00000000", Some("150.00000000")).await;
    holding(&app, pea, "PSA", "3.00000000", Some("10.00000000")).await;
    holding(&app, pea, "PSZ", "0.00000000", Some("0.00000000")).await;
    price(&app, "PSB", "180.00000000").await;

    let lines = get_json(&client, &format!("/api/accounts/{pea}/holdings")).await;
    // Equal (null) stored prices come out in ticker order, as the (account, ticker) index does.
    let tickers: Vec<&str> = lines
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["ticker"].as_str().unwrap())
        .collect();
    assert_eq!(tickers, ["PSA", "PSB", "PSZ"]);
    let priced = &lines[1];
    assert_eq!(num(&priced["currentValueEur"]), "900.0000000000000000");
    assert_eq!(num(&priced["costBasisEur"]), "750.0000000000000000");
    assert_eq!(num(&priced["pnlEur"]), "150.0000000000000000");
    assert_eq!(num(&priced["pnlPercent"]), "20.0000");
    assert_eq!(priced["priceAsOf"], "2026-01-14");
    assert_eq!(priced["priceStale"], true);
    // No price of any age: the value stays unknown rather than guessed.
    let unpriced = &lines[0];
    assert!(unpriced.get("currentValueEur").is_none());
    assert!(unpriced.get("pnlPercent").is_none());
    assert_eq!(unpriced["priceStale"], false);
    // A zero keeps the column's scale, as BigDecimal.toString writes it.
    let raw = client
        .get(&format!("/api/accounts/{pea}/holdings"))
        .send()
        .await
        .text();
    assert!(
        raw.contains(r#""ticker":"PSZ","name":"PSZ name","quantity":0E-8"#),
        "{raw}"
    );
}

#[tokio::test]
async fn a_short_positions_percentage_keeps_the_sign_of_its_pnl() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    holding(&app, cto, "PSS", "-10", Some("100")).await;
    price(&app, "PSS", "80").await;
    let line = &get_json(&client, &format!("/api/accounts/{cto}/holdings")).await[0];
    assert_eq!(num(&line["pnlEur"]), "200.0000000000000000");
    assert_eq!(num(&line["pnlPercent"]), "20.0000");
}

#[tokio::test]
async fn a_stored_mark_gives_a_versioned_url_and_is_served_with_an_etag() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PS W", "1", None).await;
    picsou::db::query(
        "INSERT INTO instrument_logo (ticker, status, image, content_type, image_dark, content_type_dark, \
         attempted_at, fetched_at) VALUES ('PS W', 'STORED', $1, 'image/png', $2, 'image/svg+xml', \
         '2024-05-01T10:00:00Z', '2024-05-01T10:00:00Z')",
    )
    .bind(&[1u8, 2][..])
    .bind(&[3u8, 4][..])
    .execute(&app.state.db)
    .await
    .unwrap();
    let line = &get_json(&client, &format!("/api/accounts/{pea}/holdings")).await[0];
    assert_eq!(line["logoUrl"], "/api/instrument-logos/PS%20W?v=1714557600");
    assert_eq!(
        line["logoUrlDark"],
        "/api/instrument-logos/PS%20W?v=1714557600&variant=dark"
    );

    let light = client.get("/api/instrument-logos/ps%20w").send().await;
    assert_eq!(light.status, 200);
    assert_eq!(light.body, [1, 2]);
    assert_eq!(light.header("content-type"), Some("image/png"));
    assert_eq!(
        light.header("cache-control"),
        Some("max-age=2592000, private")
    );
    assert_eq!(light.header("etag"), Some("\"1714557600-light\""));
    let dark = client
        .get("/api/instrument-logos/PS%20W?variant=dark")
        .send()
        .await;
    assert_eq!(dark.body, [3, 4]);
    assert_eq!(dark.header("etag"), Some("\"1714557600-dark\""));

    let revalidated = client
        .get("/api/instrument-logos/PS%20W")
        .header("If-None-Match", "W/\"1714557600-light\"")
        .send()
        .await;
    assert_eq!(revalidated.status, 304);
    assert!(revalidated.body.is_empty());
    assert_eq!(
        client.get("/api/instrument-logos/NONE").send().await.status,
        404
    );
    assert_eq!(
        app.client()
            .get("/api/instrument-logos/PS%20W")
            .send()
            .await
            .status,
        401
    );
}

#[tokio::test]
async fn a_dark_request_falls_back_to_the_light_mark() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    picsou::db::query(
        "INSERT INTO instrument_logo (ticker, status, image, content_type, attempted_at, fetched_at) \
         VALUES ('PSL', 'STORED', $1, 'image/png', now(), '2024-05-01T10:00:00Z')",
    )
    .bind(&[9u8][..])
    .execute(&app.state.db)
    .await
    .unwrap();
    let served = client
        .get("/api/instrument-logos/PSL?variant=dark")
        .send()
        .await;
    assert_eq!(served.body, [9]);
    assert_eq!(served.header("etag"), Some("\"1714557600-light\""));
}

#[tokio::test]
async fn an_edit_on_a_manual_account_sets_quantity_and_buy_in_and_drops_the_providers_pnl() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSE", "5", Some("10")).await;
    sql(
        &app,
        "UPDATE account_holding SET provider_value_eur = 70, provider_pnl_eur = 20",
    )
    .await;

    let response = client
        .put(&format!("/api/accounts/{pea}/holdings/PSE"))
        .json(&json!({"quantity": 6, "averageBuyIn": 12.5}))
        .send()
        .await;
    assert_eq!(response.status, 200, "{}", response.text());
    let line = response.json();
    // The request's own scale, as Java answers with the entity it set.
    assert_eq!(num(&line["quantity"]), "6");
    assert_eq!(num(&line["averageBuyIn"]), "12.5");
    assert!(
        line.get("currentValueEur").is_none(),
        "the provider's value went with its P&L"
    );
    let (value, pnl): (Option<rust_decimal::Decimal>, Option<rust_decimal::Decimal>) =
        picsou::db::query_as("SELECT provider_value_eur, provider_pnl_eur FROM account_holding")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!((value, pnl), (None, None));
}

#[tokio::test]
async fn a_synced_account_keeps_the_quantity_its_provider_reported() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let wallet = account(
        &app,
        Acct {
            manual: false,
            ..Acct::new(alice, "CRYPTO", "0")
        },
    )
    .await;
    holding(&app, wallet, "PSC", "2.00000000", None).await;
    let line = client
        .put(&format!("/api/accounts/{wallet}/holdings/PSC"))
        .json(&json!({"quantity": 99, "averageBuyIn": 3}))
        .send()
        .await
        .json();
    assert_eq!(num(&line["quantity"]), "2.00000000");
    assert_eq!(num(&line["averageBuyIn"]), "3");
}

#[tokio::test]
async fn an_edit_on_a_never_market_priced_account_keeps_the_provider_value() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;

    for (provider, ticker) in [
        ("Crédit Mutuel Épargne Salariale", "CMES-1613"),
        ("Natixis Interépargne", "NATIXIS-1613"),
    ] {
        let pee = account(
            &app,
            Acct {
                manual: false,
                ..Acct::new(alice, "EMPLOYEE_SAVINGS", "1200")
            },
        )
        .await;
        sql(
            &app,
            &format!("UPDATE account SET provider = '{provider}' WHERE id = {pee}"),
        )
        .await;
        holding(&app, pee, ticker, "10.00000000", Some("100.00000000")).await;
        sql(
            &app,
            &format!(
                "UPDATE account_holding SET provider_value_eur = 1200, provider_pnl_eur = 200 \
                 WHERE account_id = {pee} AND ticker = '{ticker}'"
            ),
        )
        .await;

        let response = client
            .put(&format!("/api/accounts/{pee}/holdings/{ticker}"))
            .json(&json!({"quantity": 99, "averageBuyIn": 90}))
            .send()
            .await;
        assert_eq!(response.status, 200, "{provider}: {}", response.text());
        let line = response.json();
        assert_eq!(num(&line["quantity"]), "10.00000000", "{provider}");
        assert_eq!(num(&line["averageBuyIn"]), "90", "{provider}");
        assert_eq!(num(&line["currentValueEur"]), "1200.00000000", "{provider}");
        assert_eq!(num(&line["costBasisEur"]), "900.00000000", "{provider}");
        assert_eq!(num(&line["pnlEur"]), "300.00000000", "{provider}");

        let (value, pnl): (Option<rust_decimal::Decimal>, Option<rust_decimal::Decimal>) =
            picsou::db::query_as(
                "SELECT provider_value_eur, provider_pnl_eur FROM account_holding \
                 WHERE account_id = $1 AND ticker = $2",
            )
            .bind(pee)
            .bind(ticker)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        assert_eq!(value, Some(rust_decimal::Decimal::from(1200)), "{provider}");
        assert_eq!(pnl, None, "{provider}");
    }
}

#[tokio::test]
async fn an_edit_needs_a_quantity_and_an_existing_line() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSE", "5", None).await;
    let missing = client
        .put(&format!("/api/accounts/{pea}/holdings/PSE"))
        .json(&json!({"averageBuyIn": 1}))
        .send()
        .await;
    assert_eq!(missing.status, 422);
    assert_eq!(missing.json()["errors"]["quantity"], "must not be null");
    // The ticker is matched exactly, as the repository does.
    let other = client
        .put(&format!("/api/accounts/{pea}/holdings/pse"))
        .json(&json!({"quantity": 1}))
        .send()
        .await;
    assert_eq!(other.status, 404);
    assert_eq!(other.json()["detail"], "Holding not found");
}

#[tokio::test]
async fn deleting_a_line_answers_204_then_404() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSD", "1", None).await;
    let path = format!("/api/accounts/{pea}/holdings/PSD");
    assert_eq!(client.delete(&path).send().await.status, 204);
    assert_eq!(client.delete(&path).send().await.status, 404);
    assert_eq!(
        get_json(&client, &format!("/api/accounts/{pea}/holdings")).await,
        json!([])
    );
}

#[tokio::test]
async fn an_override_is_stored_uppercased_and_clearing_every_field_drops_it() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let path = format!("/api/accounts/{pea}/holdings/gold/classification");
    let saved = client
        .put(&path)
        .json(&json!({"wealthTier": "ALTERNATIVE"}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(
        saved.json(),
        json!({"ticker": "GOLD", "wealthTier": "ALTERNATIVE"})
    );
    let stored: String = picsou::db::query_scalar("SELECT ticker FROM holding_classification")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(stored, "GOLD");

    let cleared = client
        .put(&path)
        .json(&json!({"wealthTier": null, "sectorKey": null, "countryKey": null}))
        .send()
        .await;
    assert_eq!(cleared.json(), json!({"ticker": "GOLD"}));
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM holding_classification")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn the_view_keeps_the_override_and_the_providers_guess_apart() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    sql(
        &app,
        "INSERT INTO security_profile (ticker, asset_type, sector_key, country_key, status) VALUES \
         ('PSA', 'STOCK', 'technology', 'US', 'OK'), ('PSN', 'UNKNOWN', NULL, NULL, 'NEVER_FETCHED')",
    )
    .await;
    client
        .put(&format!("/api/accounts/{pea}/holdings/PSA/classification"))
        .json(&json!({"sectorKey": "energy"}))
        .send()
        .await;
    let view = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/psa/classification"),
    )
    .await;
    assert_eq!(
        view,
        json!({"ticker": "PSA", "sectorKey": "energy", "inferredSectorKey": "technology",
               "inferredCountryKey": "US", "profileLooked": true})
    );
    // A row a sync seeded from an ISIN is not a lookup.
    let seeded = get_json(
        &client,
        &format!("/api/accounts/{pea}/holdings/PSN/classification"),
    )
    .await;
    assert_eq!(seeded, json!({"ticker": "PSN", "profileLooked": false}));
}

#[tokio::test]
async fn a_co_owner_reads_the_classification_but_cannot_rewrite_it() {
    let app = TestApp::with_admin().await;
    let (alice, _) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let (_, carol_client) = signed_in(&app, "carol").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    share(&app, pea, alice, "60").await;
    share(&app, pea, bob, "40").await;
    let path = format!("/api/accounts/{pea}/holdings/PSX/classification");
    assert_eq!(bob_client.get(&path).send().await.status, 200);
    let write = bob_client
        .put(&path)
        .json(&json!({"wealthTier": "EQUITY"}))
        .send()
        .await;
    assert_eq!(write.status, 403);
    assert_eq!(
        write.json()["detail"],
        "Only the owning member can modify this account"
    );
    assert_eq!(carol_client.get(&path).send().await.status, 404);
    assert_eq!(
        carol_client.put(&path).json(&json!({})).send().await.status,
        404
    );
}

#[tokio::test]
async fn a_malformed_override_is_rejected() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let path = format!("/api/accounts/{pea}/holdings/PSX/classification");
    let invalid = client
        .put(&path)
        .json(&json!({"countryKey": "fr", "sectorKey": "x".repeat(41)}))
        .send()
        .await;
    assert_eq!(invalid.status, 422);
    let errors = &invalid.json()["errors"];
    assert_eq!(
        errors["countryKey"],
        "must be an ISO 3166-1 alpha-2 country code"
    );
    assert_eq!(errors["sectorKey"], "size must be between 0 and 40");
    let bogus = client
        .put(&path)
        .json(&json!({"wealthTier": "BOGUS"}))
        .send()
        .await;
    assert_eq!(bogus.status, 400);
}

#[tokio::test]
async fn an_override_with_surrounding_spaces_updates_reads_and_clears_without_duplicating() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let path = format!("/api/accounts/{pea}/holdings/%20gold%20/classification");

    let first = client
        .put(&path)
        .json(&json!({"wealthTier": "ALTERNATIVE"}))
        .send()
        .await;
    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(
        first.json(),
        json!({"ticker": "GOLD", "wealthTier": "ALTERNATIVE"})
    );

    let second = client
        .put(&path)
        .json(&json!({"wealthTier": "EQUITY"}))
        .send()
        .await;
    assert_eq!(second.status, 200, "{}", second.text());
    assert_eq!(
        second.json(),
        json!({"ticker": "GOLD", "wealthTier": "EQUITY"})
    );

    let view = get_json(&client, &path).await;
    assert_eq!(
        view,
        json!({"ticker": "GOLD", "wealthTier": "EQUITY", "profileLooked": false})
    );

    let cleared = client.put(&path).json(&json!({})).send().await;
    assert_eq!(cleared.status, 200, "{}", cleared.text());
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM holding_classification")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn holding_update_overflowing_cost_basis_returns_validation_error() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSX", "1", Some("10")).await;

    let body: serde_json::Value =
        serde_json::from_str(r#"{"quantity": 79228162514264337593543950335, "averageBuyIn": 2}"#)
            .unwrap();
    let resp = client
        .put(&format!("/api/accounts/{pea}/holdings/PSX"))
        .json(&body)
        .send()
        .await;
    assert_eq!(resp.status, 422, "{}", resp.text());
    assert!(resp.json()["errors"]["averageBuyIn"].is_string());
}

#[tokio::test]
async fn a_line_with_an_isin_reads_its_justetf_price_not_the_one_recorded_for_its_ticker() {
    let justetf = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::method("GET"))
        .and(wiremock::matchers::path("/api/etfs/LU1829219390/quote"))
        .respond_with(wiremock::ResponseTemplate::new(200).set_body_raw(
            r#"{"latestQuote":{"raw":4.41,"localized":"4.41"},"latestQuoteDate":"2026-01-14"}"#,
            "application/json",
        ))
        .mount(&justetf)
        .await;
    let app = TestApp::builder()
        .env("JUSTETF_BASE_URL", justetf.uri())
        .with_admin()
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "MULYF", "80.00000000", Some("4.00000000")).await;
    sql(
        &app,
        &format!("UPDATE account_holding SET isin = 'LU1829219390' WHERE account_id = {pea}"),
    )
    .await;
    // The US grey-market line kept the pre-split price (#683).
    price(&app, "MULYF", "376.28000000").await;

    let lines = get_json(&client, &format!("/api/accounts/{pea}/holdings")).await;

    assert_eq!(num(&lines[0]["currentValueEur"]), "352.8000000000");
    assert_eq!(lines[0]["priceAsOf"], "2026-01-14");
    assert_eq!(lines[0]["priceStale"], false);
}

#[tokio::test]
async fn a_price_alias_is_stored_uppercased_and_a_blank_target_clears_it() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let path = format!("/api/accounts/{pea}/holdings/fr0000000001/price-alias");
    assert_eq!(
        get_json(&client, &path).await,
        json!({"ticker": "FR0000000001", "editable": true})
    );
    let saved = client
        .put(&path)
        .json(&json!({"target": " fr0000000002 "}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(
        saved.json(),
        json!({"ticker": "FR0000000001", "target": "FR0000000002", "editable": true})
    );
    assert_eq!(
        get_json(&client, &path).await,
        json!({"ticker": "FR0000000001", "target": "FR0000000002", "editable": true})
    );
    let cleared = client.put(&path).json(&json!({"target": " "})).send().await;
    assert_eq!(
        cleared.json(),
        json!({"ticker": "FR0000000001", "editable": true})
    );
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM price_alias")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn a_line_cannot_follow_itself_nor_a_malformed_instrument() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let path = format!("/api/accounts/{pea}/holdings/AI.PA/price-alias");
    let itself = client
        .put(&path)
        .json(&json!({"target": "ai.pa"}))
        .send()
        .await;
    assert_eq!(itself.status, 400);
    for target in ["not an instrument", "X123456789012345678901234567890"] {
        let refused = client
            .put(&path)
            .json(&json!({ "target": target }))
            .send()
            .await;
        assert_eq!(refused.status, 422, "{target}");
    }
}

#[tokio::test]
async fn a_co_owner_reads_the_owners_price_alias_but_cannot_set_it() {
    let app = TestApp::with_admin().await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let (_, carol_client) = signed_in(&app, "carol").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    share(&app, pea, alice, "60").await;
    share(&app, pea, bob, "40").await;
    holding(&app, pea, "PSX", "1", None).await;
    let path = format!("/api/accounts/{pea}/holdings/PSX/price-alias");
    let saved = alice_client
        .put(&path)
        .json(&json!({"target": "PSY"}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    // Bob sees the alias that values the account, the owner's, and that he cannot change it.
    assert_eq!(
        get_json(&bob_client, &path).await,
        json!({"ticker": "PSX", "target": "PSY", "editable": false})
    );
    let write = bob_client
        .put(&path)
        .json(&json!({"target": "PSZ"}))
        .send()
        .await;
    assert_eq!(write.status, 403);
    assert_eq!(carol_client.get(&path).send().await.status, 404);
}

#[tokio::test]
async fn a_co_owner_cannot_read_an_alias_of_a_line_the_shared_account_does_not_hold() {
    // Aliases are member-wide: through a shared account, Bob must not probe Alice's aliases of
    // lines held on her unshared accounts.
    let app = TestApp::with_admin().await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let shared = simple(&app, alice, "PEA", "0").await;
    share(&app, shared, alice, "60").await;
    share(&app, shared, bob, "40").await;
    let private = simple(&app, alice, "PEA", "0").await;
    let saved = alice_client
        .put(&format!(
            "/api/accounts/{private}/holdings/SECRET/price-alias"
        ))
        .json(&json!({"target": "PSY"}))
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    let probe = bob_client
        .get(&format!(
            "/api/accounts/{shared}/holdings/SECRET/price-alias"
        ))
        .send()
        .await;
    assert_eq!(probe.status, 404);
}

#[tokio::test]
async fn a_blank_or_too_long_line_ticker_and_a_chain_of_aliases_are_refused() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let blank = client
        .put(&format!("/api/accounts/{pea}/holdings/%20/price-alias"))
        .json(&json!({"target": "PSY"}))
        .send()
        .await;
    assert_eq!(blank.status, 400);
    let long = "L".repeat(101);
    let too_long = client
        .put(&format!("/api/accounts/{pea}/holdings/{long}/price-alias"))
        .json(&json!({"target": "PSY"}))
        .send()
        .await;
    assert_eq!(too_long.status, 400);
    // A line ticker as long as a holding's (100) is accepted.
    let wide = "W".repeat(100);
    let accepted = client
        .put(&format!("/api/accounts/{pea}/holdings/{wide}/price-alias"))
        .json(&json!({"target": "PSY"}))
        .send()
        .await;
    assert_eq!(accepted.status, 200, "{}", accepted.text());
    // One hop only: following a line that follows another price, or being followed while
    // following, is refused.
    let first = client
        .put(&format!("/api/accounts/{pea}/holdings/PSA/price-alias"))
        .json(&json!({"target": "PSB"}))
        .send()
        .await;
    assert_eq!(first.status, 200);
    for (line, target) in [("PSC", "PSA"), ("PSB", "PSD")] {
        let chained = client
            .put(&format!("/api/accounts/{pea}/holdings/{line}/price-alias"))
            .json(&json!({ "target": target }))
            .send()
            .await;
        assert_eq!(chained.status, 400, "{line} -> {target}");
    }
}

#[tokio::test]
async fn batch_holdings_matches_single_endpoint_across_equity_crypto_and_never_market_priced() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let crypto = simple(&app, alice, "CRYPTO", "0").await;
    let natixis = simple(&app, alice, "EMPLOYEE_SAVINGS", "0").await;
    sql(
        &app,
        &format!(
            "UPDATE account SET provider = 'Natixis Interépargne', is_manual = false WHERE id = {natixis}"
        ),
    )
    .await;
    let empty_cto = simple(&app, alice, "COMPTE_TITRES", "0").await;

    // Share ticker "REG" between equity and crypto; record an equity price and a provider value on
    // the crypto line so we verify crypto_only isolation (no equity price leaks onto crypto).
    holding(&app, pea, "REG", "2.00000000", Some("50.00000000")).await;
    holding(&app, pea, "PSB", "5.00000000", Some("100.00000000")).await;
    holding(&app, crypto, "REG", "10.00000000", Some("1.00000000")).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET provider_value_eur = 10.00000000, current_price = 1.00000000 \
             WHERE account_id = {crypto} AND ticker = 'REG'"
        ),
    )
    .await;
    holding(&app, natixis, "PSB", "3.00000000", Some("90.00000000")).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET provider_value_eur = 300.00000000 \
             WHERE account_id = {natixis} AND ticker = 'PSB'"
        ),
    )
    .await;
    price(&app, "REG", "60.00000000").await;
    price(&app, "PSB", "180.00000000").await;

    // Duplicate account id in query string is deduplicated cleanly.
    let batch = get_json(
        &client,
        &format!("/api/accounts/holdings?accountIds={pea},{crypto},{natixis},{empty_cto},{pea}"),
    )
    .await;
    let map = batch.as_object().expect("batch response object");
    assert_eq!(map.len(), 4);

    for id in [pea, crypto, natixis, empty_cto] {
        let single = get_json(&client, &format!("/api/accounts/{id}/holdings")).await;
        assert_eq!(
            batch[id.to_string()],
            single,
            "batch mismatch for account {id}"
        );
    }
    assert_eq!(batch[empty_cto.to_string()], json!([]));
    // Crypto REG stays on provider value (10), never valued at the equity REG price (600).
    assert_eq!(
        num(&batch[crypto.to_string()][0]["currentValueEur"]),
        "10.00000000"
    );
    // Natixis (never-market-priced) stays on provider value (300), never PSB market price (540).
    assert_eq!(
        num(&batch[natixis.to_string()][0]["currentValueEur"]),
        "300.00000000"
    );
}

#[tokio::test]
async fn batch_holdings_enforces_owner_only_404_and_query_validation() {
    let app = TestApp::with_admin().await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let alice_pea = simple(&app, alice, "PEA", "0").await;
    let bob_pea = simple(&app, bob, "PEA", "0").await;
    holding(&app, alice_pea, "PSX", "1", Some("10")).await;
    holding(&app, bob_pea, "PSY", "1", Some("20")).await;

    // Missing or invalid accountIds -> 400.
    assert_eq!(
        alice_client
            .get("/api/accounts/holdings")
            .send()
            .await
            .status,
        400
    );
    assert_eq!(
        alice_client
            .get("/api/accounts/holdings?accountIds=abc")
            .send()
            .await
            .status,
        400
    );
    // Empty accountIds -> empty JSON map.
    assert_eq!(
        get_json(&alice_client, "/api/accounts/holdings?accountIds=").await,
        json!({})
    );

    // Another member's account (even mixed with own) -> 404.
    assert_eq!(
        alice_client
            .get(&format!(
                "/api/accounts/holdings?accountIds={alice_pea},{bob_pea}"
            ))
            .send()
            .await
            .status,
        404
    );
    // Non-existent account -> 404.
    assert_eq!(
        alice_client
            .get(&format!(
                "/api/accounts/holdings?accountIds={alice_pea},999999"
            ))
            .send()
            .await
            .status,
        404
    );
    // Co-owner still gets 404 (owner-only parity with /api/accounts/{id}/holdings).
    share(&app, alice_pea, alice, "50").await;
    share(&app, alice_pea, bob, "50").await;
    assert_eq!(
        bob_client
            .get(&format!(
                "/api/accounts/holdings?accountIds={bob_pea},{alice_pea}"
            ))
            .send()
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn long_holding_ticker_persists_across_classification_and_downstream_tables() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    let long_ticker = "FINARY_REALTOKEN_S_12345_EXAMPLE_STREET_DETROIT_MI";
    assert_eq!(long_ticker.len(), 50);
    holding(&app, cto, long_ticker, "1", Some("50")).await;

    let path = format!("/api/accounts/{cto}/holdings/{long_ticker}/classification");
    let resp = client
        .put(&path)
        .json(&json!({"wealthTier": "REAL_ESTATE", "countryKey": "US"}))
        .send()
        .await;
    assert_eq!(resp.status, 200, "{}", resp.text());
    assert_eq!(resp.json()["ticker"], long_ticker);

    // Downstream ticker-keyed tables must also accept 31..=100 char holding tickers on PostgreSQL.
    let now = app.state.clock.now();
    picsou::db::query(
        "INSERT INTO security_profile (ticker, asset_type, status, created_at, updated_at) \
         VALUES ($1, 'STOCK', 'NO_DATA', $2, $2)",
    )
    .bind(long_ticker)
    .bind(now)
    .execute(&app.state.db)
    .await
    .expect("security_profile insert");

    picsou::db::query(
        "INSERT INTO dividend_source (ticker, status, created_at, updated_at) \
         VALUES ($1, 'NEVER_FETCHED', $2, $2)",
    )
    .bind(long_ticker)
    .bind(now)
    .execute(&app.state.db)
    .await
    .expect("dividend_source insert");

    picsou::db::query(
        "INSERT INTO instrument_logo (ticker, status, attempted_at) \
         VALUES ($1, 'ABSENT', $2)",
    )
    .bind(long_ticker)
    .bind(now)
    .execute(&app.state.db)
    .await
    .expect("instrument_logo insert");

    price(&app, long_ticker, "52.00000000").await;

    // Tickers longer than 100 chars are rejected cleanly with 400 rather than 500.
    let too_long = "A".repeat(101);
    let bad = client
        .put(&format!(
            "/api/accounts/{cto}/holdings/{too_long}/classification"
        ))
        .json(&json!({"wealthTier": "EQUITY"}))
        .send()
        .await;
    assert_eq!(bad.status, 400, "{}", bad.text());
}

#[tokio::test]
async fn batch_holdings_never_falls_back_to_ticker_for_an_isin_line() {
    use std::collections::{BTreeSet, HashMap};
    use std::sync::Mutex;

    use chrono::NaiveDate;
    use picsou::accounts::positions::CryptoLogoRead;
    use picsou::ledger::prices::{PriceRead, Quote};
    use rust_decimal::Decimal;

    struct RecordingPrices {
        tickers: Mutex<Vec<(BTreeSet<String>, bool)>>,
        isins: Mutex<Vec<BTreeSet<String>>>,
        aapl_price: Decimal,
    }

    #[async_trait::async_trait]
    impl PriceRead for RecordingPrices {
        async fn quotes(
            &self,
            tickers: &BTreeSet<String>,
            crypto_only: bool,
            today: NaiveDate,
        ) -> HashMap<String, Quote> {
            self.tickers
                .lock()
                .unwrap()
                .push((tickers.clone(), crypto_only));
            let mut out = HashMap::new();
            if !crypto_only && tickers.contains("AAPL") {
                out.insert(
                    "AAPL".to_owned(),
                    Quote {
                        price: self.aapl_price,
                        as_of: today,
                        live: true,
                    },
                );
            }
            if !crypto_only && tickers.contains("MULYF") {
                out.insert(
                    "MULYF".to_owned(),
                    Quote {
                        price: Decimal::from(376),
                        as_of: today,
                        live: true,
                    },
                );
            }
            out
        }

        async fn isin_quotes(
            &self,
            isins: &BTreeSet<String>,
            _today: NaiveDate,
        ) -> HashMap<String, Quote> {
            self.isins.lock().unwrap().push(isins.clone());
            // ISIN sources return nothing for LU1829219390.
            HashMap::new()
        }

        async fn fx_rate_eur(&self, _currency: &str) -> Option<Decimal> {
            None
        }
    }

    struct NoCryptoLogos;

    #[async_trait::async_trait]
    impl CryptoLogoRead for NoCryptoLogos {
        async fn logo_urls(&self, _tickers: &BTreeSet<String>) -> HashMap<String, String> {
            HashMap::new()
        }
    }

    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;

    holding(&app, pea, "MULYF", "80.00000000", Some("3.81000000")).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET isin = 'LU1829219390', provider_value_eur = 352.80000000 \
             WHERE account_id = {pea} AND ticker = 'MULYF'"
        ),
    )
    .await;
    holding(&app, cto, "AAPL", "2.00000000", Some("180.00000000")).await;
    // Also seed a recorded price for MULYF in the DB so the HTTP batch check verifies parity.
    price(&app, "MULYF", "376.28000000").await;

    let prices = RecordingPrices {
        tickers: Mutex::new(Vec::new()),
        isins: Mutex::new(Vec::new()),
        aapl_price: Decimal::from(200),
    };
    let mut conn = app.state.db.pool_handle();
    let result = picsou::accounts::holdings::owned_holdings_batch(
        &mut conn,
        &prices,
        &NoCryptoLogos,
        &[pea, cto],
        alice,
        app.state.clock.today(),
    )
    .await
    .expect("owned_holdings_batch");

    assert_eq!(
        *prices.isins.lock().unwrap(),
        vec![BTreeSet::from(["LU1829219390".to_owned()])]
    );
    let ticker_calls = prices.tickers.lock().unwrap().clone();
    assert_eq!(
        ticker_calls,
        vec![(BTreeSet::from(["AAPL".to_owned()]), false)],
        "owned_holdings_batch must never ask for an ISIN line's ticker when ISIN lookup misses"
    );
    assert_eq!(
        result[&pea][0].current_value_eur,
        Some("352.80000000".parse().unwrap())
    );
    assert_eq!(
        result[&cto][0].current_value_eur,
        Some("400.00000000".parse().unwrap())
    );

    // HTTP parity check against GET /api/accounts/{id}/holdings.
    let batch = get_json(&client, &format!("/api/accounts/holdings?accountIds={pea}")).await;
    let single = get_json(&client, &format!("/api/accounts/{pea}/holdings")).await;
    assert_eq!(batch[pea.to_string()], single);
    assert_eq!(
        num(&batch[pea.to_string()][0]["currentValueEur"]),
        "352.80000000"
    );
}
