use super::*;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn cognito_login_refresh_revocation_rate_limit_and_challenge() {
    let mock = MockServer::start().await;
    let client = http_client();

    // Login sends application/x-amz-json-1.1 (never overwritten to application/json).
    Mock::given(method("POST"))
        .and(header("content-type", COGNITO_CONTENT_TYPE))
        .and(header("x-amz-target", COGNITO_INITIATE_TARGET))
        .and(body_partial_json(json!({
            "AuthFlow": "USER_PASSWORD_AUTH",
            "ClientId": CLIENT_ID,
            "AuthParameters": {"USERNAME": "fixture@example.com", "PASSWORD": "fixture-password"},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AuthenticationResult": {"IdToken": "id-1", "RefreshToken": "refresh-1"}
        })))
        .expect(1)
        .mount(&mock)
        .await;
    let login = authenticate(
        &client,
        &mock.uri(),
        AuthFlow::Login {
            username: "fixture@example.com",
            password: "fixture-password",
        },
    )
    .await
    .unwrap();
    assert_eq!(login.id_token, "id-1");
    assert_eq!(login.refresh_token.as_deref(), Some("refresh-1"));

    // Refresh preserves exact Cognito Content-Type and handles non-rotating refresh tokens.
    mock.reset().await;
    Mock::given(method("POST"))
        .and(header("content-type", COGNITO_CONTENT_TYPE))
        .and(header("x-amz-target", COGNITO_INITIATE_TARGET))
        .and(body_partial_json(json!({
            "AuthFlow": "REFRESH_TOKEN_AUTH",
            "ClientId": CLIENT_ID,
            "AuthParameters": {"REFRESH_TOKEN": "refresh-1"},
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "AuthenticationResult": {"IdToken": "id-2"}
        })))
        .expect(1)
        .mount(&mock)
        .await;
    let refreshed = authenticate(
        &client,
        &mock.uri(),
        AuthFlow::Refresh {
            refresh_token: "refresh-1",
        },
    )
    .await
    .unwrap();
    assert_eq!(refreshed.id_token, "id-2");
    assert!(refreshed.refresh_token.is_none());

    // Wrong credentials on login -> INVALID_CREDENTIALS (422); on refresh -> REAUTH_REQUIRED (422).
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "NotAuthorizedException"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Login {
                username: "fixture@example.com",
                password: "wrong",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_INVALID_CREDENTIALS
    ));
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Refresh {
                refresh_token: "revoked",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_REAUTH_REQUIRED
    ));

    // Cognito throttling -> RATE_LIMITED (429), not REAUTH_REQUIRED.
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "__type": "TooManyRequestsException"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Refresh {
                refresh_token: "refresh-1",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::TOO_MANY_REQUESTS,
            code,
            ..
        }) if code == CODE_RATE_LIMITED
    ));

    // Unsupported Cognito MFA/challenge -> AUTH_CHALLENGE (422).
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ChallengeName": "SMS_MFA"
        })))
        .mount(&mock)
        .await;
    assert!(matches!(
        authenticate(
            &client,
            &mock.uri(),
            AuthFlow::Login {
                username: "fixture@example.com",
                password: "fixture-password",
            },
        )
        .await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_AUTH_CHALLENGE
    ));
}

