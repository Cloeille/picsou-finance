//! The wealth analysis endpoints: allocation targets, pyramid, diversification, projection,
//! expense estimate and the profile refresh.

use picsou::testing::TestApp;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::analysis_support::{
    Acct, account, d, dec, get_json, holding, num, price, share, signed_in, simple, sql,
};

fn tier<'a>(pyramid: &'a Value, name: &str) -> &'a Value {
    pyramid["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tier"] == name)
        .unwrap_or_else(|| panic!("tier {name}"))
}

#[tokio::test]
async fn an_unconfigured_member_reads_the_defaults_without_a_row_being_written() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    let targets = get_json(&client, "/api/analysis/allocation-targets").await;
    assert_eq!(
        targets.to_string(),
        r#"{"safetyNetMonths":6,"realEstatePct":30.00,"equityPct":50.00,"cryptoPct":10.00,"alternativePct":10.00}"#
    );
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM member_allocation_profile")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn targets_not_summing_to_one_hundred_are_a_422_and_missing_ones_say_so_first() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    let off = client
        .put("/api/analysis/allocation-targets")
        .json(&json!({"safetyNetMonths": 6, "realEstatePct": 40, "equityPct": 40, "cryptoPct": 10, "alternativePct": 5}))
        .send()
        .await;
    assert_eq!(off.status, 422);
    assert_eq!(
        off.json()["errors"],
        json!({"summingToOneHundred": "allocation targets must sum to 100"})
    );
    let partial = client
        .put("/api/analysis/allocation-targets")
        .json(&json!({"monthlyEssentialExpenses": -1, "safetyNetMonths": 30, "realEstatePct": 40, "equityPct": -1}))
        .send()
        .await;
    assert_eq!(
        partial.json()["errors"],
        json!({
            "monthlyEssentialExpenses": "must be greater than or equal to 0",
            "safetyNetMonths": "must be less than or equal to 24",
            "equityPct": "must be greater than or equal to 0",
            "cryptoPct": "must not be null",
            "alternativePct": "must not be null",
        })
    );
}

#[tokio::test]
async fn replacing_the_targets_creates_then_updates_one_row_and_answers_the_request_scale() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    let body = json!({"monthlyEssentialExpenses": 1500.5, "safetyNetMonths": 3, "realEstatePct": 40,
                      "equityPct": 45.5, "cryptoPct": 14.5, "alternativePct": 0});
    let saved = client
        .put("/api/analysis/allocation-targets")
        .json(&body)
        .send()
        .await;
    assert_eq!(saved.status, 200, "{}", saved.text());
    assert_eq!(saved.json(), body);
    let cleared = json!({"safetyNetMonths": 6, "realEstatePct": 30, "equityPct": 50, "cryptoPct": 10, "alternativePct": 10});
    client
        .put("/api/analysis/allocation-targets")
        .json(&cleared)
        .send()
        .await;
    let read = get_json(&client, "/api/analysis/allocation-targets").await;
    assert!(
        read.get("monthlyEssentialExpenses").is_none(),
        "cleared expenses stay unknown"
    );
    assert_eq!(num(&read["equityPct"]), "50.00");
    let rows: i64 = picsou::db::query_scalar("SELECT count(*) FROM member_allocation_profile")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[tokio::test]
async fn an_empty_portfolio_scores_nothing_and_divides_by_nothing() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&pyramid["totalAssetsEur"]), "0.00");
    assert!(pyramid["score"].get("global").is_none());
    assert!(pyramid["score"].get("allocation").is_none());
    assert_eq!(pyramid["alerts"], json!([]));
    assert_eq!(pyramid["safetyNet"]["known"], false);
}

#[tokio::test]
async fn accounts_land_in_their_tiers_and_cash_sits_outside_the_allocation() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "2000").await;
    simple(&app, alice, "LIVRET_A", "5000").await;
    simple(&app, alice, "PEA", "6000").await;
    simple(&app, alice, "CRYPTO", "2000").await;
    simple(&app, alice, "OTHER", "2000").await;
    simple(&app, alice, "CREDIT_CARD", "-700").await;
    simple(&app, alice, "PEER_LOAN", "900").await;
    account(
        &app,
        Acct {
            parent: Some(checking),
            ..Acct::new(alice, "SAVINGS", "400")
        },
    )
    .await;
    account(
        &app,
        Acct {
            hidden: true,
            ..Acct::new(alice, "PEA", "99999")
        },
    )
    .await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    // Liabilities, the peer loan, the pocket and the hidden account are all out.
    assert_eq!(num(&pyramid["totalAssetsEur"]), "17000.00");
    assert_eq!(num(&pyramid["safetyNet"]["valueEur"]), "5000.00");
    assert_eq!(num(&pyramid["safetyNet"]["dailyCashEur"]), "2000.00");
    assert_eq!(num(&pyramid["allocatableEur"]), "10000.00");
    assert_eq!(num(&tier(&pyramid, "EQUITY")["actualPercent"]), "60.00");
    assert_eq!(num(&tier(&pyramid, "EQUITY")["targetEur"]), "5000.00");
    assert_eq!(num(&tier(&pyramid, "EQUITY")["gapPercent"]), "10.00");
    assert!(
        pyramid["tiers"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["tier"] != "SAFETY_NET")
    );
    // Without stated expenses the cushion is unrated, so only the allocation term scores.
    assert!(pyramid["safetyNet"].get("score").is_none());
    assert_eq!(pyramid["score"]["allocation"], 70);
    assert_eq!(pyramid["score"]["global"], 70);
    let alerts: Vec<&str> = pyramid["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["code"].as_str().unwrap())
        .collect();
    assert_eq!(alerts, ["EMPTY_TIER"]);
}

#[tokio::test]
async fn a_crowdfunding_contract_counts_as_an_alternative_asset_not_real_estate() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    simple(&app, alice, "PEA", "6000").await;
    simple(&app, alice, "CROWDFUNDING", "4000").await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&pyramid["allocatableEur"]), "10000.00");
    assert_eq!(dec(&tier(&pyramid, "ALTERNATIVE")["valueEur"]), d("4000"));
    assert_eq!(dec(&tier(&pyramid, "REAL_ESTATE")["valueEur"]), d("0"));
}

#[tokio::test]
async fn property_enters_net_of_its_mortgage_and_reports_the_loan_to_value() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let flat = simple(&app, alice, "REAL_ESTATE", "200000").await;
    let loan = simple(&app, alice, "LOAN", "150000").await;
    sql(
        &app,
        &format!(
            "INSERT INTO debt (id, member_id, account_id, linked_account_id, borrowed_amount) \
             VALUES (1, {alice}, {loan}, {flat}, 180000)"
        ),
    )
    .await;
    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&pyramid["totalAssetsEur"]), "50000.00");
    assert_eq!(
        dec(&tier(&pyramid, "REAL_ESTATE")["valueEur"]),
        d("50000.00")
    );
    assert_eq!(num(&pyramid["score"]["loanToValue"]), "75.00");
    assert_eq!(num(&pyramid["score"]["leverageBonus"]), "5.00");
    // One flat is the whole patrimoine: named whatever the targets say.
    assert_eq!(pyramid["alerts"][0]["code"], "SINGLE_ASSET_CONCENTRATION");
    assert_eq!(num(&pyramid["alerts"][0]["percent"]), "100.00");
    assert_eq!(dec(&pyramid["alerts"][0]["valueEur"]), d("50000"));

    sql(
        &app,
        &format!("UPDATE account SET hidden = true WHERE id IN ({flat}, {loan})"),
    )
    .await;
    let hidden = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&hidden["totalAssetsEur"]), "0.00");
    assert!(hidden["score"].get("loanToValue").is_none());
}

#[tokio::test]
async fn property_concentration_compares_each_equity_with_the_other_assets() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let flat = simple(&app, alice, "REAL_ESTATE", "300000").await;
    let loan = simple(&app, alice, "LOAN", "270000").await;
    simple(&app, alice, "COMPTE_TITRES", "50000").await;
    sql(
        &app,
        &format!(
            "INSERT INTO debt (member_id, account_id, linked_account_id, borrowed_amount) \
             VALUES ({alice}, {loan}, {flat}, 290000)"
        ),
    )
    .await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&pyramid["totalAssetsEur"]), d("80000"));
    let property = tier(&pyramid, "REAL_ESTATE");
    assert_eq!(dec(&property["accounts"][0]["valueEur"]), d("30000"));
    assert_eq!(dec(&property["accounts"][0]["grossValueEur"]), d("300000"));
    assert_eq!(dec(&property["valueEur"]), d("30000"));
    let alert = &pyramid["alerts"][0];
    assert_eq!(alert["code"], "SINGLE_ASSET_CONCENTRATION");
    assert_eq!(alert["label"], "COMPTE_TITRES account");
    assert_eq!(dec(&alert["valueEur"]), d("50000"));
    assert_eq!(dec(&alert["percent"]), d("62.5"));

    // Negative equity still reduces wealth but cannot inflate another asset's share.
    sql(
        &app,
        &format!("UPDATE account SET current_balance = 260000 WHERE id = {flat}"),
    )
    .await;
    let underwater = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&underwater["totalAssetsEur"]), d("40000"));
    assert_eq!(
        dec(&tier(&underwater, "REAL_ESTATE")["accounts"][0]["valueEur"]),
        d("-10000")
    );
    assert_eq!(dec(&underwater["alerts"][0]["percent"]), d("100"));
}

#[tokio::test]
async fn scpi_equity_uses_the_loan_share_once_and_excludes_hidden_debt() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let shares = simple(&app, alice, "SCPI", "10000").await;
    let loan = simple(&app, alice, "LOAN", "4000").await;
    share(&app, shares, alice, "50").await;
    share(&app, loan, alice, "25").await;
    sql(
        &app,
        &format!(
            "INSERT INTO debt (member_id, account_id, linked_account_id, borrowed_amount) \
             VALUES ({alice}, {loan}, {shares}, 5000)"
        ),
    )
    .await;
    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    let property = tier(&pyramid, "REAL_ESTATE");
    assert_eq!(dec(&property["accounts"][0]["valueEur"]), d("4000"));
    assert_eq!(dec(&property["accounts"][0]["grossValueEur"]), d("5000"));
    assert_eq!(dec(&pyramid["totalAssetsEur"]), d("4000"));
    assert!(pyramid["score"].get("loanToValue").is_none());
    sql(
        &app,
        &format!("UPDATE account SET hidden = true WHERE id = {loan}"),
    )
    .await;
    let hidden = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(
        dec(&tier(&hidden, "REAL_ESTATE")["accounts"][0]["valueEur"]),
        d("5000")
    );
}

#[tokio::test]
async fn a_shared_account_is_weighed_exactly_once() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let joint = simple(&app, alice, "LIVRET_A", "10000").await;
    share(&app, joint, alice, "50").await;
    share(&app, joint, bob, "50").await;
    for c in [&client, &bob_client] {
        let pyramid = get_json(c, "/api/analysis/pyramid").await;
        assert_eq!(num(&pyramid["safetyNet"]["valueEur"]), "5000.00");
    }
}

#[tokio::test]
async fn lines_are_split_by_override_then_provider_tier_then_coin_registry() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = account(
        &app,
        Acct {
            cash: Some("100"),
            ..Acct::new(alice, "COMPTE_TITRES", "0")
        },
    )
    .await;
    holding(&app, cto, "PSGOLD", "1", None).await;
    holding(&app, cto, "PSSCPI", "1", None).await;
    holding(&app, cto, "ETH", "1", None).await;
    holding(&app, cto, "PSSHARE", "1", None).await;
    for (ticker, eur) in [
        ("PSGOLD", "1000"),
        ("PSSCPI", "2000"),
        ("ETH", "3000"),
        ("PSSHARE", "4000"),
    ] {
        price(&app, ticker, eur).await;
    }
    sql(
        &app,
        "UPDATE account_holding SET provider_wealth_tier = 'REAL_ESTATE' WHERE ticker = 'PSSCPI'",
    )
    .await;
    client
        .put(&format!(
            "/api/accounts/{cto}/holdings/psgold/classification"
        ))
        .json(&json!({"wealthTier": "ALTERNATIVE"}))
        .send()
        .await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(
        dec(&tier(&pyramid, "ALTERNATIVE")["valueEur"]),
        d("1000.00000000")
    );
    assert_eq!(
        dec(&tier(&pyramid, "REAL_ESTATE")["valueEur"]),
        d("2000.00000000")
    );
    assert_eq!(
        dec(&tier(&pyramid, "CRYPTO")["valueEur"]),
        d("3000.00000000")
    );
    // The envelope's cash stays with the account's own tier.
    assert_eq!(
        dec(&tier(&pyramid, "EQUITY")["valueEur"]),
        d("4100.00000000")
    );
    assert_eq!(num(&pyramid["totalAssetsEur"]), "10100.00");
    assert_eq!(num(&pyramid["score"]["cryptoTopTenShare"]), "100.00");
}

#[tokio::test]
async fn a_stated_cushion_is_scored_and_an_idle_surplus_is_called_out() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    simple(&app, alice, "LIVRET_A", "30000").await;
    simple(&app, alice, "PEA", "10000").await;
    client
        .put("/api/analysis/allocation-targets")
        .json(
            &json!({"monthlyEssentialExpenses": 1000, "safetyNetMonths": 6, "realEstatePct": 0,
                      "equityPct": 100, "cryptoPct": 0, "alternativePct": 0}),
        )
        .send()
        .await;
    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    let cushion = &pyramid["safetyNet"];
    assert_eq!(num(&cushion["targetEur"]), "6000.00");
    assert_eq!(num(&cushion["coverage"]), "5.0000");
    assert_eq!(num(&cushion["excessEur"]), "24000.00");
    // 60 % of the patrimoine idle beyond need saturates the penalty: 100 - 40.
    assert_eq!(cushion["score"], 60);
    assert_eq!(pyramid["score"]["allocation"], 100);
    assert_eq!(pyramid["score"]["global"], 84);
    let overfunded = pyramid["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["code"] == "CUSHION_OVERFUNDED")
        .unwrap();
    assert_eq!(num(&overfunded["percent"]), "60.00");
}

