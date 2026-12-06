use super::*;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, header, method, path},
};

#[tokio::test]
async fn cognito_login_refresh_and_revocation() {
    let mock = MockServer::start().await;
    for (flow, parameters, answer) in [
        (
            "USER_PASSWORD_AUTH",
            json!({"USERNAME":"fixture","PASSWORD":"fixture"}),
            json!({"IdToken":"id","RefreshToken":"refresh"}),
        ),
        (
            "REFRESH_TOKEN_AUTH",
            json!({"REFRESH_TOKEN":"refresh"}),
            json!({"IdToken":"next"}),
        ),
    ] {
        Mock::given(method("POST"))
            .and(header(
                "X-Amz-Target",
                "AWSCognitoIdentityProviderService.InitiateAuth",
            ))
            .and(body_partial_json(
                json!({"AuthFlow":flow,"ClientId":CLIENT_ID,"AuthParameters":parameters}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"AuthenticationResult":answer})),
            )
            .expect(1)
            .mount(&mock)
            .await;
        let result = initiate(&http().unwrap(), &mock.uri(), flow, parameters)
            .await
            .unwrap();
        assert_eq!(Some(result.id_token.as_str()), answer["IdToken"].as_str());
        assert_eq!(
            result.refresh_token.as_deref(),
            answer["RefreshToken"].as_str()
        );
    }
    mock.reset().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(400).set_body_json(json!({"__type":"NotAuthorizedException"})),
        )
        .mount(&mock)
        .await;
    assert!(
        matches!(initiate(&http().unwrap(), &mock.uri(), "REFRESH_TOKEN_AUTH", json!({"REFRESH_TOKEN":"revoked"})).await, Err(AppError::Coded {code,..}) if code=="REAUTH_REQUIRED")
    );
}

async fn get_stub(server: &MockServer, route: &str, data: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .and(header("Authorization", "Bearer fixture"))
        .respond_with(ResponseTemplate::new(200).set_body_json(data))
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_all_three_resources_and_rejects_missing_holdings() {
    let contract = Uuid::from_u128(1);
    let pocket = Uuid::from_u128(2);
    for complete in [true, false] {
        let mock = MockServer::start().await;
        get_stub(&mock, "/v2/contracts", json!([{"id":contract,"partner":"SURAVENIR","fiscalEnvelope":"ASSURANCE_VIE","amountEuros":12.5}])).await;
        get_stub(&mock, &format!("/v2/contracts/{contract}/compartments"), json!([{"id":pocket,"type":"DISCRETIONARY","status":"USED","outstanding":12.5,"contributionWithdrawal":10}])).await;
        let lines = if complete {
            json!([{"isin":"FR0000120271","label":"Synthetic support","numberOfShares":2,"sharePrice":6.25,"outstanding":12.5,"date":"2026-01-01"}])
        } else {
            json!([])
        };
        get_stub(
            &mock,
            &format!("/contracts/{contract}/compartments/{pocket}/supports"),
            lines,
        )
        .await;
        let result = read_portfolio(&http().unwrap(), &mock.uri(), "fixture").await;
        if complete {
            let snapshots = result.unwrap();
            assert_eq!(snapshots[0].supports[0].isin, "FR0000120271");
            assert_eq!(snapshots[0].total, Decimal::new(125, 1));
            assert_eq!(snapshots[0].invested, Decimal::TEN);
        } else {
            assert!(
                matches!(result, Err(AppError::Coded {code,..}) if code=="PORTFOLIO_INCOMPLETE")
            );
        }
    }
}