async fn stub_get(server: &MockServer, route: &str, data: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .and(header("authorization", "Bearer fixture"))
        .respond_with(ResponseTemplate::new(200).set_body_json(data))
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_contract_metadata_and_rejects_incomplete_or_unsupported_portfolios() {
    let client = http_client();
    let contract = Uuid::from_u128(1);
    let pocket = Uuid::from_u128(2);

    // Complete Suravenir assurance-vie contract with metadata.
    let mock = MockServer::start().await;
    stub_get(
        &mock,
        "/v2/contracts",
        json!([{
            "id": contract,
            "partner": "SURAVENIR",
            "fiscalEnvelope": "ASSURANCE_VIE",
            "amountEuros": 12.5,
            "deposits": 10.0,
            "openingDate": "2024-03-15",
            "scheduledPayment": { "montantEuros": 50.0, "periodicite": "MENSUEL" },
            "project": { "label": "Epargne long terme" }
        }]),
    )
    .await;
    stub_get(
        &mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{
            "id": pocket,
            "type": "DISCRETIONARY",
            "status": "USED",
            "outstanding": 12.5,
            "contributionWithdrawal": 10.0
        }]),
    )
    .await;
    stub_get(
        &mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([{
            "isin": " fr0000120271 ",
            "label": "  Synthetic support  ",
            "numberOfShares": 2,
            "sharePrice": 6.25,
            "outstanding": 12.5,
            "date": "2026-01-01"
        }]),
    )
    .await;

    let snapshots = fetch(&client, &mock.uri(), "fixture").await.unwrap();
    assert_eq!(snapshots.len(), 1);
    let snap = &snapshots[0];
    assert_eq!(snap.label.as_deref(), Some("Epargne long terme"));
    assert_eq!(snap.total, Decimal::new(125, 1));
    assert_eq!(snap.invested, Decimal::TEN);
    assert_eq!(snap.paid_in, Some(Decimal::TEN));
    assert_eq!(snap.opened_at, NaiveDate::from_ymd_opt(2024, 3, 15));
    assert_eq!(snap.scheduled_payment_eur, Some(Decimal::new(50, 0)));
    assert_eq!(
        snap.scheduled_payment_cadence,
        Some(RecurringCadence::Monthly)
    );
    assert_eq!(snap.supports[0].isin, "FR0000120271");
    assert_eq!(snap.supports[0].label, "Synthetic support");

    // Missing holdings with non-zero balance -> PORTFOLIO_INCOMPLETE.
    let incomplete_mock = MockServer::start().await;
    stub_get(
        &incomplete_mock,
        "/v2/contracts",
        json!([{"id": contract, "partner": "SURAVENIR", "fiscalEnvelope": "ASSURANCE_VIE", "amountEuros": 12.5}]),
    )
    .await;
    stub_get(
        &incomplete_mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{"id": pocket, "type": "DISCRETIONARY", "status": "USED", "outstanding": 12.5, "contributionWithdrawal": 10}]),
    )
    .await;
    stub_get(
        &incomplete_mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([]),
    )
    .await;
    assert!(matches!(
        fetch(&client, &incomplete_mock.uri(), "fixture").await,
        Err(AppError::Coded { code, .. }) if code == CODE_PORTFOLIO_INCOMPLETE
    ));

    // Unsupported envelope (PEA) -> UNSUPPORTED_CONTRACT (422).
    let unsupported_mock = MockServer::start().await;
    stub_get(
        &unsupported_mock,
        "/v2/contracts",
        json!([{"id": contract, "partner": "CREDIT_AGRICOLE", "fiscalEnvelope": "PEA", "amountEuros": 12.5}]),
    )
    .await;
    assert!(matches!(
        fetch(&client, &unsupported_mock.uri(), "fixture").await,
        Err(AppError::Coded {
            status: StatusCode::UNPROCESSABLE_ENTITY,
            code,
            ..
        }) if code == CODE_UNSUPPORTED_CONTRACT
    ));

    // Sentinel openingDate <= 1900-01-01 is dropped instead of failing ck_account_opened_at.
    let sentinel_mock = MockServer::start().await;
    stub_get(
        &sentinel_mock,
        "/v2/contracts",
        json!([{
            "id": contract,
            "partner": "SURAVENIR",
            "fiscalEnvelope": "ASSURANCE_VIE",
            "amountEuros": 12.5,
            "openingDate": "1900-01-01"
        }]),
    )
    .await;
    stub_get(
        &sentinel_mock,
        &format!("/v2/contracts/{contract}/compartments"),
        json!([{
            "id": pocket,
            "type": "DISCRETIONARY",
            "status": "USED",
            "outstanding": 12.5,
            "contributionWithdrawal": 10.0
        }]),
    )
    .await;
    stub_get(
        &sentinel_mock,
        &format!("/contracts/{contract}/compartments/{pocket}/supports"),
        json!([{
            "isin": "FR0000120271",
            "label": "Synthetic support",
            "numberOfShares": 2,
            "sharePrice": 6.25,
            "outstanding": 12.5,
            "date": "2026-01-01"
        }]),
    )
    .await;
    let sentinel = fetch(&client, &sentinel_mock.uri(), "fixture")
        .await
        .unwrap();
    assert_eq!(sentinel[0].opened_at, None);
}

/// Accrued management fees part the two amounts of a contract by more than cents (#1417).
#[tokio::test]
async fn accrued_fees_do_not_make_a_portfolio_incomplete_but_a_missing_line_does() {
    let client = http_client();
    let (contract, pocket) = (Uuid::from_u128(1), Uuid::from_u128(2));
    // Gross 1000, 994 once 6 of fees are taken: compartment, supports, then the total they give.
    for (estimated, outstanding, lines, expected) in [
        (json!(994), 994, [700, 300], Some(1000)),
        (json!(994), 994, [694, 300], Some(994)),
        (json!(994), 1000, [700, 300], Some(1000)),
        (json!(994), 1000, [694, 300], Some(994)),
        // 6 missing that no stated amount explains.
        (Value::Null, 994, [700, 300], None),
        (Value::Null, 1000, [694, 300], None),
        (json!(994), 994, [690, 300], None),
        (json!(994), 990, [700, 300], None),
        (json!(-6), -6, [700, 300], None),
    ] {
        let case = format!("{estimated} {outstanding} {lines:?}");
        let mock = MockServer::start().await;
        stub_get(
            &mock,
            "/v2/contracts",
            json!([{
                "id": contract, "partner": "SURAVENIR", "fiscalEnvelope": "ASSURANCE_VIE",
                "amountEuros": 1000, "estimatedAmountEuros": estimated
            }]),
        )
        .await;
        stub_get(
            &mock,
            &format!("/v2/contracts/{contract}/compartments"),
            json!([{
                "id": pocket, "type": "DISCRETIONARY", "status": "USED",
                "outstanding": outstanding, "contributionWithdrawal": 900
            }]),
        )
        .await;
        stub_get(
            &mock,
            &format!("/contracts/{contract}/compartments/{pocket}/supports"),
            json!([
                { "isin": "FR0000120271", "label": "Fund A", "numberOfShares": 1,
                  "sharePrice": lines[0], "outstanding": lines[0], "date": "2026-01-01" },
                { "isin": "LU1681043599", "label": "Fund B", "numberOfShares": 1,
                  "sharePrice": lines[1], "outstanding": lines[1], "date": "2026-01-01" }
            ]),
        )
        .await;

        let read = fetch(&client, &mock.uri(), "fixture").await;

        match expected {
            Some(total) => assert_eq!(read.unwrap()[0].total, Decimal::from(total), "{case}"),
            None => assert!(
                matches!(read, Err(AppError::Coded { code, .. }) if code == CODE_PORTFOLIO_INCOMPLETE),
                "{case}"
            ),
        }
    }
}