#[tokio::test]
async fn a_co_owner_of_an_account_with_holdings_sees_their_share_in_pyramid_and_diversification() {
    let app = TestApp::with_admin().await;
    let (alice, _) = signed_in(&app, "alice").await;
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let (_, carol_client) = signed_in(&app, "carol").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSX", "1", None).await;
    price(&app, "PSX", "1000").await;
    share(&app, pea, alice, "50").await;
    share(&app, pea, bob, "50").await;

    let pyramid_resp = bob_client.get("/api/analysis/pyramid").send().await;
    assert_eq!(pyramid_resp.status, 200, "{}", pyramid_resp.text());
    let pyramid = pyramid_resp.json();
    assert_eq!(num(&pyramid["totalAssetsEur"]), "500.00");
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("500.00"));

    let div_resp = bob_client.get("/api/analysis/diversification").send().await;
    assert_eq!(div_resp.status, 200, "{}", div_resp.text());
    let div = div_resp.json();
    assert_eq!(num(&div["totalValueEur"]), "500.00");
    assert_eq!(div["unclassified"][0]["ticker"], "PSX");
    assert_eq!(num(&div["unclassified"][0]["valueEur"]), "500.00");

    // A member without a share still sees none of the shared account.
    let carol_pyramid = get_json(&carol_client, "/api/analysis/pyramid").await;
    assert_eq!(num(&carol_pyramid["totalAssetsEur"]), "0.00");
    let carol_div = get_json(&carol_client, "/api/analysis/diversification").await;
    assert_eq!(num(&carol_div["totalValueEur"]), "0.00");
}

#[tokio::test]
async fn diversification_looks_through_funds_and_lists_what_it_cannot_place() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let hidden = account(
        &app,
        Acct {
            hidden: true,
            ..Acct::new(alice, "COMPTE_TITRES", "0")
        },
    )
    .await;
    let wallet = simple(&app, alice, "CRYPTO", "0").await;
    holding(&app, pea, "PSFUND", "10", None).await;
    holding(&app, pea, "PSSHARE", "1", None).await;
    holding(&app, pea, "PSNEW", "1", None).await;
    holding(&app, hidden, "PSSHARE", "1", None).await;
    holding(&app, wallet, "ETH", "1", None).await;
    for (ticker, eur) in [
        ("PSFUND", "100"),
        ("PSSHARE", "500"),
        ("PSNEW", "250"),
        ("ETH", "3000"),
    ] {
        price(&app, ticker, eur).await;
    }
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, sector_key, country_key, status) VALUES \
         (1, 'PSFUND', 'ETF', NULL, NULL, 'OK'), (2, 'PSSHARE', 'STOCK', 'technology', NULL, 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (1, 'SECTOR', 'technology', 50.000), (1, 'SECTOR', 'energy', 20.000), (1, 'COUNTRY', 'US', 100.000)",
    )
    .await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    // Hidden accounts and the crypto wallet are both excluded from diversification.
    assert_eq!(num(&body["totalValueEur"]), "1750.00");
    let sectors = &body["sectors"];
    // The fund's 70 % disclosed slices + 30 % "other" classify all 1000 EUR; the visible share adds 500.
    assert_eq!(num(&sectors["classifiedValueEur"]), "1500.00");
    assert_eq!(num(&body["unclassifiedValueEur"]), "250.00");
    assert_eq!(sectors["basis"], "MIXED");
    assert_eq!(sectors["slices"][0]["label"], "technology");
    assert_eq!(num(&sectors["slices"][0]["valueEur"]), "1000.00");
    assert_eq!(sectors["slices"][0]["contributorCount"], 2);
    // The remainder slice sits last and is classified rather than unclassified.
    let other_slice = sectors["slices"].as_array().unwrap().last().unwrap();
    assert_eq!(other_slice["label"], "other");
    assert_eq!(num(&other_slice["valueEur"]), "300.00");
    assert_eq!(body["countries"]["basis"], "EXPOSURE");
    let unclassified = body["unclassified"].as_array().unwrap();
    assert_eq!(unclassified.len(), 2);
    assert_eq!(unclassified[0]["ticker"], "PSSHARE");
    assert_eq!(unclassified[0]["sectorMissing"], false);
    assert_eq!(unclassified[0]["countryMissing"], true);
    assert_eq!(unclassified[0]["profileLooked"], true);
    assert_eq!(unclassified[1]["ticker"], "PSNEW");
    assert_eq!(unclassified[1]["profileLooked"], false);
    assert_eq!(unclassified[1]["accountId"], pea);
}

#[tokio::test]
async fn diversification_explains_unclassified_per_axis_including_partial_etf_composition() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    holding(&app, pea, "PSFUND", "10", None).await;
    holding(&app, pea, "PSOTHERETF", "5", None).await;
    holding(&app, pea, "PSSHARE", "1", None).await;
    holding(&app, cto, "PSSHARE", "1", None).await;
    holding(&app, cto, "PSFAIL", "1", None).await;
    holding(&app, pea, "PSNEW", "1", None).await;
    sql(
        &app,
        &format!(
            "UPDATE account SET name = 'PEA Principal' WHERE id = {pea}; \
             UPDATE account SET name = 'CTO Secondaire' WHERE id = {cto}; \
             UPDATE account_holding SET name = 'Synthetic Partial ETF', isin = 'IE00B4L5Y981' \
             WHERE account_id = {pea} AND ticker = 'PSFUND'; \
             UPDATE account_holding SET name = 'Synthetic TopN ETF' \
             WHERE account_id = {pea} AND ticker = 'PSOTHERETF'; \
             UPDATE account_holding SET name = 'Synthetic Tech Corp' WHERE ticker = 'PSSHARE'"
        ),
    )
    .await;
    // PSFUND carries its ISIN, so its price is recorded under the ISIN (#706).
    for (ticker, eur) in [
        ("IE00B4L5Y981", "100"),
        ("PSOTHERETF", "100"),
        ("PSSHARE", "500"),
        ("PSFAIL", "150"),
        ("PSNEW", "250"),
    ] {
        price(&app, ticker, eur).await;
    }
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, isin, asset_type, sector_key, country_key, status) VALUES \
         (1, 'PSFUND', 'IE00B4L5Y981', 'ETF', NULL, NULL, 'OK'), \
         (2, 'PSSHARE', 'FR0000120271', 'STOCK', 'technology', NULL, 'OK'), \
         (3, 'PSFAIL', NULL, 'UNKNOWN', NULL, NULL, 'FAILED'), \
         (4, 'PSOTHERETF', NULL, 'ETF', NULL, NULL, 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (1, 'SECTOR', 'technology', 25.000), (1, 'SECTOR', 'energy', 15.000), (1, 'COUNTRY', 'US', 100.000), \
         (4, 'SECTOR', 'technology', 50.000), (4, 'SECTOR', 'energy', 20.000), (4, 'COUNTRY', 'US', 100.000)",
    )
    .await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    // Total = 1000 (PSFUND) + 500 (PSOTHERETF) + 1000 (PSSHARE across 2 accounts) + 150 (PSFAIL) + 250 (PSNEW) = 2900.
    assert_eq!(num(&body["totalValueEur"]), "2900.00");

    // PSOTHERETF (70% >= 50%) puts its 30% remainder (150 EUR) in classified "other", NOT unclassified.
    // PSFUND (40% < 50%) leaves 60% (600 EUR) unclassified with INCOMPLETE_COMPOSITION.
    // Sectors: 1900 classified, 1000 unclassified = 600 (PSFUND 60%) + 250 (PSNEW 100%) + 150 (PSFAIL 100%).
    let sectors = &body["sectors"];
    assert_eq!(num(&sectors["classifiedValueEur"]), "1900.00");
    assert_eq!(num(&sectors["unclassifiedValueEur"]), "1000.00");
    assert_eq!(num(&slice(sectors, "other")["valueEur"]), "150.00");
    let sector_uncl = sectors["unclassified"].as_array().unwrap();
    assert_eq!(sector_uncl.len(), 3, "{sector_uncl:?}");
    assert_eq!(sector_uncl[0]["ticker"], "PSFUND");
    assert_eq!(sector_uncl[0]["isin"], "IE00B4L5Y981");
    assert_eq!(sector_uncl[0]["name"], "Synthetic Partial ETF");
    assert_eq!(sector_uncl[0]["accountId"], pea);
    assert_eq!(sector_uncl[0]["accountName"], "PEA Principal");
    assert_eq!(num(&sector_uncl[0]["totalValueEur"]), "1000.00");
    assert_eq!(num(&sector_uncl[0]["unclassifiedValueEur"]), "600.00");
    assert_eq!(num(&sector_uncl[0]["unclassifiedPercent"]), "60.00");
    assert_eq!(sector_uncl[0]["reason"], "INCOMPLETE_COMPOSITION");
    assert_eq!(sector_uncl[1]["ticker"], "PSNEW");
    assert_eq!(num(&sector_uncl[1]["unclassifiedValueEur"]), "250.00");
    assert_eq!(num(&sector_uncl[1]["unclassifiedPercent"]), "100.00");
    assert_eq!(sector_uncl[1]["reason"], "NO_PROFILE");
    assert_eq!(sector_uncl[2]["ticker"], "PSFAIL");
    assert_eq!(num(&sector_uncl[2]["unclassifiedValueEur"]), "150.00");
    assert_eq!(sector_uncl[2]["reason"], "LOOKUP_FAILED");

    // Countries: 1500 classified (PSFUND + PSOTHERETF), 1400 unclassified = 1000 (PSSHARE) + 250 (PSNEW) + 150 (PSFAIL).
    let countries = &body["countries"];
    assert_eq!(num(&countries["unclassifiedValueEur"]), "1400.00");
    let country_uncl = countries["unclassified"].as_array().unwrap();
    assert_eq!(country_uncl.len(), 3, "{country_uncl:?}");
    assert_eq!(country_uncl[0]["ticker"], "PSSHARE");
    assert_eq!(country_uncl[0]["isin"], "FR0000120271");
    assert_eq!(
        country_uncl[0]["accountName"],
        "PEA Principal, CTO Secondaire"
    );
    assert_eq!(num(&country_uncl[0]["unclassifiedValueEur"]), "1000.00");
    assert_eq!(num(&country_uncl[0]["unclassifiedPercent"]), "100.00");
    assert_eq!(country_uncl[0]["reason"], "NO_DATA");

    // Headline axis is sectors (1900 > 1500 classified).
    assert_eq!(num(&body["unclassifiedValueEur"]), "1000.00");

    // Classifying PSNEW manually removes it from sectors.unclassified.
    client
        .put(&format!(
            "/api/accounts/{pea}/holdings/PSNEW/classification"
        ))
        .json(&json!({"sectorKey": "technology"}))
        .send()
        .await;
    let after = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&after["sectors"]["unclassifiedValueEur"]), "750.00");
    let after_sector_uncl = after["sectors"]["unclassified"].as_array().unwrap();
    assert_eq!(after_sector_uncl.len(), 2);
    assert!(
        after_sector_uncl
            .iter()
            .all(|item| item["ticker"] != "PSNEW")
    );
}

#[tokio::test]
async fn diversification_unclassified_invariants_overshoot_subcent_and_rounding() {
    let app = TestApp::with_admin().await;

    // 1. ETF publishing 101% alongside a stock with no profile: per-position clamping prevents
    //    the ETF from reducing the stock's unclassified amount.
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let alice_pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, alice_pea, "OVER101", "1", None).await;
    holding(&app, alice_pea, "NOPROF", "1", None).await;
    price(&app, "OVER101", "1000").await;
    price(&app, "NOPROF", "200").await;
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, status) VALUES \
         (301, 'OVER101', 'ETF', 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (301, 'SECTOR', 'technology', 60.000), (301, 'SECTOR', 'healthcare', 41.000), \
         (301, 'COUNTRY', 'US', 60.000), (301, 'COUNTRY', 'JP', 41.000)",
    )
    .await;

    let body = get_json(&alice_client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "1200.00");
    assert_eq!(num(&body["classifiedValueEur"]), "1000.00");
    assert_eq!(num(&body["unclassifiedValueEur"]), "200.00");
    for axis in ["sectors", "countries"] {
        assert_eq!(num(&body[axis]["classifiedValueEur"]), "1000.00");
        assert_eq!(num(&body[axis]["unclassifiedValueEur"]), "200.00");
        let items = body[axis]["unclassified"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["ticker"], "NOPROF");
        assert_eq!(num(&items[0]["unclassifiedValueEur"]), "200.00");
    }

    // 2. Three remainders of 0.004 EUR (0.012 EUR total unrounded, each rounding to 0.00 EUR):
    //    none appears in the list, so unclassifiedValueEur is 0.00 on every axis and top-level
    //    (no badge can open an empty dialog).
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let bob_pea = simple(&app, bob, "PEA", "0").await;
    for ticker in ["TINY1", "TINY2", "TINY3"] {
        holding(&app, bob_pea, ticker, "0.005", None).await;
        price(&app, ticker, "1").await;
    }
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, status) VALUES \
         (302, 'TINY1', 'ETF', 'OK'), (303, 'TINY2', 'ETF', 'OK'), (304, 'TINY3', 'ETF', 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (302, 'SECTOR', 'technology', 20.000), (302, 'COUNTRY', 'US', 20.000), \
         (303, 'SECTOR', 'technology', 20.000), (303, 'COUNTRY', 'US', 20.000), \
         (304, 'SECTOR', 'technology', 20.000), (304, 'COUNTRY', 'US', 20.000)",
    )
    .await;

    let bob_body = get_json(&bob_client, "/api/analysis/diversification").await;
    assert_eq!(num(&bob_body["unclassifiedValueEur"]), "0.00");
    for axis in ["sectors", "countries"] {
        assert_eq!(bob_body[axis]["unclassified"], json!([]));
        assert_eq!(num(&bob_body[axis]["unclassifiedValueEur"]), "0.00");
    }

    // 3. Three remainders of 33.334 EUR (unrounded sum 100.002 EUR vs sum of rounded items 99.99 EUR):
    //    unclassifiedValueEur equals the exact sum of the listed items (99.99 EUR). Also verify
    //    headline tie-breaking when both axes have equal classifiedValueEur (100.00 EUR) but
    //    countries has 99.99 EUR unclassified vs sectors' 100.00 EUR.
    let (carol, carol_client) = signed_in(&app, "carol").await;
    let carol_pea = simple(&app, carol, "PEA", "0").await;
    for ticker in ["THIRD1", "THIRD2", "THIRD3"] {
        holding(&app, carol_pea, ticker, "33.334", None).await;
        price(&app, ticker, "1").await;
    }
    holding(&app, carol_pea, "SINGLE100", "100.002", None).await;
    price(&app, "SINGLE100", "1").await;
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, sector_key, country_key, status) VALUES \
         (305, 'THIRD1', 'STOCK', 'technology', NULL, 'OK'), \
         (306, 'THIRD2', 'STOCK', 'technology', NULL, 'OK'), \
         (307, 'THIRD3', 'STOCK', 'technology', NULL, 'OK'), \
         (308, 'SINGLE100', 'STOCK', NULL, 'US', 'OK')",
    )
    .await;

    let carol_body = get_json(&carol_client, "/api/analysis/diversification").await;
    let country_items = carol_body["countries"]["unclassified"].as_array().unwrap();
    assert_eq!(country_items.len(), 3);
    let country_sum: rust_decimal::Decimal = country_items
        .iter()
        .map(|item| dec(&item["unclassifiedValueEur"]))
        .sum();
    assert_eq!(country_sum, d("99.99"));
    assert_eq!(
        num(&carol_body["countries"]["unclassifiedValueEur"]),
        "99.99"
    );
    assert_eq!(
        num(&carol_body["countries"]["classifiedValueEur"]),
        "100.00"
    );

    assert_eq!(num(&carol_body["sectors"]["classifiedValueEur"]), "100.00");
    assert_eq!(
        num(&carol_body["sectors"]["unclassifiedValueEur"]),
        "100.00"
    );

    // Equal classifiedValueEur (100.00): tie-breaker selects countries (99.99 < 100.00).
    assert_eq!(num(&carol_body["unclassifiedValueEur"]), "99.99");
}

#[tokio::test]
async fn diversification_unclassified_account_id_respects_ownership() {
    let app = TestApp::with_admin().await;
    let (owner, _) = signed_in(&app, "owner").await;
    let (coowner, coowner_client) = signed_in(&app, "coowner").await;

    let owner_pea = simple(&app, owner, "PEA", "0").await;
    share(&app, owner_pea, owner, "50").await;
    share(&app, owner_pea, coowner, "50").await;

    let own_cto = simple(&app, coowner, "COMPTE_TITRES", "0").await;
    let own_pea = simple(&app, coowner, "PEA", "0").await;
    sql(
        &app,
        &format!(
            "UPDATE account SET name = 'Shared PEA' WHERE id = {owner_pea}; \
             UPDATE account SET name = 'Own CTO' WHERE id = {own_cto}; \
             UPDATE account SET name = 'Own PEA' WHERE id = {own_pea}"
        ),
    )
    .await;

    holding(&app, owner_pea, "SHAREDONLY", "1", None).await;
    holding(&app, owner_pea, "BOTHHOLD", "1", None).await;
    holding(&app, own_cto, "BOTHHOLD", "1", None).await;
    holding(&app, own_pea, "BOTHHOLD", "1", None).await;
    price(&app, "SHAREDONLY", "1000").await;
    price(&app, "BOTHHOLD", "400").await;

    let body = get_json(&coowner_client, "/api/analysis/diversification").await;
    for list in [
        body["unclassified"].as_array().unwrap(),
        body["sectors"]["unclassified"].as_array().unwrap(),
        body["countries"]["unclassified"].as_array().unwrap(),
    ] {
        let shared_only = list
            .iter()
            .find(|item| item["ticker"] == "SHAREDONLY")
            .expect("SHAREDONLY present");
        assert!(
            shared_only["accountId"].is_null(),
            "co-owned-only holding must have null accountId, got {shared_only:?}"
        );
        assert_eq!(shared_only["accountName"], "Shared PEA");

        let both_hold = list
            .iter()
            .find(|item| item["ticker"] == "BOTHHOLD")
            .expect("BOTHHOLD present");
        assert_eq!(
            both_hold["accountId"],
            json!(own_cto),
            "must point to the first owned account, never the co-owned one"
        );
    }

    // Classifying BOTHHOLD via its reported accountId succeeds (200, never 403).
    let res = coowner_client
        .put(&format!(
            "/api/accounts/{own_cto}/holdings/BOTHHOLD/classification"
        ))
        .json(&json!({"sectorKey": "technology", "countryKey": "FR"}))
        .send()
        .await;
    assert_eq!(res.status, 200, "{}", res.text());
}

#[tokio::test]
async fn a_hand_classified_line_leaves_the_list_and_counts_as_classified() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSFCPE", "1", None).await;
    price(&app, "PSFCPE", "800").await;
    client
        .put(&format!(
            "/api/accounts/{pea}/holdings/PSFCPE/classification"
        ))
        .json(&json!({"sectorKey": "private_equity", "countryKey": "XU"}))
        .send()
        .await;
    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(body["unclassified"], json!([]));
    assert_eq!(num(&body["coveragePercent"]), "100.00");
    assert_eq!(body["securities"][0]["ticker"], "PSFCPE");
    // An override to another tier takes the line out of the equity sleeve altogether.
    client
        .put(&format!(
            "/api/accounts/{pea}/holdings/PSFCPE/classification"
        ))
        .json(&json!({"wealthTier": "ALTERNATIVE"}))
        .send()
        .await;
    let gone = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&gone["totalValueEur"]), "0.00");
    assert_eq!(gone["sectors"]["slices"], json!([]));
}

#[tokio::test]
async fn the_projection_compounds_the_investable_base_only() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    simple(&app, alice, "CHECKING", "5000").await;
    simple(&app, alice, "REAL_ESTATE", "300000").await;
    let livret = simple(&app, alice, "LIVRET_A", "1000").await;
    simple(&app, alice, "PEA", "1000").await;
    sql(
        &app,
        &format!(
            "INSERT INTO goal (id, member_id, name, type, monthly_amount, expected_return, target_amount, deadline) VALUES \
             (1, {alice}, 'Livret', 'RECURRING_INVESTMENT', 100, 1.700, NULL, NULL), \
             (2, {alice}, 'Car', 'SAVINGS_TARGET', 500, NULL, 9000, '2027-06-30'); \
             INSERT INTO goal_account (goal_id, account_id) VALUES (1, {livret}), (2, {livret})"
        ),
    )
    .await;
    let projection = get_json(&client, "/api/analysis/projection?years=0").await;
    // Clamped to one year; the house and the current account are not compounded.
    assert_eq!(projection["years"], 1);
    assert_eq!(num(&projection["baseValueEur"]), "2000.00");
    assert_eq!(num(&projection["monthlyInflowEur"]), "100.00");
    let scenarios = projection["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 4);
    assert_eq!(scenarios[0]["points"][0]["date"], "2026-01-31");
    assert_eq!(scenarios[0]["points"][1]["date"], "2027-01-31");
    assert_eq!(num(&scenarios[0]["riskyDelta"]), "-2.5");
    assert_eq!(num(&scenarios[2]["riskyDelta"]), "0");
    // The passbook plan keeps its own 1.7 % on every curve: the spread lands on risky tiers.
    assert_eq!(num(&scenarios[0]["points"][1]["contributedEur"]), "3200.00");
    let ends: Vec<String> = scenarios
        .iter()
        .map(|s| num(&s["points"][1]["valueEur"]))
        .collect();
    assert!(
        ends.windows(2)
            .all(|w| w[0].parse::<f64>().unwrap() < w[1].parse::<f64>().unwrap()),
        "{ends:?}"
    );
    let mix = &projection["allocation"][0]["tiers"];
    assert_eq!(mix.as_array().unwrap().len(), 5);
    assert!(
        mix[0].get("targetPercent").is_none(),
        "the cushion has no percentage target"
    );
    assert_eq!(
        client
            .get("/api/analysis/projection?years=abc")
            .send()
            .await
            .status,
        400
    );
}

#[tokio::test]
async fn the_estimate_averages_months_that_carried_spending_and_drops_transfers() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "0").await;
    let livret = simple(&app, alice, "LIVRET_A", "0").await;
    sql(
        &app,
        &format!(
            "INSERT INTO transaction (account_id, date, description, amount) VALUES \
             ({checking}, '2025-12-05', 'Loyer', -900), ({checking}, '2025-12-10', 'Courses', -100.50), \
             ({checking}, '2025-12-15', 'Vers mon livret', -500), ({livret}, '2025-12-16', 'Virement', 500), \
             ({checking}, '2025-11-05', 'Loyer', -900), ({checking}, '2025-10-05', 'VIR INTERNE', -300), \
             ({checking}, '2026-01-05', 'Ce mois-ci', -5000), ({checking}, '2025-06-30', 'Trop ancien', -5000), \
             ({livret}, '2025-11-20', 'Livret', -77)"
        ),
    )
    .await;
    let estimate = get_json(&client, "/api/analysis/essential-expenses/estimate").await;
    // December and November fed it; October's only debit was an internal transfer.
    assert_eq!(
        estimate,
        json!({"estimate": 950.25, "monthsObserved": 2, "excludedTransferCount": 2})
    );
}

#[tokio::test]
async fn a_hidden_current_account_spends_nothing_but_still_matches_a_transfer() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "0").await;
    // The same current account synced a second time, then hidden.
    let copy = account(
        &app,
        Acct {
            hidden: true,
            ..Acct::new(alice, "CHECKING", "0")
        },
    )
    .await;
    sql(
        &app,
        &format!(
            "INSERT INTO transaction (account_id, date, description, amount) VALUES \
             ({checking}, '2025-12-05', 'Loyer', -900), ({copy}, '2025-12-05', 'Loyer', -900), \
             ({checking}, '2025-12-15', 'Carte', -250), ({copy}, '2025-12-16', 'Carte', 250)"
        ),
    )
    .await;
    let estimate = get_json(&client, "/api/analysis/essential-expenses/estimate").await;
    // Only the visible rent counts; the hidden account's credit is still the other leg.
    assert_eq!(num(&estimate["estimate"]), "900.00");
    assert_eq!(estimate["monthsObserved"], 1);
    assert_eq!(estimate["excludedTransferCount"], 1);
}

#[tokio::test]
async fn without_history_the_estimate_says_so_rather_than_zero() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    assert_eq!(
        get_json(&client, "/api/analysis/essential-expenses/estimate").await,
        json!({"monthsObserved": 0, "excludedTransferCount": 0})
    );
    simple(&app, alice, "CHECKING", "0").await;
    assert_eq!(
        get_json(&client, "/api/analysis/essential-expenses/estimate").await,
        json!({"monthsObserved": 0, "excludedTransferCount": 0})
    );
}

#[tokio::test]
async fn a_joint_current_account_is_counted_at_the_members_share() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;
    let joint = simple(&app, alice, "CHECKING", "0").await;
    share(&app, joint, alice, "50").await;
    share(&app, joint, bob, "50").await;
    sql(&app, &format!("INSERT INTO transaction (account_id, date, description, amount) VALUES ({joint}, '2025-12-05', 'Loyer', -1000)")).await;
    let estimate = get_json(&client, "/api/analysis/essential-expenses/estimate").await;
    assert_eq!(num(&estimate["estimate"]), "500.00");
}

#[tokio::test]
async fn a_profile_refresh_answers_202_with_the_tickers_it_will_consider() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let refreshed = client
        .post("/api/analysis/security-profiles/refresh")
        .send()
        .await;
    assert_eq!(refreshed.status, 202);
    assert_eq!(
        refreshed.json(),
        json!({"queuedTickers": 0, "alreadyRunning": false})
    );
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "PSA", "1", None).await;
    holding(&app, pea, "PSB", "1", None).await;
    let refreshed = client
        .post("/api/analysis/security-profiles/refresh")
        .send()
        .await;
    assert_eq!(refreshed.status, 202);
    assert_eq!(refreshed.json()["queuedTickers"], 2);
}

#[tokio::test]
async fn targets_summing_past_decimal_max_return_validation_error_without_panicking() {
    let app = TestApp::with_admin().await;
    let (_, client) = signed_in(&app, "alice").await;
    let body: Value = serde_json::from_str(
        r#"{"safetyNetMonths": 6, "realEstatePct": 79228162514264337593543950335, "equityPct": 1, "cryptoPct": 0, "alternativePct": 0}"#,
    )
    .unwrap();
    let resp = client
        .put("/api/analysis/allocation-targets")
        .json(&body)
        .send()
        .await;
    assert_eq!(resp.status, 422, "{}", resp.text());
    assert_eq!(
        resp.json()["errors"],
        json!({"summingToOneHundred": "allocation targets must sum to 100"})
    );
}

const TRACKED_ISIN: &str = "IE00B4L5Y983";

/// Declares the account's tracked fund the way a saved form would, without the resolution.
async fn track(app: &TestApp, account: i64, isin: &str) {
    sql(
        app,
        &format!("UPDATE account SET tracked_isin = '{isin}' WHERE id = {account}"),
    )
    .await;
}

async fn classify(app: &TestApp, member: i64, ticker: &str, tier: &str) {
    sql(
        app,
        &format!(
            "INSERT INTO holding_classification (member_id, ticker, wealth_tier, created_at, updated_at) \
             VALUES ({member}, '{ticker}', '{tier}', now(), now())"
        ),
    )
    .await;
}

#[tokio::test]
async fn a_tracked_savings_account_counts_as_equity() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("1000"));
    assert_eq!(
        tier(&pyramid, "EQUITY")["accounts"][0]["accountId"],
        json!(savings)
    );
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("0"));
    assert_eq!(dec(&pyramid["safetyNet"]["dailyCashEur"]), d("0"));
}

#[tokio::test]
async fn an_override_on_the_tracked_ticker_wins() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "1000").await;
    track(&app, pea, TRACKED_ISIN).await;
    sql(
        &app,
        &format!(
            "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
             VALUES ('IWDA.AS', 'ETF', '{TRACKED_ISIN}', 'OK', now(), now())"
        ),
    )
    .await;
    classify(&app, alice, "IWDA.AS", "SAFETY_NET").await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("1000"));
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("0"));
}

#[tokio::test]
async fn a_tracked_account_with_holdings_uses_its_holdings() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = account(
        &app,
        Acct {
            cash: Some("0"),
            ..Acct::new(alice, "SAVINGS", "0")
        },
    )
    .await;
    track(&app, savings, TRACKED_ISIN).await;
    holding(&app, savings, "PSX", "1", None).await;
    price(&app, "PSX", "1000").await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    // An unclassified line stays with the account's own tier, as without a tracked fund.
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("1000"));
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("0"));
}

#[tokio::test]
async fn a_shared_tracked_account_counts_the_members_share() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;
    share(&app, savings, alice, "50").await;
    share(&app, savings, bob, "50").await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("500"));
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("0"));
}

#[tokio::test]
async fn a_foreign_currency_tracked_account_counts_in_eur() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.9]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let dollars = simple(&app, alice, "SAVINGS", "1000").await;
    sql(
        &app,
        &format!("UPDATE account SET currency = 'USD' WHERE id = {dollars}"),
    )
    .await;
    track(&app, dollars, TRACKED_ISIN).await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("900"));
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("0"));
}

#[tokio::test]
async fn a_hidden_tracked_account_stays_out() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let hidden = account(
        &app,
        Acct {
            hidden: true,
            ..Acct::new(alice, "SAVINGS", "1000")
        },
    )
    .await;
    track(&app, hidden, TRACKED_ISIN).await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&pyramid["totalAssetsEur"]), "0.00");
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("0"));
}

#[tokio::test]
async fn a_tracked_current_account_overridden_to_safety_net_is_daily_cash() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cushion = simple(&app, alice, "CHECKING", "1000").await;
    track(&app, cushion, TRACKED_ISIN).await;
    classify(&app, alice, TRACKED_ISIN, "SAFETY_NET").await;
    // The same kind of account tracking a fund left in equity is invested, not daily cash.
    let invested = simple(&app, alice, "CHECKING", "300").await;
    track(&app, invested, "IE00B5BMR087").await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(dec(&pyramid["safetyNet"]["dailyCashEur"]), d("1000"));
    assert_eq!(dec(&pyramid["safetyNet"]["valueEur"]), d("0"));
    assert_eq!(dec(&tier(&pyramid, "EQUITY")["valueEur"]), d("300"));
}

#[tokio::test]
async fn a_recurring_plan_into_a_tracked_account_grows_as_equity() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "0").await;
    track(&app, savings, TRACKED_ISIN).await;
    sql(
        &app,
        &format!(
            "INSERT INTO goal (id, member_id, name, type, monthly_amount, expected_return, target_amount, deadline) VALUES \
             (1, {alice}, 'Fund', 'RECURRING_INVESTMENT', 100, NULL, NULL, NULL); \
             INSERT INTO goal_account (goal_id, account_id) VALUES (1, {savings})"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    let last = projection["allocation"].as_array().unwrap().last().unwrap();
    let value = |name: &str| {
        let t = last["tiers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["tier"] == name)
            .unwrap_or_else(|| panic!("tier {name}"));
        dec(&t["valueEur"])
    };
    assert!(
        value("EQUITY") > d("1200"),
        "the plan feeds the fund's tier"
    );
    assert_eq!(value("SAFETY_NET"), d("0"));
}

#[tokio::test]
async fn a_recurring_plan_into_a_tracked_account_overridden_to_safety_net_feeds_the_safety_net() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "0").await;
    track(&app, savings, TRACKED_ISIN).await;
    // Unlinked, the fund's key is its ISIN: the member's override on it sets the tier.
    classify(&app, alice, TRACKED_ISIN, "SAFETY_NET").await;
    sql(
        &app,
        &format!(
            "INSERT INTO goal (id, member_id, name, type, monthly_amount, expected_return, target_amount, deadline) VALUES \
             (1, {alice}, 'Fund', 'RECURRING_INVESTMENT', 100, NULL, NULL, NULL); \
             INSERT INTO goal_account (goal_id, account_id) VALUES (1, {savings})"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    let last = projection["allocation"].as_array().unwrap().last().unwrap();
    let value = |name: &str| {
        let t = last["tiers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["tier"] == name)
            .unwrap_or_else(|| panic!("tier {name}"));
        dec(&t["valueEur"])
    };
    assert!(
        value("SAFETY_NET") >= d("1200"),
        "the plan feeds the overridden tier"
    );
    assert_eq!(value("EQUITY"), d("0"));
}

/// Links the tracked ISIN to `IWDA.AS`, a looked-up profile spread 70/30 over two countries.
async fn link_world_fund(app: &TestApp) {
    sql(
        app,
        &format!(
            "INSERT INTO security_profile (id, ticker, asset_type, isin, status, created_at, updated_at) \
             VALUES (1, 'IWDA.AS', 'ETF', '{TRACKED_ISIN}', 'OK', now(), now()); \
             INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
             (1, 'COUNTRY', 'US', 70.000), (1, 'COUNTRY', 'JP', 30.000)"
        ),
    )
    .await;
}

fn slice<'a>(breakdown: &'a Value, label: &str) -> &'a Value {
    breakdown["slices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == label)
        .unwrap_or_else(|| panic!("slice {label}"))
}

#[tokio::test]
async fn a_tracked_account_is_one_line_spread_by_its_profile() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;
    link_world_fund(&app).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "1000.00");
    assert_eq!(num(&slice(&body["countries"], "US")["valueEur"]), "700.00");
    assert_eq!(num(&slice(&body["countries"], "JP")["valueEur"]), "300.00");
    assert_eq!(body["securities"][0]["ticker"], "IWDA.AS");
    assert_eq!(body["securities"][0]["accountId"], json!(savings));
}

#[tokio::test]
async fn a_tracked_line_merges_with_a_held_line_of_the_same_ticker() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let broker = simple(&app, alice, "COMPTE_TITRES", "0").await;
    holding(&app, broker, "IWDA.AS", "1", None).await;
    sql(
        &app,
        &format!(
            "UPDATE account_holding SET name = 'SYNTHETIC WORLD FUND' WHERE account_id = {broker}"
        ),
    )
    .await;
    price(&app, "IWDA.AS", "500").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;
    link_world_fund(&app).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "1500.00");
    let securities = body["securities"].as_array().unwrap();
    assert_eq!(securities.len(), 1);
    assert_eq!(securities[0]["ticker"], "IWDA.AS");
    assert_eq!(num(&securities[0]["valueEur"]), "1500.00");
    // The held line was seen first: it names the security.
    assert_eq!(securities[0]["accountId"], json!(broker));
    assert_eq!(securities[0]["name"], "SYNTHETIC WORLD FUND");
}

#[tokio::test]
async fn an_overdrawn_tracked_account_adds_no_line() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;
    link_world_fund(&app).await;
    // Overdrawn current accounts tracking the same fund, and another one.
    let overdrawn = simple(&app, alice, "CHECKING", "-200").await;
    track(&app, overdrawn, TRACKED_ISIN).await;
    let other = simple(&app, alice, "CHECKING", "-50").await;
    track(&app, other, "IE00B5BMR087").await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "1000.00");
    assert_eq!(num(&body["securities"][0]["valueEur"]), "1000.00");
    // Only the fund itself is listed (its profile has no sectors), not the other overdraft.
    let unclassified = body["unclassified"].as_array().unwrap();
    assert_eq!(unclassified.len(), 1, "{unclassified:?}");
    assert_eq!(unclassified[0]["ticker"], "IWDA.AS");
    assert_eq!(num(&unclassified[0]["valueEur"]), "1000.00");
}

#[tokio::test]
async fn an_unresolved_tracked_isin_is_listed_as_unclassified() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "1000.00");
    assert_eq!(body["unclassified"][0]["ticker"], TRACKED_ISIN);
    assert_eq!(num(&body["unclassified"][0]["valueEur"]), "1000.00");
    assert_eq!(body["unclassified"][0]["accountId"], json!(savings));
    assert_eq!(body["unclassified"][0]["profileLooked"], false);
}

#[tokio::test]
async fn a_tracked_fund_overridden_out_of_equity_leaves_diversification() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let savings = simple(&app, alice, "SAVINGS", "1000").await;
    track(&app, savings, TRACKED_ISIN).await;
    link_world_fund(&app).await;
    classify(&app, alice, "IWDA.AS", "SAFETY_NET").await;

    let gone = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&gone["totalValueEur"]), "0.00");
    assert_eq!(gone["unclassified"], json!([]));

    // Another tracked fund left in equity still counts.
    let other = simple(&app, alice, "SAVINGS", "300").await;
    track(&app, other, "IE00B5BMR087").await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "300.00");
    let unclassified = body["unclassified"].as_array().unwrap();
    assert_eq!(unclassified.len(), 1);
    assert_eq!(unclassified[0]["ticker"], "IE00B5BMR087");
    assert_eq!(body["countries"]["slices"], json!([]));
}

async fn set_provider(app: &TestApp, account: i64, provider: &str) {
    sql(
        app,
        &format!("UPDATE account SET provider = '{provider}' WHERE id = {account}"),
    )
    .await;
}

#[tokio::test]
async fn detected_inflow_counts_monthly_external_wires_to_broker_cash_and_pea_buys_once() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let broker_cash = simple(&app, alice, "CHECKING", "50").await;
    let pea = simple(&app, alice, "PEA", "2000").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    // Test clock today is 2026-01-15: 6 rolling months are Aug 2025..=Jan 2026.
    // Oct & Nov model Trade Republic TRADING mirrored pairs; Dec models cash transfer + BUY;
    // Jan adds a 900 EUR spike in the current month, which the median across 4 active months
    // ([200, 200, 200, 900]) still summarises to 200 EUR.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type, ticker, external_id) VALUES \
             ({broker_cash}, '2025-10-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL, 'wire-10'), \
             ({broker_cash}, '2025-10-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL, 'tr-10_cash'), \
             ({pea},         '2025-10-04', 'BUY World ETF', 200, 'BUY', 'TRADING', 'DEPOSIT', NULL, 'tr-10_inv'), \
             ({broker_cash}, '2025-11-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL, 'wire-11'), \
             ({broker_cash}, '2025-11-05', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL, 'tr-11_cash'), \
             ({pea},         '2025-11-05', 'BUY World ETF', 200, 'BUY', 'TRADING', 'DEPOSIT', NULL, 'tr-11_inv'), \
             ({broker_cash}, '2025-12-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL, 'wire-12'), \
             ({broker_cash}, '2025-12-03', 'Transfer to PEA', -200, NULL, NULL, 'WITHDRAWAL', NULL, 'xfer-12-out'), \
             ({pea},         '2025-12-04', 'Transfer from cash', 200, NULL, NULL, 'DEPOSIT', NULL, 'xfer-12-in'), \
             ({pea},         '2025-12-05', 'BUY World ETF', -200, 'BUY', NULL, 'BUY', 'ETFW', 'buy-12'), \
             ({broker_cash}, '2026-01-03', 'Current month wire', 900, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL, 'wire-01')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["monthlyInflowEur"]), "0.00");
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 4);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

/// Fortuneo and IBKR store their purchases budget-neutral: they rank the suggested account, but a
/// deposit then the purchase it pays for is one contribution, never two.
#[tokio::test]
async fn detected_inflow_ranks_neutral_purchases_without_counting_them_as_contributions() {
    for (provider, kind) in [
        ("Fortuneo", "PEA"),
        ("Interactive Brokers", "COMPTE_TITRES"),
    ] {
        let app = TestApp::with_admin().await;
        let (alice, client) = signed_in(&app, "alice").await;
        let broker = simple(&app, alice, kind, "1000").await;
        set_provider(&app, broker, provider).await;
        // Larger, and fed by larger deposits: only the broker's purchases put it first.
        let other = simple(&app, alice, "COMPTE_TITRES", "5000").await;
        // An employer's payment is a neutral purchase too, but not the member's cash.
        let pee = simple(&app, alice, "EMPLOYEE_SAVINGS", "9000").await;
        for month in ["2025-10", "2025-11", "2025-12"] {
            sql(
                &app,
                &format!(
                    "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type, ticker, budget_neutral) VALUES \
                     ({broker}, '{month}-05', 'Wire', 100, 'DEPOSIT', NULL, false), \
                     ({broker}, '{month}-07', 'Buy', -100, 'BUY', 'ETFW', true), \
                     ({pee}, '{month}-05', 'Payment', -900, 'BUY', 'FCPE', true), \
                     ({other}, '{month}-05', 'Wire', 150, 'DEPOSIT', NULL, false)"
                ),
            )
            .await;
        }

        let projection = get_json(&client, "/api/analysis/projection?years=1").await;
        assert_eq!(
            num(&projection["detectedMonthlyInflowEur"]),
            "250.00",
            "{provider}: the deposits alone"
        );
        assert_eq!(projection["detectedInflowAccountId"], broker, "{provider}");
    }
}

#[tokio::test]
async fn detected_inflow_counts_current_and_previous_month_when_older_deposit_is_outside_window() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "1500").await;

    // Test clock today is 2026-01-15 (rolling 6-month window: Aug 2025..=Jan 2026).
    // Transposed pattern: one older deposit 6 months prior (mid-Jul 2025, outside window) plus
    // two recent deposits on 2 Dec 2025 and 2 Jan 2026 (current month) of 200 EUR each.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) VALUES \
             ({pea}, '2025-07-15', 'Older deposit', 200, 'DEPOSIT'), \
             ({pea}, '2025-12-02', 'Monthly wire', 200, 'DEPOSIT'), \
             ({pea}, '2026-01-02', 'Monthly wire', 200, 'DEPOSIT')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 2);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_ignores_internal_transfers_between_member_accounts() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking_a = simple(&app, alice, "CHECKING", "1000").await;
    let checking_b = simple(&app, alice, "CHECKING", "1000").await;
    let livret = simple(&app, alice, "LIVRET_A", "3000").await;
    let broker_cash = simple(&app, alice, "CHECKING", "500").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "2000").await;
    let pea = simple(&app, alice, "PEA", "2000").await;
    set_provider(&app, checking_a, "BankA").await;
    set_provider(&app, checking_b, "BankB").await;
    set_provider(&app, livret, "BankA").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, cto, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount) VALUES \
             ({checking_a},  '2025-10-05', 'Internal checking', -200), ({checking_b}, '2025-10-05', 'Internal checking', 200), \
             ({checking_a},  '2025-11-05', 'Internal checking', -200), ({checking_b}, '2025-11-05', 'Internal checking', 200), \
             ({checking_a},  '2025-12-05', 'Internal checking', -200), ({checking_b}, '2025-12-05', 'Internal checking', 200), \
             ({cto},         '2025-10-31', 'Rebalance CTO to PEA', -300), ({pea}, '2025-11-01', 'Rebalance CTO to PEA', 300), \
             ({cto},         '2025-11-10', 'Rebalance CTO to PEA', -300), ({pea}, '2025-11-11', 'Rebalance CTO to PEA', 300), \
             ({cto},         '2025-12-10', 'Rebalance CTO to PEA', -300), ({pea}, '2025-12-11', 'Rebalance CTO to PEA', 300), \
             ({broker_cash}, '2025-10-12', 'Broker cash to PEA', -150), ({pea}, '2025-10-13', 'Broker cash to PEA', 150), \
             ({broker_cash}, '2025-11-12', 'Broker cash to PEA', -150), ({pea}, '2025-11-13', 'Broker cash to PEA', 150), \
             ({broker_cash}, '2025-12-12', 'Broker cash to PEA', -150), ({pea}, '2025-12-13', 'Broker cash to PEA', 150), \
             ({livret},      '2025-10-18', 'Livret to PEA', -100), ({pea}, '2025-10-19', 'Livret to PEA', 100), \
             ({livret},      '2025-11-18', 'Livret to PEA', -100), ({pea}, '2025-11-19', 'Livret to PEA', 100), \
             ({livret},      '2025-12-18', 'Livret to PEA', -100), ({pea}, '2025-12-19', 'Livret to PEA', 100)"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert!(projection.get("detectedMonthlyInflowEur").is_none());
    assert!(projection.get("detectedInflowActiveMonths").is_none());
    assert!(projection.get("detectedInflowAccountId").is_none());
}

#[tokio::test]
async fn detected_inflow_ignores_a_single_isolated_deposit() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "2000").await;

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) VALUES \
             ({pea}, '2025-12-10', 'One-off deposit', 600, 'DEPOSIT')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert!(projection.get("detectedMonthlyInflowEur").is_none());
}

#[tokio::test]
async fn detected_inflow_excludes_dividends_and_interest() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let broker_cash = simple(&app, alice, "CHECKING", "200").await;
    let pea = simple(&app, alice, "PEA", "5000").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    let capital_cat_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, archived, sort_order, created_at, updated_at) \
         VALUES ($1, 'revenus-capital', 'Revenus du capital', 'INCOME'::category_kind, '#10b981', true, false, 0, now(), now()) \
         RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type, category_id) VALUES \
             ({pea},         '2025-10-15', 'Dividende ETF', 60, 'DIVIDEND', 'DIVIDEND', 'DIVIDEND', NULL), \
             ({pea},         '2025-11-15', 'Dividende ETF', 60, 'DIVIDEND', 'DIVIDEND', 'DIVIDEND', NULL), \
             ({pea},         '2025-12-15', 'Dividende ETF', 60, 'DIVIDEND', 'DIVIDEND', 'DIVIDEND', NULL), \
             ({broker_cash}, '2025-10-20', 'Interest', 25, 'INTEREST', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-11-20', 'Interest', 25, 'INTEREST', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-12-20', 'Interest', 25, 'INTEREST', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-10-22', 'Intérêts créditeurs', 30, NULL, NULL, 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-11-22', 'Intérêts créditeurs', 30, NULL, NULL, 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-12-22', 'Intereses abonados', 30, NULL, NULL, 'DEPOSIT', NULL), \
             ({pea},         '2025-10-25', 'Coupon trimestriel', 40, NULL, NULL, 'DEPOSIT', {capital_cat_id}), \
             ({pea},         '2025-11-25', 'Coupon trimestriel', 40, NULL, NULL, 'DEPOSIT', {capital_cat_id}), \
             ({pea},         '2025-12-25', 'Coupon trimestriel', 40, NULL, NULL, 'DEPOSIT', {capital_cat_id}), \
             ({broker_cash}, '2025-10-28', 'Crédit BrokerAlpha', 35, NULL, NULL, 'INTEREST', NULL), \
             ({broker_cash}, '2025-11-28', 'Crédit BrokerAlpha', 35, NULL, NULL, 'INTEREST', NULL), \
             ({broker_cash}, '2025-12-28', 'Crédit BrokerAlpha', 35, NULL, NULL, 'INTEREST', NULL)"
        ),
    )
    .await;

    let yields_only = get_json(&client, "/api/analysis/projection?years=1").await;
    assert!(yields_only.get("detectedMonthlyInflowEur").is_none());

    // Real deposits on broker_cash that actually feed the PEA via TRADING buys are detected cleanly
    // without adding dividends or interest.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type) VALUES \
             ({broker_cash}, '2025-10-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash}, '2025-10-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({broker_cash}, '2025-11-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash}, '2025-11-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({broker_cash}, '2025-12-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash}, '2025-12-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL')"
        ),
    )
    .await;

    let with_wires = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&with_wires["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(with_wires["detectedInflowActiveMonths"], 3);
}

#[tokio::test]
async fn detected_inflow_does_not_modify_existing_recurring_goal_or_scenarios() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "1000").await;
    sql(
        &app,
        &format!(
            "INSERT INTO goal (id, member_id, name, type, monthly_amount, expected_return, target_amount, deadline) VALUES \
             (1, {alice}, 'PEA DCA', 'RECURRING_INVESTMENT', 100, NULL, NULL, NULL); \
             INSERT INTO goal_account (goal_id, account_id) VALUES (1, {pea}); \
             INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) VALUES \
             ({pea}, '2025-10-05', 'Monthly wire', 300, 'DEPOSIT'), \
             ({pea}, '2025-11-05', 'Monthly wire', 300, 'DEPOSIT'), \
             ({pea}, '2025-12-05', 'Monthly wire', 300, 'DEPOSIT')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["monthlyInflowEur"]), "100.00");
    assert_eq!(
        num(&projection["scenarios"][0]["points"][1]["contributedEur"]),
        "2200.00",
        "scenarios must compound only the confirmed recurring goal, never the detected inflow"
    );
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "300.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], pea);

    let stored_monthly: rust_decimal::Decimal =
        picsou::db::query_scalar("SELECT monthly_amount FROM goal WHERE id = 1")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(stored_monthly, d("100"));
}

#[tokio::test]
async fn detected_inflow_excludes_universal_bank_checking_with_salary_category_or_label() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "2000").await;
    let pea = simple(&app, alice, "PEA", "4000").await;
    set_provider(&app, checking, "UniversalBank").await;
    set_provider(&app, pea, "UniversalBank").await;

    let salary_cat_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, archived, sort_order, created_at, updated_at) \
         VALUES ($1, 'salaire', 'Salaire', 'INCOME'::category_kind, '#10b981', true, false, 0, now(), now()) \
         RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    // Salary categorised under `salaire` on the universal bank checking account (same provider as
    // PEA) plus a 200 EUR/month transfer into the PEA: the checking account must NOT qualify as
    // broker cash, so only the 200 EUR entering the PEA is detected (never the 2500 EUR salary).
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, category_id) VALUES \
             ({checking}, '2025-10-28', 'VIR ACME CORP', 2500, {salary_cat_id}), \
             ({checking}, '2025-11-28', 'VIR ACME CORP', 2500, {salary_cat_id}), \
             ({checking}, '2025-12-28', 'VIR ACME CORP', 2500, {salary_cat_id}), \
             ({checking}, '2025-10-05', 'Transfer to PEA', -200, NULL), \
             ({pea},      '2025-10-05', 'Transfer from checking', 200, NULL), \
             ({checking}, '2025-11-05', 'Transfer to PEA', -200, NULL), \
             ({pea},      '2025-11-05', 'Transfer from checking', 200, NULL), \
             ({checking}, '2025-12-05', 'Transfer to PEA', -200, NULL), \
             ({pea},      '2025-12-05', 'Transfer from checking', 200, NULL)"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(num(&projection["detectedInflowPrefillAmountEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], pea);

    // A second member whose checking account at the same provider receives an uncategorised
    // explicit payroll label ("Paie mensuelle") and feeds the PEA only sees the 200 EUR on PEA.
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let bob_checking = simple(&app, bob, "CHECKING", "2000").await;
    let bob_pea = simple(&app, bob, "PEA", "1000").await;
    set_provider(&app, bob_checking, "UniversalBank").await;
    set_provider(&app, bob_pea, "UniversalBank").await;
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount) VALUES \
             ({bob_checking}, '2025-10-28', 'Paie mensuelle ACME', 2400), \
             ({bob_checking}, '2025-11-28', 'Paie mensuelle ACME', 2400), \
             ({bob_checking}, '2025-12-28', 'Paie mensuelle ACME', 2400), \
             ({bob_checking}, '2025-10-05', 'Transfer to PEA', -150), \
             ({bob_pea},      '2025-10-05', 'Transfer from checking', 150), \
             ({bob_checking}, '2025-11-05', 'Transfer to PEA', -150), \
             ({bob_pea},      '2025-11-05', 'Transfer from checking', 150), \
             ({bob_checking}, '2025-12-05', 'Transfer to PEA', -150), \
             ({bob_pea},      '2025-12-05', 'Transfer from checking', 150)"
        ),
    )
    .await;

    let bob_projection = get_json(&bob_client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&bob_projection["detectedMonthlyInflowEur"]), "150.00");
    assert_eq!(bob_projection["detectedInflowAccountId"], bob_pea);
}

#[tokio::test]
async fn detected_inflow_detects_six_hundred_eur_bank_to_broker_cash_dca_and_ignores_paired_salary_label()
 {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let bank_checking = simple(&app, alice, "CHECKING", "3000").await;
    let broker_cash = simple(&app, alice, "CHECKING", "100").await;
    let pea = simple(&app, alice, "PEA", "5000").await;
    set_provider(&app, bank_checking, "MainBank").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    // 600 EUR/month DCA from the member's bank checking account to the broker cash account
    // (same emitter every month, >= 500 EUR, and even a salary keyword in the wire description
    // on one leg) followed by ETF buys: the paired credit never counts as salary and the broker
    // cash account is detected at 600 EUR/month.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, counterparty, type, category, tx_type) VALUES \
             ({bank_checking}, '2025-10-02', 'Virement DCA', -600, 'BrokerAlpha', NULL, NULL, 'WITHDRAWAL'), \
             ({broker_cash},   '2025-10-03', 'VIR PART SALAIRE DCA', 600, 'ALICE', 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash},   '2025-10-04', 'BUY World ETF', -600, NULL, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({pea},           '2025-10-04', 'BUY World ETF', 600, NULL, 'BUY', 'TRADING', 'DEPOSIT'), \
             ({bank_checking}, '2025-11-02', 'Virement DCA', -600, 'BrokerAlpha', NULL, NULL, 'WITHDRAWAL'), \
             ({broker_cash},   '2025-11-03', 'VIR ALICE DCA', 600, 'ALICE', 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash},   '2025-11-04', 'BUY World ETF', -600, NULL, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({pea},           '2025-11-04', 'BUY World ETF', 600, NULL, 'BUY', 'TRADING', 'DEPOSIT'), \
             ({bank_checking}, '2025-12-02', 'Virement DCA', -600, 'BrokerAlpha', NULL, NULL, 'WITHDRAWAL'), \
             ({broker_cash},   '2025-12-03', 'VIR ALICE DCA', 600, 'ALICE', 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash},   '2025-12-04', 'BUY World ETF', -600, NULL, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({pea},           '2025-12-04', 'BUY World ETF', 600, NULL, 'BUY', 'TRADING', 'DEPOSIT')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "600.00");
    assert_eq!(num(&projection["detectedInflowPrefillAmountEur"]), "600.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_excludes_peer_loan_repayments_and_keeps_detection_with_cashback() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let broker_cash = simple(&app, alice, "CHECKING", "500").await;
    let pea = simple(&app, alice, "PEA", "3000").await;
    let peer_loan = simple(&app, alice, "PEER_LOAN", "1000").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    let counterparty_id: i64 = picsou::db::query_scalar(
        "INSERT INTO peer_counterparty (member_id, name, created_at, updated_at) \
         VALUES ($1, 'Jane Doe', now(), now()) RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    // Monthly peer-loan repayments landing on the PEA (and a lending leg) must never be detected
    // as investment contributions.
    let lending_tx_id: i64 = picsou::db::query_scalar(
        "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) \
         VALUES ($1, '2025-09-10', 'Loan out', -1000, 'WITHDRAWAL') RETURNING id",
    )
    .bind(pea)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    sql(
        &app,
        &format!(
            "INSERT INTO peer_loan_terms (account_id, counterparty_id, principal, lent_at, lending_transaction_id, created_at, updated_at) \
             VALUES ({peer_loan}, {counterparty_id}, 1000, '2025-09-10', {lending_tx_id}, now(), now())"
        ),
    )
    .await;

    for date in ["2025-10-10", "2025-11-10", "2025-12-10"] {
        let repayment_tx_id: i64 = picsou::db::query_scalar(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) \
             VALUES ($1, $2, 'Monthly repayment', 250, 'DEPOSIT') RETURNING id",
        )
        .bind(pea)
        .bind(chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap())
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        sql(
            &app,
            &format!(
                "INSERT INTO peer_loan_repayment (account_id, paid_on, amount, kind, cash_transaction_id, created_at, updated_at) \
                 VALUES ({peer_loan}, '{date}', 250, 'PRINCIPAL', {repayment_tx_id}, now(), now())"
            ),
        )
        .await;
    }

    let repayments_only = get_json(&client, "/api/analysis/projection?years=1").await;
    assert!(
        repayments_only.get("detectedMonthlyInflowEur").is_none(),
        "monthly peer-loan repayments must not be detected as investment inflow"
    );

    // A 15 EUR cashback (`autres-revenus`) and a refund (`remboursements`) on broker_cash must not
    // disqualify the broker cash account, and remain excluded from the monthly cumulative total.
    let other_income_cat_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, archived, sort_order, created_at, updated_at) \
         VALUES ($1, 'autres-revenus', 'Autres revenus', 'INCOME'::category_kind, '#10b981', true, false, 0, now(), now()) \
         RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    let refund_cat_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, archived, sort_order, created_at, updated_at) \
         VALUES ($1, 'remboursements', 'Remboursements', 'INCOME'::category_kind, '#10b981', true, false, 1, now(), now()) \
         RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type, category_id) VALUES \
             ({broker_cash}, '2025-10-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-10-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL), \
             ({broker_cash}, '2025-10-15', 'Saveback cashback', 15, 'DEPOSIT', 'CASH', 'DEPOSIT', {other_income_cat_id}), \
             ({broker_cash}, '2025-11-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-11-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL), \
             ({broker_cash}, '2025-11-18', 'Merchant refund', 25, 'DEPOSIT', 'CASH', 'DEPOSIT', {refund_cat_id}), \
             ({broker_cash}, '2025-12-02', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-12-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL)"
        ),
    )
    .await;

    let with_cashback = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&with_cashback["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(
        num(&with_cashback["detectedInflowPrefillAmountEur"]),
        "200.00"
    );
    assert_eq!(with_cashback["detectedInflowActiveMonths"], 3);
    assert_eq!(with_cashback["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_current_month_card_spend_never_penalises_prior_regularity() {
    let app = TestApp::with_admin().await;
    app.clock.set(
        chrono::DateTime::parse_from_rfc3339("2026-11-01T10:00:00Z")
            .unwrap()
            .into(),
    );
    let (alice, client) = signed_in(&app, "alice").await;
    let broker_cash = simple(&app, alice, "CHECKING", "200").await;
    let pea = simple(&app, alice, "PEA", "3000").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    // Today is 2026-11-01: August (M-3) and October (M-1) are active at 200 EUR each,
    // September (M-2) is empty, and Nov 1 has a -40 EUR debit-card spend on broker_cash.
    // Because the current month's net inflow is <= 0, regularity evaluates [M-1, M-2, M-3]
    // (Oct, Sep, Aug) and still detects 200 EUR.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type) VALUES \
             ({broker_cash}, '2026-08-05', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash}, '2026-08-06', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({broker_cash}, '2026-10-05', 'SEPA wire', 200, 'DEPOSIT', 'CASH', 'DEPOSIT'), \
             ({broker_cash}, '2026-10-06', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL'), \
             ({broker_cash}, '2026-11-01', 'Card coffee and groceries', -40, 'CARD', 'CARD', 'WITHDRAWAL')"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(num(&projection["detectedInflowPrefillAmountEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 2);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_deducts_card_expenses_on_broker_cash_account() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let broker_cash = simple(&app, alice, "CHECKING", "300").await;
    let pea = simple(&app, alice, "PEA", "3000").await;
    set_provider(&app, broker_cash, "BrokerAlpha").await;
    set_provider(&app, pea, "BrokerAlpha").await;

    let expense_cat_id: i64 = picsou::db::query_scalar(
        "INSERT INTO category (member_id, slug, name, kind, color, is_default, archived, sort_order, created_at, updated_at) \
         VALUES ($1, 'groceries', 'Groceries', 'EXPENSE'::category_kind, '#ef4444', true, false, 0, now(), now()) \
         RETURNING id",
    )
    .bind(alice)
    .fetch_one(&app.state.db)
    .await
    .unwrap();

    // 300 EUR SEPA wire - 100 EUR debit card spend = 200 EUR net inflow per month.
    // The -200 EUR TRADING leg is still excluded so buying the ETF does not reduce net inflow.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, type, category, tx_type, category_id) VALUES \
             ({broker_cash}, '2025-10-02', 'SEPA wire', 300, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-10-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL), \
             ({broker_cash}, '2025-10-10', 'Card supermarket', -100, 'CARD', 'CARD', 'WITHDRAWAL', {expense_cat_id}), \
             ({broker_cash}, '2025-11-02', 'SEPA wire', 300, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-11-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL), \
             ({broker_cash}, '2025-11-10', 'Card supermarket', -100, 'CARD', 'CARD', 'WITHDRAWAL', {expense_cat_id}), \
             ({broker_cash}, '2025-12-02', 'SEPA wire', 300, 'DEPOSIT', 'CASH', 'DEPOSIT', NULL), \
             ({broker_cash}, '2025-12-04', 'BUY World ETF', -200, 'BUY', 'TRADING', 'WITHDRAWAL', NULL), \
             ({broker_cash}, '2025-12-10', 'Card supermarket', -100, 'CARD', 'CARD', 'WITHDRAWAL', {expense_cat_id})"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_weights_fifty_percent_share_and_never_prefills_co_owned_account() {
    let app = TestApp::with_admin().await;
    let (bob, _) = signed_in(&app, "bob").await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let bob_pea = simple(&app, bob, "PEA", "5000").await;
    share(&app, bob_pea, bob, "50").await;
    share(&app, bob_pea, alice, "50").await;

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) VALUES \
             ({bob_pea}, '2025-10-05', 'Joint wire', 400, 'DEPOSIT'), \
             ({bob_pea}, '2025-11-05', 'Joint wire', 400, 'DEPOSIT'), \
             ({bob_pea}, '2025-12-05', 'Joint wire', 400, 'DEPOSIT')"
        ),
    )
    .await;

    let projection = get_json(&alice_client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert!(
        projection.get("detectedInflowAccountId").is_none(),
        "co-owned account owned by another member must not be suggested for goal prefill"
    );
    assert!(
        projection.get("detectedInflowPrefillAmountEur").is_none(),
        "prefill amount must be omitted when no owned account is suggested"
    );
}

#[tokio::test]
async fn detected_inflow_prefills_unweighted_amount_for_half_owned_account_and_hides_suggestion_after_goal_creation()
 {
    let app = TestApp::with_admin().await;
    let (alice, alice_client) = signed_in(&app, "alice").await;
    let (bob, _) = signed_in(&app, "bob").await;

    // Alice owns a joint PEA at 50% share (co-owned 50% with Bob), plus a zero-share owned PEA
    // that must never be picked as the prefill account.
    let shared_pea = simple(&app, alice, "PEA", "5000").await;
    share(&app, shared_pea, alice, "50").await;
    share(&app, shared_pea, bob, "50").await;
    let zero_share_pea = simple(&app, alice, "PEA", "10000").await;
    share(&app, zero_share_pea, bob, "100").await;

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount, tx_type) VALUES \
             ({shared_pea}, '2025-10-05', 'Joint wire', 400, 'DEPOSIT'), \
             ({shared_pea}, '2025-11-05', 'Joint wire', 400, 'DEPOSIT'), \
             ({shared_pea}, '2025-12-05', 'Joint wire', 400, 'DEPOSIT')"
        ),
    )
    .await;

    let before = get_json(&alice_client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&before["monthlyInflowEur"]), "0.00");
    assert_eq!(num(&before["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(num(&before["detectedInflowPrefillAmountEur"]), "400.00");
    assert_eq!(before["detectedInflowActiveMonths"], 3);
    assert_eq!(before["detectedInflowAccountId"], shared_pea);

    // Create the recurring investment goal using the prefilled account and unweighted amount.
    let created = alice_client
        .post("/api/goals")
        .json(&json!({
            "name": "Joint PEA DCA",
            "type": "RECURRING_INVESTMENT",
            "monthlyAmount": before["detectedInflowPrefillAmountEur"],
            "accountIds": [before["detectedInflowAccountId"]]
        }))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());

    // `projection::plans_for` weights the goal's 400 EUR by Alice's 50% share once -> 200 EUR,
    // matching `detectedMonthlyInflowEur` so the suggestion trigger is now false.
    let after = get_json(&alice_client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&after["monthlyInflowEur"]), "200.00");
    assert_eq!(num(&after["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(num(&after["detectedInflowPrefillAmountEur"]), "400.00");
    let monthly = dec(&after["monthlyInflowEur"]);
    let detected = dec(&after["detectedMonthlyInflowEur"]);
    let should_suggest = monthly <= d("0")
        || (detected - monthly >= d("50") && detected * d("2") >= monthly * d("3"));
    assert!(
        !should_suggest,
        "suggestion banner must disappear once the prefilled recurring goal is created"
    );
}

#[tokio::test]
async fn detected_inflow_converts_foreign_currency_and_skips_when_fx_missing() {
    let yahoo = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/USDEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.9},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.9]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let brokerage = simple(&app, alice, "BROKERAGE", "1000").await;
    sql(
        &app,
        &format!(
            "UPDATE account SET currency = 'USD' WHERE id = {brokerage}; \
             INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, tx_type) VALUES \
             ({brokerage}, '2025-10-05', 'USD wire', 250, 'USD', 'DEPOSIT'), \
             ({brokerage}, '2025-11-05', 'USD wire', 250, 'USD', 'DEPOSIT'), \
             ({brokerage}, '2025-12-05', 'USD wire', 250, 'USD', 'DEPOSIT')"
        ),
    )
    .await;

    // 250 USD * 0.9 = 225 EUR -> rounded to nearest 10 EUR (HALF_UP) = 230.00 EUR.
    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "230.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], brokerage);

    // Without an FX rate for CHF, unconverted foreign deposits are never reported as EUR.
    let (bob, bob_client) = signed_in(&app, "bob").await;
    let chf_broker = simple(&app, bob, "BROKERAGE", "1000").await;
    sql(
        &app,
        &format!(
            "UPDATE account SET currency = 'CHF' WHERE id = {chf_broker}; \
             INSERT INTO \"transaction\" (account_id, date, description, amount, native_currency, tx_type) VALUES \
             ({chf_broker}, '2025-10-05', 'CHF wire', 500, 'CHF', 'DEPOSIT'), \
             ({chf_broker}, '2025-11-05', 'CHF wire', 500, 'CHF', 'DEPOSIT'), \
             ({chf_broker}, '2025-12-05', 'CHF wire', 500, 'CHF', 'DEPOSIT')"
        ),
    )
    .await;

    let bob_projection = get_json(&bob_client, "/api/analysis/projection?years=1").await;
    assert!(bob_projection.get("detectedMonthlyInflowEur").is_none());
}

#[tokio::test]
async fn detected_inflow_does_not_double_pair_one_debit_against_two_identical_credits() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let livret = simple(&app, alice, "LIVRET_A", "3000").await;
    let pea = simple(&app, alice, "PEA", "2000").await;

    // Each month has one -200 EUR debit on Livret A and two +200 EUR credits on the PEA within
    // +/-3 days: the debit pairs with one credit only, leaving the second 200 EUR as external inflow.
    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount) VALUES \
             ({livret}, '2025-10-10', 'Livret to PEA', -200), \
             ({pea},    '2025-10-10', 'Credit A', 200), \
             ({pea},    '2025-10-11', 'Credit B', 200), \
             ({livret}, '2025-11-10', 'Livret to PEA', -200), \
             ({pea},    '2025-11-10', 'Credit A', 200), \
             ({pea},    '2025-11-11', 'Credit B', 200), \
             ({livret}, '2025-12-10', 'Livret to PEA', -200), \
             ({pea},    '2025-12-10', 'Credit A', 200), \
             ({pea},    '2025-12-11', 'Credit B', 200)"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert_eq!(num(&projection["detectedMonthlyInflowEur"]), "200.00");
    assert_eq!(projection["detectedInflowActiveMonths"], 3);
    assert_eq!(projection["detectedInflowAccountId"], pea);
}

#[tokio::test]
async fn detected_inflow_returns_none_when_member_has_no_investment_account() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let checking = simple(&app, alice, "CHECKING", "2000").await;
    let livret = simple(&app, alice, "LIVRET_A", "5000").await;

    sql(
        &app,
        &format!(
            "INSERT INTO \"transaction\" (account_id, date, description, amount) VALUES \
             ({checking}, '2025-10-05', 'Wire in', 300), \
             ({checking}, '2025-11-05', 'Wire in', 300), \
             ({checking}, '2025-12-05', 'Wire in', 300), \
             ({livret},   '2025-10-06', 'Savings deposit', 200), \
             ({livret},   '2025-11-06', 'Savings deposit', 200), \
             ({livret},   '2025-12-06', 'Savings deposit', 200)"
        ),
    )
    .await;

    let projection = get_json(&client, "/api/analysis/projection?years=1").await;
    assert!(projection.get("detectedMonthlyInflowEur").is_none());
    assert!(projection.get("detectedInflowActiveMonths").is_none());
    assert!(projection.get("detectedInflowAccountId").is_none());
}

#[tokio::test]
async fn diversification_normalizes_rounding_places_tail_in_other_and_excludes_brokerage_crypto() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let cto = simple(&app, alice, "COMPTE_TITRES", "0").await;
    holding(&app, cto, "SP500ETF", "1", None).await;
    holding(&app, cto, "WORLDETF", "1", None).await;
    // Crypto coin inside an equity brokerage account must not appear as unclassified equity.
    holding(&app, cto, "ETH", "1", None).await;
    for (ticker, eur) in [("SP500ETF", "1000"), ("WORLDETF", "1000"), ("ETH", "2500")] {
        price(&app, ticker, eur).await;
    }
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, status) VALUES \
         (10, 'SP500ETF', 'ETF', 'OK'), (11, 'WORLDETF', 'ETF', 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (10, 'COUNTRY', 'US', 99.520), \
         (10, 'SECTOR', 'technology', 50.000), (10, 'SECTOR', 'financial_services', 48.420), \
         (11, 'COUNTRY', 'US', 72.590), (11, 'COUNTRY', 'JP', 5.720), \
         (11, 'SECTOR', 'technology', 60.000), (11, 'SECTOR', 'financial_services', 41.000)",
    )
    .await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    // ETH is excluded (crypto coin registry); both ETFs are 100 % classified with 0 unclassified.
    assert_eq!(num(&body["totalValueEur"]), "2000.00");
    assert_eq!(num(&body["classifiedValueEur"]), "2000.00");
    assert_eq!(num(&body["unclassifiedValueEur"]), "0.00");
    assert_eq!(num(&body["coveragePercent"]), "100.00");
    assert_eq!(body["unclassified"], json!([]));
    // SP500ETF's 99.52 % US normalizes to 1000.00 EUR; WORLDETF adds 725.90 US + 57.20 JP + 216.90 other.
    assert_eq!(num(&slice(&body["countries"], "US")["valueEur"]), "1725.90");
    assert_eq!(num(&slice(&body["countries"], "JP")["valueEur"]), "57.20");
    let country_last = body["countries"]["slices"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(country_last["label"], "other");
    assert_eq!(num(&country_last["valueEur"]), "216.90");
    // SP500ETF's 98.42 % sectors place 15.80 EUR in "other"; WORLDETF's 101 % normalizes to 1000.00.
    assert_eq!(num(&body["sectors"]["classifiedValueEur"]), "2000.00");
    assert_eq!(num(&body["sectors"]["coveragePercent"]), "100.00");
    let sector_last = body["sectors"]["slices"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(sector_last["label"], "other");
    assert_eq!(num(&sector_last["valueEur"]), "15.80");
}

#[tokio::test]
async fn profile_refresh_merges_duplicates_replaces_synthetic_collateral_and_resolves_stock_country()
 {
    use std::collections::BTreeSet;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;

    // 1. Yahoo instrument types + stock sector
    for (ticker, kind) in [("ESE.PA", "ETF"), ("ETZ.PA", "ETF"), ("MC.PA", "EQUITY")] {
        Mock::given(method("GET"))
            .and(path(format!("/v8/finance/chart/{ticker}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chart": {"result": [{"meta": {"instrumentType": kind}}], "error": null}
            })))
            .mount(&yahoo)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "MC.PA"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "quotes": [{"symbol": "MC.PA", "sector": "Consumer Cyclical"}]
        })))
        .mount(&yahoo)
        .await;

    // 2. Boursorama redirects & composition/quote pages
    for (query, sym) in [
        ("FR0011550185", "1rTESE"),
        ("FR0011550193", "1rTETZ"),
        ("LU0908500753", "1rTMEUD"),
        ("MC", "1rPMC"),
    ] {
        Mock::given(method("GET"))
            .and(path("/recherche/"))
            .and(query_param("query", query))
            .respond_with(
                ResponseTemplate::new(302).insert_header("Location", format!("/cours/{sym}/")),
            )
            .mount(&boursorama)
            .await;
    }

    // ESE: synthetic swap (TRS line filtered out) + duplicate French sector labels
    let ese_html = r#"
        <div>Date du portefeuille : 31/10/2026</div>
        <script>
        {"id":"regional","amChartData":[{"name":"Etats-Unis","value":99.52}]}
        {"id":"sector","amChartData":[
            {"name":"Technologie","value":38.24},
            {"name":"Finance","value":12.03},
            {"name":"Biens de consommation cycliques","value":9.19},
            {"name":"Biens de consommation cycliques","value":4.88},
            {"name":"Finance","value":1.80}
        ]}
        </script>
        <table><tr><td class="c-table-gauge__cell--header">TRS S&amp;P 500 NR USD</td><td data-gauge-current-step="100"></td></tr></table>
    "#;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/1rTESE/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ese_html))
        .mount(&boursorama)
        .await;

    // ETZ: synthetic ETF whose Boursorama page leaks its EU collateral basket (53% Finance, 0% UK)
    let etz_collateral_html = r#"
        <div>Date du portefeuille : 31/10/2026</div>
        <script>
        {"id":"regional","amChartData":[{"name":"France","value":26.59},{"name":"Pays-Bas","value":26.30}]}
        {"id":"sector","amChartData":[{"name":"Finance","value":53.11},{"name":"Produits industriels","value":18.20}]}
        </script>
        <table><tr><td class="c-table-gauge__cell--header">Allianz SE</td><td data-gauge-current-step="9.93"></td></tr></table>
    "#;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/1rTETZ/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(etz_collateral_html))
        .mount(&boursorama)
        .await;

    // Physical STOXX Europe 600 proxy (LU0908500753): real index exposure with UK & Switzerland
    let stoxx_proxy_html = r#"
        <div>Date du portefeuille : 31/10/2026</div>
        <script>
        {"id":"regional","amChartData":[{"name":"Royaume-Uni","value":21.79},{"name":"Suisse","value":15.33},{"name":"France","value":13.51}]}
        {"id":"sector","amChartData":[{"name":"Finance","value":24.70},{"name":"Produits industriels","value":18.57},{"name":"Santé","value":13.61}]}
        </script>
        <table><tr><td class="c-table-gauge__cell--header">ASML Holding NV</td><td data-gauge-current-step="3.73"></td></tr></table>
    "#;
    Mock::given(method("GET"))
        .and(path("/bourse/trackers/cours/composition/1rTMEUD/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(stoxx_proxy_html))
        .mount(&boursorama)
        .await;

    // Stock quote page for MC.PA returning its French ISIN
    let mc_quote_html =
        r#"<script>{"fv_symb_societe":"1rPMC","fv_code_isin":"FR0000121014_MC"}</script>"#;
    Mock::given(method("GET"))
        .and(path("/cours/1rPMC/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(mc_quote_html))
        .mount(&boursorama)
        .await;

    // 3. justETF profiles (both synthetic); ESE's top-4 names Finance (~13 %) so Boursorama's
    // duplicate "Finance" (12.03 / 1.80) disambiguates into financial_services + real_estate,
    // while "Biens de consommation cycliques" (not in justETF's top-4) routes to "other".
    let ese_justetf = r#"
        <span data-testid="etf-profile-header_isin-value">FR0011550185</span>
        <div data-testid="tl_etf-basics_value_replication">Synthetic</div>
        <div data-testid="tl_etf-basics_value_index-name">S&amp;P 500®</div>
        <div data-testid="tl_etf-basics_value_investment-focus">Equity, United States</div>
        <div data-testid="tl_etf-holdings_sectors_value_name">Finance</div>
        <div data-testid="tl_etf-holdings_sectors_value_percentage">13.00%</div>
    "#;
    Mock::given(method("GET"))
        .and(path("/en/etf-profile.html"))
        .and(query_param("isin", "FR0011550185"))
        .respond_with(ResponseTemplate::new(200).set_body_string(ese_justetf))
        .mount(&justetf)
        .await;

    let etz_justetf = r#"
        <span data-testid="etf-profile-header_isin-value">FR0011550193</span>
        <div data-testid="tl_etf-basics_value_replication">Synthetic</div>
        <div data-testid="tl_etf-basics_value_index-name">STOXX® Europe 600</div>
        <div data-testid="tl_etf-basics_value_investment-focus">Equity, Europe</div>
        <div data-testid="tl_etf-holdings_countries_value_name">United Kingdom</div>
        <div data-testid="tl_etf-holdings_countries_value_percentage">21.96%</div>
        <div data-testid="tl_etf-holdings_sectors_value_name">Finance</div>
        <div data-testid="tl_etf-holdings_sectors_value_percentage">27.26%</div>
    "#;
    Mock::given(method("GET"))
        .and(path("/en/etf-profile.html"))
        .and(query_param("isin", "FR0011550193"))
        .respond_with(ResponseTemplate::new(200).set_body_string(etz_justetf))
        .mount(&justetf)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    for (ticker, isin) in [
        ("ESE.PA", Some("FR0011550185")),
        ("ETZ.PA", Some("FR0011550193")),
        ("MC.PA", None),
    ] {
        holding(&app, pea, ticker, "1", None).await;
        price(&app, ticker, "1000").await;
        if let Some(code) = isin {
            sql(
                &app,
                &format!(
                    "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
                     VALUES ('{ticker}', 'UNKNOWN', '{code}', 'NEVER_FETCHED', now(), now())"
                ),
            )
            .await;
        }
    }

    let tickers = BTreeSet::from(["ESE.PA".to_owned(), "ETZ.PA".to_owned(), "MC.PA".to_owned()]);
    let refreshed = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &tickers, 10)
        .await;
    assert_eq!(refreshed, 3);

    // ESE disambiguated duplicate "Finance" (12.03 -> financial_services, 1.80 -> real_estate)
    // via justETF's top-4, and routed un-disambiguated "Biens de consommation cycliques" (9.19 +
    // 4.88 = 14.07) to "other" instead of summing them into consumer_cyclical.
    let ese_sectors: Vec<(String, String)> = picsou::db::query_as(
        "SELECT s.label, s.percent::text FROM security_composition_slice s \
         JOIN security_profile p ON p.id = s.profile_id \
         WHERE p.ticker = 'ESE.PA' AND s.kind = 'SECTOR' ORDER BY s.label",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert!(
        ese_sectors
            .iter()
            .any(|(l, p)| l == "financial_services" && p.starts_with("12.03")),
        "{ese_sectors:?}"
    );
    assert!(
        ese_sectors
            .iter()
            .any(|(l, p)| l == "real_estate" && p.starts_with("1.80")),
        "{ese_sectors:?}"
    );
    assert!(
        ese_sectors
            .iter()
            .any(|(l, p)| l == "other" && p.starts_with("14.07")),
        "{ese_sectors:?}"
    );
    assert!(
        !ese_sectors.iter().any(|(l, _)| l == "consumer_cyclical"),
        "{ese_sectors:?}"
    );

    // ETZ replaced the 53% Finance EU collateral basket with the STOXX 600 physical proxy (24.70% Finance, UK + CH).
    let etz_fin: String = picsou::db::query_scalar(
        "SELECT s.percent::text FROM security_composition_slice s \
         JOIN security_profile p ON p.id = s.profile_id \
         WHERE p.ticker = 'ETZ.PA' AND s.kind = 'SECTOR' AND s.label = 'financial_services'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(etz_fin.starts_with("24.70"), "got {etz_fin}");
    let etz_gb: Option<String> = picsou::db::query_scalar(
        "SELECT s.percent::text FROM security_composition_slice s \
         JOIN security_profile p ON p.id = s.profile_id \
         WHERE p.ticker = 'ETZ.PA' AND s.kind = 'COUNTRY' AND s.label = 'GB'",
    )
    .fetch_optional(&app.state.db)
    .await
    .unwrap();
    assert!(etz_gb.is_some(), "STOXX 600 must include GB exposure");

    // MC.PA resolved BOTH sector (Yahoo) and country (Boursorama ISIN FR0000121014 -> FR).
    let mc: (Option<String>, Option<String>) = picsou::db::query_as(
        "SELECT sector_key, country_key FROM security_profile WHERE ticker = 'MC.PA'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        mc,
        (Some("consumer_cyclical".to_owned()), Some("FR".to_owned()))
    );

    // Diversification over the whole portfolio is 100% classified with zero unclassified amount.
    let body = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&body["totalValueEur"]), "3000.00");
    assert_eq!(num(&body["classifiedValueEur"]), "3000.00");
    assert_eq!(num(&body["unclassifiedValueEur"]), "0.00");
    assert_eq!(num(&body["coveragePercent"]), "100.00");
    assert_eq!(body["unclassified"], json!([]));
}

#[tokio::test]
async fn diversification_enforces_floor_preserves_explicit_other_and_excludes_other_from_herfindahl()
 {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let pea = simple(&app, alice, "PEA", "0").await;
    holding(&app, pea, "FLOOR_ETF", "1", None).await;
    holding(&app, pea, "EXPL_ETF", "1", None).await;
    holding(&app, pea, "HERF_ETF", "1", None).await;
    for ticker in ["FLOOR_ETF", "EXPL_ETF", "HERF_ETF"] {
        price(&app, ticker, "1000").await;
    }
    sql(
        &app,
        "INSERT INTO security_profile (id, ticker, asset_type, status) VALUES \
         (20, 'FLOOR_ETF', 'ETF', 'OK'), \
         (21, 'EXPL_ETF', 'ETF', 'OK'), \
         (22, 'HERF_ETF', 'ETF', 'OK');
         INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (20, 'SECTOR', 'technology', 30.000), (20, 'COUNTRY', 'US', 30.000), \
         (21, 'SECTOR', 'technology', 99.100), (21, 'SECTOR', 'other', 0.900), \
         (21, 'COUNTRY', 'US', 99.100), (21, 'COUNTRY', 'other', 0.900), \
         (22, 'SECTOR', 'technology', 50.000), (22, 'SECTOR', 'healthcare', 20.000), \
         (22, 'COUNTRY', 'US', 100.000)",
    )
    .await;

    let body = get_json(&client, "/api/analysis/diversification").await;
    // FLOOR_ETF only published 30 % (< 50 % floor): 700 EUR stays unclassified (NOT "other") and
    // FLOOR_ETF appears in the unclassified list.
    assert_eq!(num(&body["totalValueEur"]), "3000.00");
    assert_eq!(num(&body["sectors"]["classifiedValueEur"]), "2300.00");
    assert_eq!(num(&body["countries"]["classifiedValueEur"]), "2300.00");
    assert_eq!(num(&body["unclassifiedValueEur"]), "700.00");
    let unclassified = body["unclassified"].as_array().unwrap();
    assert_eq!(unclassified.len(), 1);
    assert_eq!(unclassified[0]["ticker"], "FLOOR_ETF");
    assert_eq!(unclassified[0]["sectorMissing"], true);
    assert_eq!(unclassified[0]["countryMissing"], true);

    // EXPL_ETF's 99.10 % + explicit 0.90 % "other" was NOT normalized to 100 % US:
    // US gets 300 (FLOOR) + 991 (EXPL) + 1000 (HERF) = 2291.00, other gets 9.00.
    assert_eq!(num(&slice(&body["countries"], "US")["valueEur"]), "2291.00");
    assert_eq!(num(&slice(&body["countries"], "other")["valueEur"]), "9.00");
    // Excluding "other" from Herfindahl: countries has ONLY one named slice ("US"), so
    // effectiveCount must be exactly 1.00 (not inflated by the "other" bucket).
    assert_eq!(num(&body["countries"]["effectiveCount"]), "1.00");
}

#[tokio::test]
async fn profile_refresh_prioritizes_never_fetched_preserves_ok_on_429_and_skips_boursorama_for_supranational_isin()
 {
    use std::collections::BTreeSet;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;

    // 1. Priority test: NEVER_FETCHED (ZNEW) must be picked before expired OK (AOLD) when limit = 1.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ZNEW"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{"meta": {"instrumentType": "EQUITY"}}], "error": null}
        })))
        .mount(&yahoo)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "ZNEW"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "quotes": [{"symbol": "ZNEW", "sector": "Technology"}]
        })))
        .mount(&yahoo)
        .await;
    // ZNEW carries a supranational ISIN (XS…): Boursorama must NOT be called at all.
    Mock::given(method("GET"))
        .and(path("/recherche/"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&boursorama)
        .await;

    // 2. 429 error on an existing expired OK profile (AOLD) must preserve status = 'OK' and asset_type = 'ETF'.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/AOLD"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
        .mount(&yahoo)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;

    let expired = app.state.clock.now() - chrono::Duration::days(45);
    picsou::db::query(
        "INSERT INTO security_profile (id, ticker, asset_type, isin, sector_key, country_key, status, refreshed_at, created_at, updated_at) VALUES \
         (101, 'AOLD', 'ETF', NULL, NULL, NULL, 'OK', $1, $1, $1), \
         (102, 'ZNEW', 'UNKNOWN', 'XS1234567890', NULL, NULL, 'NEVER_FETCHED', NULL, $1, $1)",
    )
    .bind(expired)
    .execute(&app.state.db)
    .await
    .unwrap();
    picsou::db::query(
        "INSERT INTO security_composition_slice (profile_id, kind, label, percent) VALUES \
         (101, 'COUNTRY', 'US', 100.000)",
    )
    .execute(&app.state.db)
    .await
    .unwrap();

    // Limit = 1 -> must pick ZNEW (never fetched) over AOLD (alphabetically first, expired OK).
    let tickers = BTreeSet::from(["AOLD".to_owned(), "ZNEW".to_owned()]);
    let refreshed = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &tickers, 1)
        .await;
    assert_eq!(refreshed, 1);
    let z_new: (String, String, Option<String>, Option<String>) = picsou::db::query_as(
        "SELECT asset_type, status, sector_key, country_key FROM security_profile WHERE ticker = 'ZNEW'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        z_new,
        (
            "STOCK".to_owned(),
            "OK".to_owned(),
            Some("technology".to_owned()),
            None
        )
    );

    // Now refresh AOLD -> Yahoo returns 429; AOLD must keep status='OK', asset_type='ETF', and its slice.
    let refreshed_old = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["AOLD".to_owned()]), 1)
        .await;
    assert_eq!(refreshed_old, 0);
    let a_old: (String, String, Option<chrono::DateTime<chrono::Utc>>) = picsou::db::query_as(
        "SELECT asset_type, status, refreshed_at FROM security_profile WHERE ticker = 'AOLD'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(a_old.0, "ETF");
    assert_eq!(a_old.1, "OK");
    assert_eq!(a_old.2, Some(expired));
    let slice_count: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM security_composition_slice WHERE profile_id = 101",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(slice_count, 1);
}

#[tokio::test]
async fn profile_refresh_on_yahoo_429_does_not_freeze_new_never_fetched_or_existing_non_ok_profiles()
 {
    use std::collections::BTreeSet;
    use std::time::Duration;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;

    // Each ticker hits Yahoo 429 (Retry-After: 60) once, then succeeds on retry after cooldown.
    for ticker in ["BRANDNEW", "PRESEED", "OLDNODATA"] {
        Mock::given(method("GET"))
            .and(path(format!("/v8/finance/chart/{ticker}")))
            .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&yahoo)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/v8/finance/chart/{ticker}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "chart": {"result": [{"meta": {"instrumentType": "EQUITY"}}], "error": null}
            })))
            .mount(&yahoo)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/finance/search"))
            .and(query_param("q", ticker))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "quotes": [{"symbol": ticker, "sector": "Technology"}]
            })))
            .mount(&yahoo)
            .await;
    }

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;

    let expired = app.state.clock.now() - chrono::Duration::days(45);
    picsou::db::query(
        "INSERT INTO security_profile \
         (id, ticker, asset_type, isin, status, last_error, last_attempt_at, refreshed_at, created_at, updated_at) VALUES \
         (201, 'PRESEED', 'UNKNOWN', NULL, 'NEVER_FETCHED', NULL, NULL, NULL, $1, $1), \
         (202, 'OLDNODATA', 'UNKNOWN', NULL, 'NO_DATA', NULL, $1, $1, $1, $1)",
    )
    .bind(expired)
    .execute(&app.state.db)
    .await
    .unwrap();

    // 1. Brand-new ticker (no row in security_profile) hits 429 -> nothing is written, returns 0.
    let n1 = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["BRANDNEW".to_owned()]), 10)
        .await;
    assert_eq!(n1, 0);
    let new_count: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM security_profile WHERE ticker = 'BRANDNEW'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        new_count, 0,
        "429 must not insert a NO_DATA row for a brand-new ticker"
    );

    // Advance past the 60s cooldown -> InsightCache did not cache UNKNOWN, so retry resolves OK!
    app.clock.advance(Duration::from_secs(61));
    let n1_retry = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["BRANDNEW".to_owned()]), 10)
        .await;
    assert_eq!(n1_retry, 1);
    let brandnew: (String, String, Option<String>) = picsou::db::query_as(
        "SELECT asset_type, status, sector_key FROM security_profile WHERE ticker = 'BRANDNEW'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        brandnew,
        (
            "STOCK".to_owned(),
            "OK".to_owned(),
            Some("technology".to_owned())
        )
    );

    type ProfileRow = (
        String,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
        Option<chrono::DateTime<chrono::Utc>>,
    );

    // 2. Existing NEVER_FETCHED row hits 429 -> row stays untouched (still NEVER_FETCHED, NULL timestamps).
    let n2 = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["PRESEED".to_owned()]), 10)
        .await;
    assert_eq!(n2, 0);
    let pre_seed: ProfileRow = picsou::db::query_as(
        "SELECT status, last_error, last_attempt_at, refreshed_at FROM security_profile WHERE ticker = 'PRESEED'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(pre_seed, ("NEVER_FETCHED".to_owned(), None, None, None));

    // After cooldown expires, PRESEED retries and resolves to OK.
    app.clock.advance(Duration::from_secs(61));
    let n2_retry = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["PRESEED".to_owned()]), 10)
        .await;
    assert_eq!(n2_retry, 1);

    // 3. Existing non-OK row (NO_DATA) hits 429 -> marked FAILED with last_error='rate limited'
    //    and last_attempt_at = now, while keeping refreshed_at untouched (NOT frozen for 30 days).
    let attempt_at = app.state.clock.now();
    let n3 = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["OLDNODATA".to_owned()]), 10)
        .await;
    assert_eq!(n3, 0);
    let old_nodata: ProfileRow = picsou::db::query_as(
        "SELECT status, last_error, last_attempt_at, refreshed_at FROM security_profile WHERE ticker = 'OLDNODATA'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        old_nodata,
        (
            "FAILED".to_owned(),
            Some("rate limited".to_owned()),
            Some(attempt_at),
            Some(expired),
        )
    );

    // After the 3-day failure backoff (well before 30 days), OLDNODATA is due and resolves to OK.
    app.clock.advance(Duration::from_secs(4 * 24 * 3600));
    let n3_retry = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["OLDNODATA".to_owned()]), 10)
        .await;
    assert_eq!(n3_retry, 1);
    let old_nodata_after: (String, Option<String>) = picsou::db::query_as(
        "SELECT status, last_error FROM security_profile WHERE ticker = 'OLDNODATA'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(old_nodata_after, ("OK".to_owned(), None));
}

#[tokio::test]
async fn profile_refresh_classifies_a_share_held_under_its_isin() {
    use std::collections::BTreeSet;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;

    // The line's ticker is its ISIN (#1102): there is no symbol to chart, and no fund publishes a
    // composition for a share. Yahoo indexes the share's own listing under the ISIN.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/FR0000121014"))
        .respond_with(ResponseTemplate::new(404))
        .expect(0)
        .mount(&yahoo)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "FR0000121014"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "quotes": [{
                "symbol": "MC.PA",
                "quoteType": "EQUITY",
                "isYahooFinance": true,
                "sector": "Consumer Cyclical"
            }]
        })))
        // One answer says what the line is and gives its sector: asking again could fail and
        // leave a share without the sector that was just read.
        .expect(1)
        .mount(&yahoo)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;

    let refreshed = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(
            &app.state.db,
            &BTreeSet::from(["FR0000121014".to_owned()]),
            1,
        )
        .await;
    assert_eq!(refreshed, 1);
    let profile: (
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = picsou::db::query_as(
        "SELECT asset_type, status, sector_key, country_key, isin FROM security_profile \
         WHERE ticker = 'FR0000121014'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        profile,
        (
            "STOCK".to_owned(),
            "OK".to_owned(),
            Some("consumer_cyclical".to_owned()),
            Some("FR".to_owned()),
            Some("FR0000121014".to_owned())
        )
    );
}

#[tokio::test]
async fn profile_refresh_classifies_a_share_whose_ticker_yahoo_does_not_chart_by_its_isin() {
    use std::collections::BTreeSet;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;
    // A broker's own code: Yahoo neither charts it nor indexes it, but the ISIN is known.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/LVMHX"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&yahoo)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "FR0000121014"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "quotes": [{
                "symbol": "MC.PA",
                "quoteType": "EQUITY",
                "isYahooFinance": true,
                "sector": "Consumer Cyclical"
            }]
        })))
        // One answer says what the line is and gives its sector: asking again could fail and
        // leave a share without the sector that was just read.
        .expect(1)
        .mount(&yahoo)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;
    picsou::db::query(
        "INSERT INTO security_profile (ticker, asset_type, isin, status, created_at, updated_at) \
         VALUES ('LVMHX', 'UNKNOWN', 'FR0000121014', 'NEVER_FETCHED', $1, $1)",
    )
    .bind(app.state.clock.now())
    .execute(&app.state.db)
    .await
    .unwrap();

    let refreshed = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(&app.state.db, &BTreeSet::from(["LVMHX".to_owned()]), 1)
        .await;
    assert_eq!(refreshed, 1);
    let profile: (String, String, Option<String>, Option<String>) = picsou::db::query_as(
        "SELECT asset_type, status, sector_key, country_key FROM security_profile \
         WHERE ticker = 'LVMHX'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        profile,
        (
            "STOCK".to_owned(),
            "OK".to_owned(),
            Some("consumer_cyclical".to_owned()),
            Some("FR".to_owned())
        )
    );
}

#[tokio::test]
async fn profile_refresh_leaves_a_new_line_held_under_its_isin_untouched_on_a_yahoo_429() {
    use std::collections::BTreeSet;
    use wiremock::matchers::query_param;

    let yahoo = MockServer::start().await;
    let boursorama = MockServer::start().await;
    let justetf = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "FR0000121014"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "60"))
        .mount(&yahoo)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .env("BOURSORAMA_BASE_URL", boursorama.uri())
        .env("JUSTETF_BASE_URL", justetf.uri())
        .spawn()
        .await;

    let refreshed = app
        .state
        .accounts
        .analysis
        .profile_runner
        .refresh_stale(
            &app.state.db,
            &BTreeSet::from(["FR0000121014".to_owned()]),
            1,
        )
        .await;
    assert_eq!(refreshed, 0);
    // The search by ISIN arms the cooldown like any other Yahoo call: no NO_DATA row is written,
    // so the line is looked up again as soon as the cooldown clears.
    let rows: i64 = picsou::db::query_scalar(
        "SELECT count(*) FROM security_profile WHERE ticker = 'FR0000121014'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn analysis_endpoints_never_fetch_crypto_logos_and_batch_property_debts() {
    let coingecko = MockServer::start().await;
    // Before this fix, pyramid and projection called holdings_of -> logos_for -> CoinGecko::logo_urls
    // on every CRYPTO account even though analysis discards logos completely.
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&coingecko)
        .await;

    let app = TestApp::builder()
        .with_admin()
        .env("COINGECKO_BASE_URL", coingecko.uri())
        .spawn()
        .await;
    let (member_id, client) = signed_in(&app, "alice").await;

    let crypto = simple(&app, member_id, "CRYPTO", "0").await;
    holding(&app, crypto, "BTC", "0.5", None).await;
    price(&app, "BTC", "60000").await;

    let pea = simple(&app, member_id, "PEA", "0").await;
    holding(&app, pea, "CW8", "10", None).await;
    price(&app, "CW8", "500").await;

    let house = simple(&app, member_id, "REAL_ESTATE", "300000").await;
    let loan_a = simple(&app, member_id, "LOAN", "70000").await;
    let loan_b = simple(&app, member_id, "LOAN", "30000").await;
    sql(
        &app,
        &format!(
            "INSERT INTO debt (account_id, member_id, borrowed_amount, linked_account_id) VALUES \
             ({loan_a}, {member_id}, 100000, {house}), \
             ({loan_b}, {member_id}, 50000, {house}); \
             INSERT INTO goal (id, member_id, name, type, monthly_amount) VALUES \
             (901, {member_id}, 'DCA PEA', 'RECURRING_INVESTMENT', 300), \
             (902, {member_id}, 'DCA Crypto', 'RECURRING_INVESTMENT', 100); \
             INSERT INTO goal_account (goal_id, account_id) VALUES \
             (901, {pea}), (902, {crypto})"
        ),
    )
    .await;

    let pyramid = get_json(&client, "/api/analysis/pyramid").await;
    assert_eq!(num(&pyramid["totalAssetsEur"]), "235000.00");
    assert_eq!(num(&pyramid["score"]["loanToValue"]), "33.33");
    assert_eq!(dec(&tier(&pyramid, "CRYPTO")["valueEur"]), d("30000.00"));

    let div = get_json(&client, "/api/analysis/diversification").await;
    assert_eq!(num(&div["totalValueEur"]), "5000.00");

    let proj = get_json(&client, "/api/analysis/projection?years=10").await;
    assert_eq!(proj["years"], 10);
    assert_eq!(num(&proj["monthlyInflowEur"]), "400.00");
}

/// 50 dollars received have nothing in common with 50 euros spent but the digits.
#[tokio::test]
async fn a_credit_in_another_currency_is_not_the_other_leg_of_a_transfer() {
    let app = TestApp::with_admin().await;
    let (alice, client) = signed_in(&app, "alice").await;
    let euros = simple(&app, alice, "CHECKING", "0").await;
    let dollars = simple(&app, alice, "CHECKING", "0").await;
    sql(
        &app,
        &format!(
            "INSERT INTO transaction (account_id, date, description, amount, native_currency) VALUES \
             ({euros}, '2025-12-10', 'Courses', -50, 'EUR'), \
             ({dollars}, '2025-12-11', 'Refund', 50, 'USD')"
        ),
    )
    .await;
    let estimate = get_json(&client, "/api/analysis/essential-expenses/estimate").await;
    assert_eq!(estimate["excludedTransferCount"], 0, "{estimate}");
    assert_eq!(num(&estimate["estimate"]), "50.00");
}
