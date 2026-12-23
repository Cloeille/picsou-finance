//! Linxea native sidecar end to end against a wiremock Linxea: login with and without the e-mail
//! code, a wrong password, an untrusted redirect, the portfolio read and an expired session.
//!
//! Every fixture is synthetic: no real account, contract, amount or token.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http::{Method, StatusCode};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use picsou::clock::FixedClock;
use picsou::native_sidecars::NativeSidecars;
use picsou::native_sidecars::linxea::{
    LinxeaConfig, MAX_CODE_ATTEMPTS, MAX_PAGES, MAX_PENDING, NativeLinxea, PENDING_TTL_SECONDS,
    parse_session,
};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tracing_subscriber::fmt::MakeWriter;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const USER_ID: &str = "00000000-0000-4000-8000-0000000000aa";
const CONTRACT_VIE: &str = "00000000-0000-4000-8000-000000000001";
const CONTRACT_PER: &str = "00000000-0000-4000-8000-000000000002";
const DEVICE_COOKIE: &str = ".linxea.remember_device.synthetic";
const CODE: &str = "424242";
const PASSWORD: &str = "pw-synthetic";

struct Upstream {
    /// The OAuth `state` the login sent, echoed on the callback.
    oauth_state: Option<String>,
    codes_sent: usize,
    refresh_count: usize,
    /// The refresh tokens the sidecar sent, in order.
    refresh_tokens_sent: Vec<String>,
    /// How many operations requests reached Linxea.
    operations_requests: usize,
    /// Where the authorize hop sends the login, overriding the normal flow.
    authorize_location: Option<String>,
    refresh_refused: bool,
    /// What Linxea says is left after a wrong code.
    remaining_attempts: i64,
    /// An API path suffix answered with this status instead of its page.
    api_failure: Option<(&'static str, u16)>,
    /// The contract list's pages, served in place of the single default page.
    contract_pages: Vec<Value>,
    /// The code check's answer, in place of the normal one.
    verify_answer: Option<(u16, Value)>,
    expire_during_verification: Option<Arc<FixedClock>>,
    /// Told that the code check started; its answer then takes a moment.
    verification_started: Option<Arc<Notify>>,
    /// The status of the code request, in place of 200.
    send_code_status: u16,
    /// How long every operations page takes.
    operations_delay: Duration,
}

impl Default for Upstream {
    fn default() -> Self {
        Self {
            oauth_state: None,
            codes_sent: 0,
            refresh_count: 0,
            refresh_tokens_sent: Vec::new(),
            operations_requests: 0,
            authorize_location: None,
            refresh_refused: false,
            remaining_attempts: 2,
            api_failure: None,
            contract_pages: Vec::new(),
            verify_answer: None,
            expire_during_verification: None,
            verification_started: None,
            send_code_status: 200,
            operations_delay: Duration::ZERO,
        }
    }
}

struct FakeLinxea {
    base: String,
    state: Arc<Mutex<Upstream>>,
}

fn access_token() -> String {
    let claims = URL_SAFE_NO_PAD.encode(json!({ "sub": USER_ID }).to_string());
    format!("e30.{claims}.sig")
}

fn page(items: Value) -> Value {
    let count = items.as_array().map_or(0, Vec::len);
    json!({ "page": 1, "itemsPerPage": 100, "count": count, "totalItemCount": count,
            "totalPageCount": 1, "items": items })
}

fn redirect(location: &str) -> ResponseTemplate {
    ResponseTemplate::new(302).insert_header("location", location)
}

fn contract(id: &str, product: &str, balance: Value) -> Value {
    json!({ "contractId": id, "productKey": product, "productName": format!("Synthetic {product}"),
            "productProviderKey": "Insurer", "effectiveDate": "2024-02-01T00:00:00", "isActive": true,
            "detail": { "contractTypeCode": "SavingInsurance", "balanceAmount": balance,
                        "balanceDate": "2026-12-04", "totalInvestmentAmount": 1000,
                        "totalWithdrawalAmount": 0, "lossGainAmount": 50 } })
}

impl Respond for FakeLinxea {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut st = self.state.lock().unwrap();
        let path = request.url.path();
        let query = |key: &str| {
            request
                .url
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let body = String::from_utf8_lossy(&request.body).into_owned();
        let has_device = request
            .headers
            .get("cookie")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.contains(DEVICE_COOKIE));
        let callback = |state: &Upstream| {
            format!(
                "{}/authentification/callback?code=auth-code&state={}",
                self.base,
                state.oauth_state.clone().unwrap_or_default()
            )
        };
        match (request.method.as_str(), path) {
            ("POST", "/idp/connect/authorize") => {
                if !body.contains(&format!("password={PASSWORD}")) {
                    return redirect(&format!(
                        "{}/authentification?error=access_denied&error_description=bad&state=x",
                        self.base
                    ));
                }
                st.oauth_state = query("state");
                // The real server answers with a relative location back to itself.
                redirect(&format!("/idp/connect/authorize?{}", request.url.query().unwrap_or("")))
            }
            ("GET", "/idp/connect/authorize") => {
                if let Some(location) = &st.authorize_location {
                    return redirect(location);
                }
                if has_device {
                    return redirect(&callback(&st));
                }
                redirect(&format!(
                    "{}/authentification/mfa-verification?mfa_verification_token=mfa-token&mfa_type=Email&expires_at=1",
                    self.base
                ))
            }
            ("POST", "/idp/mfa/email/send-verification-code") => {
                if st.send_code_status != 200 {
                    return ResponseTemplate::new(st.send_code_status);
                }
                st.codes_sent += 1;
                ResponseTemplate::new(200).set_body_json(json!({ "cooldownUntil": null, "sentTo": "m***@example.org" }))
            }
            ("POST", "/idp/mfa/verify/complete") => {
                if let Some(clock) = st.expire_during_verification.take() {
                    clock.advance(Duration::from_secs(PENDING_TTL_SECONDS));
                }
                if let Some((status, answer)) = &st.verify_answer {
                    let response = ResponseTemplate::new(*status)
                        .insert_header("set-cookie", format!("{DEVICE_COOKIE}=device-value; path=/"));
                    return response.set_body_json(answer);
                }
                let sent: Value = serde_json::from_str(&body).unwrap();
                if sent["code"] != CODE || sent["rememberDevice"] != true {
                    let refused = ResponseTemplate::new(200).set_body_json(
                        json!({ "verified": false, "remainingAttempts": st.remaining_attempts }),
                    );
                    return match st.verification_started.take() {
                        Some(started) => {
                            started.notify_one();
                            refused.set_delay(Duration::from_millis(300))
                        }
                        None => refused,
                    };
                }
                ResponseTemplate::new(200)
                    .insert_header("set-cookie", format!("{DEVICE_COOKIE}=device-value; path=/"))
                    .set_body_json(json!({ "verified": true, "redirectUri": "/idp/connect/authorize/callback" }))
            }
            ("GET", "/idp/connect/authorize/callback") => redirect(&callback(&st)),
            ("POST", "/idp/connect/token") => {
                if body.contains("grant_type=refresh_token") {
                    if st.refresh_refused {
                        return ResponseTemplate::new(400).set_body_json(json!({ "error": "invalid_grant" }));
                    }
                    if let Some((_, sent)) = url::form_urlencoded::parse(body.as_bytes())
                        .find(|(k, _)| k == "refresh_token")
                    {
                        st.refresh_tokens_sent.push(sent.into_owned());
                    }
                    st.refresh_count += 1;
                }
                ResponseTemplate::new(200).set_body_json(json!({
                    "access_token": access_token(),
                    "refresh_token": format!("refresh-{}", st.refresh_count),
                    "expires_in": 300, "token_type": "Bearer",
                }))
            }
            ("GET", p) if st.api_failure.is_some_and(|(suffix, _)| p.starts_with("/api") && p.ends_with(suffix)) => {
                ResponseTemplate::new(st.api_failure.unwrap().1)
            }
            ("GET", p) if p == format!("/api/users/{USER_ID}/contracts") => {
                let all = [
                    contract(CONTRACT_VIE, "LinxeaVie", json!(1000)),
                    contract(CONTRACT_PER, "LinxeaSpiritPER", json!(500.5)),
                ];
                if st.contract_pages.is_empty() {
                    return ResponseTemplate::new(200).set_body_json(page(json!(all)));
                }
                let n: usize = query("page").unwrap().parse().unwrap();
                let mut body = st.contract_pages[n - 1].clone();
                // A page names the contracts by index into the two synthetic ones.
                if let Some(picks) = body["items"].as_array() {
                    let items: Vec<_> = picks.iter().map(|i| all[i.as_u64().unwrap() as usize].clone()).collect();
                    body["items"] = json!(items);
                }
                ResponseTemplate::new(200).set_body_json(body)
            }
            ("GET", p) if p.ends_with("/allocations") => {
                let items = if p.contains(CONTRACT_VIE) {
                    json!([{ "securityCode": "FR0000000001", "shareCount": 10, "shareQuotation": 100,
                             "totalAmount": 1000, "unitPriceDate": "2026-12-03" }])
                } else {
                    json!([
                        { "securityCode": "EUROFUNDXX", "shareCount": 2, "shareQuotation": 100, "totalAmount": 200.5 },
                        { "securityCode": "FR0000000002", "shareCount": 1, "shareQuotation": 300, "totalAmount": 300 },
                    ])
                };
                ResponseTemplate::new(200).set_body_json(page(items))
            }
            ("GET", p) if p.ends_with("/securities/informations") => ResponseTemplate::new(200)
                .set_body_json(page(json!([
                    { "securityCode": "EUROFUNDXX", "securityDetails": { "name": "Fonds euros", "categoryCode": "FONDS_EURO", "typeCode": "FONDS_EURO" } },
                    { "securityCode": "FR0000000001", "securityDetails": { "name": "Equity fund", "categoryCode": "STOCK", "typeCode": "OPCVM" } },
                ]))),
            ("GET", p) if p.ends_with("/balance-entries") => ResponseTemplate::new(200)
                .set_body_json(page(json!([{ "balanceDate": "2026-11-30", "balanceAmount": 990 }]))),
            ("GET", p) if p.ends_with("/operations") && { st.operations_requests += 1; true } => ResponseTemplate::new(200).set_delay(st.operations_delay).set_body_json(page(json!([
                { "operationId": "op-1", "date": "2026-11-02T00:00:00", "amount": 100,
                  "operationCategoryCode": "SCHEDULED_PAYMENTS", "label": "Versement libre programmé" }
            ]))),
            _ => ResponseTemplate::new(404),
        }
    }
}

async fn linxea() -> (MockServer, NativeLinxea, Arc<Mutex<Upstream>>) {
    linxea_with(|c| c).await
}

async fn linxea_with(
    customize: impl FnOnce(LinxeaConfig) -> LinxeaConfig,
) -> (MockServer, NativeLinxea, Arc<Mutex<Upstream>>) {
    let server = MockServer::start().await;
    let state = Arc::new(Mutex::new(Upstream::default()));
    Mock::given(any())
        .respond_with(FakeLinxea {
            base: server.uri(),
            state: state.clone(),
        })
        .mount(&server)
        .await;
    let sidecar =
        NativeLinxea::with_config(customize(LinxeaConfig::for_mock_server(&server.uri())));
    (server, sidecar, state)
}

async fn post(
    sidecar: &NativeLinxea,
    path: &str,
    body: Value,
) -> Result<Value, (StatusCode, String)> {
    sidecar
        .call_raw(Method::POST, path, Some(body))
        .await
        .map(|r| r.body)
        .map_err(|e| (e.status, e.detail))
}

async fn login_with_code(sidecar: &NativeLinxea) -> String {
    let started = post(
        sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await
    .unwrap();
    assert_eq!(
        (
            started["mfaRequired"].as_bool(),
            started["mfaType"].as_str()
        ),
        (Some(true), Some("EMAIL"))
    );
    let pid = started["processId"].as_str().unwrap();
    let done = post(
        sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await
    .unwrap();
    done["sessionState"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_new_device_gets_an_email_code_and_a_mistyped_code_can_be_retried() {
    let (_server, sidecar, state) = linxea().await;
    let started = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await
    .unwrap();
    assert_eq!(
        state.lock().unwrap().codes_sent,
        1,
        "Linxea does not send the code on its own"
    );
    let pid = started["processId"].as_str().unwrap();

    let wrong = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": "000000" }),
    )
    .await;
    assert_eq!(
        wrong.unwrap_err(),
        (StatusCode::BAD_REQUEST, "INVALID_OTP".to_owned())
    );
    let done = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await
    .unwrap();

    let session = parse_session(done["sessionState"].as_str().unwrap()).unwrap();
    assert_eq!(session.user_id, USER_ID);
    assert_eq!(session.refresh_token, "refresh-0");
    assert_eq!(
        session.device_cookies.len(),
        1,
        "the remembered device travels in the session"
    );
    assert_eq!(session.device_cookies[0].name, DEVICE_COOKIE);
    let gone = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await;
    assert_eq!(
        gone.unwrap_err().1,
        "AUTH_ATTEMPT_EXPIRED",
        "a finished attempt cannot be replayed"
    );
}

#[tokio::test]
async fn a_remembered_device_logs_in_again_without_a_code() {
    let (_server, sidecar, state) = linxea().await;
    let first = login_with_code(&sidecar).await;
    let again = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD, "sessionState": first }),
    )
    .await
    .unwrap();
    assert_eq!(again["mfaRequired"], false);
    assert!(again.get("processId").is_none());
    assert_eq!(
        state.lock().unwrap().codes_sent,
        1,
        "no second code was asked"
    );
    let session = parse_session(again["sessionState"].as_str().unwrap()).unwrap();
    assert_eq!(
        session.device_cookies[0].name, DEVICE_COOKIE,
        "the device stays remembered"
    );
}

#[tokio::test]
async fn a_wrong_password_and_an_untrusted_redirect_are_refused() {
    let (_server, sidecar, state) = linxea().await;
    let wrong = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": "nope" }),
    )
    .await;
    assert_eq!(
        wrong.unwrap_err(),
        (StatusCode::UNAUTHORIZED, "INVALID_CREDENTIALS".to_owned())
    );

    state.lock().unwrap().authorize_location =
        Some("https://attacker.example/collect?code=x".to_owned());
    let hijacked = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await;
    assert_eq!(hijacked.unwrap_err().1, "UPSTREAM_FORMAT_CHANGED");
    assert_eq!(state.lock().unwrap().codes_sent, 0);

    // An empty or unreadable OAuth error is a format change, never a credential failure.
    state.lock().unwrap().authorize_location = Some("/authentification/callback?error=".to_owned());
    let unreadable = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await;
    assert_eq!(
        unreadable.unwrap_err(),
        (
            StatusCode::BAD_GATEWAY,
            "UPSTREAM_FORMAT_CHANGED".to_owned()
        )
    );
}

#[tokio::test]
async fn the_portfolio_rotates_the_refresh_token_and_reads_both_contracts() {
    let (_server, sidecar, state) = linxea().await;
    let session = login_with_code(&sidecar).await;
    let read = post(&sidecar, "/portfolio", json!({ "sessionState": session }))
        .await
        .unwrap();

    let next = parse_session(read["sessionState"].as_str().unwrap()).unwrap();
    assert_eq!(
        next.refresh_token, "refresh-1",
        "the newest refresh token is handed back"
    );
    assert_eq!(next.device_cookies.len(), 1);
    let contracts = read["contracts"].as_array().unwrap();
    let kinds: Vec<_> = contracts
        .iter()
        .map(|c| c["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["ASSURANCE_VIE", "PER"]);
    let euro = &contracts[1]["holdings"][0];
    assert_eq!(
        (euro["euroFund"].as_bool(), euro["unitPrice"].as_str()),
        (Some(true), Some("1"))
    );
    assert_eq!(
        Decimal::from_str(euro["quantity"].as_str().unwrap()).unwrap(),
        Decimal::from_str("200.5").unwrap()
    );
    assert_eq!(contracts[0]["holdings"][0]["isin"], "FR0000000001");
    assert_eq!(contracts[0]["balanceHistory"][0]["date"], "2026-11-30");
    assert_eq!(
        contracts[0]["operations"][0]["category"],
        "SCHEDULED_PAYMENTS"
    );

    let again = post(
        &sidecar,
        "/portfolio",
        json!({ "sessionState": read["sessionState"] }),
    )
    .await
    .unwrap();
    let after = parse_session(again["sessionState"].as_str().unwrap()).unwrap();
    assert_eq!(after.refresh_token, "refresh-2");
    assert_eq!(
        state.lock().unwrap().refresh_tokens_sent,
        ["refresh-0", "refresh-1"],
        "the second read spends the token the first one handed back"
    );
}

#[tokio::test]
async fn a_refused_refresh_token_is_an_expired_session() {
    let (_server, sidecar, state) = linxea().await;
    let session = login_with_code(&sidecar).await;
    state.lock().unwrap().refresh_refused = true;
    let read = post(&sidecar, "/portfolio", json!({ "sessionState": session })).await;
    assert_eq!(
        read.unwrap_err(),
        (StatusCode::UNAUTHORIZED, "SESSION_EXPIRED".to_owned())
    );
    let garbage = post(&sidecar, "/portfolio", json!({ "sessionState": "{}" })).await;
    assert_eq!(garbage.unwrap_err().1, "INVALID_DATA");
}

async fn start_login(sidecar: &NativeLinxea) -> Result<Value, (StatusCode, String)> {
    post(
        sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await
}

#[tokio::test]
async fn an_attempt_ends_when_linxea_has_no_try_left_or_after_five_wrong_codes() {
    let (_server, sidecar, state) = linxea().await;
    state.lock().unwrap().remaining_attempts = 0;
    let started = start_login(&sidecar).await.unwrap();
    let pid = started["processId"].as_str().unwrap();
    let last = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": "000000" }),
    )
    .await;
    assert_eq!(
        last.unwrap_err(),
        (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED".to_owned())
    );

    state.lock().unwrap().remaining_attempts = 9;
    let started = start_login(&sidecar).await.unwrap();
    let pid = started["processId"].as_str().unwrap();
    for _ in 1..MAX_CODE_ATTEMPTS {
        let wrong = post(
            &sidecar,
            "/complete",
            json!({ "processId": pid, "code": "000000" }),
        )
        .await;
        assert_eq!(wrong.unwrap_err().1, "INVALID_OTP");
    }
    let fifth = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": "000000" }),
    )
    .await;
    assert_eq!(fifth.unwrap_err().1, "AUTH_ATTEMPT_EXPIRED");
    let after = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await;
    assert_eq!(
        after.unwrap_err().1,
        "AUTH_ATTEMPT_EXPIRED",
        "the attempt is gone"
    );
}

#[tokio::test]
async fn a_wrong_code_reports_expiry_if_the_attempt_elapsed_during_verification() {
    let clock = Arc::new(FixedClock::new(
        Utc.with_ymd_and_hms(2026, 12, 5, 9, 0, 0).unwrap(),
    ));
    let (_server, sidecar, state) = linxea_with(|c| c.with_clock(clock.clone())).await;
    let login = start_login(&sidecar).await.unwrap();
    state.lock().unwrap().expire_during_verification = Some(clock);
    for code in ["000000", CODE] {
        let response = post(
            &sidecar,
            "/complete",
            json!({ "processId": login["processId"], "code": code }),
        )
        .await;
        assert_eq!(
            response.unwrap_err(),
            (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED".to_owned())
        );
    }
}

#[tokio::test]
async fn a_login_cancelled_while_a_wrong_code_is_checked_accepts_no_other_code() {
    let (_server, sidecar, state) = linxea().await;
    let login = start_login(&sidecar).await.unwrap();
    let started = Arc::new(Notify::new());
    state.lock().unwrap().verification_started = Some(started.clone());
    let cancel = async {
        started.notified().await;
        let body = json!({ "processId": login["processId"] });
        sidecar
            .call_raw(Method::POST, "/cancel", Some(body))
            .await
            .unwrap()
    };
    let wrong = json!({ "processId": login["processId"], "code": "000000" });
    let (wrong, cancelled) = tokio::join!(post(&sidecar, "/complete", wrong), cancel);
    assert_eq!(cancelled.status, StatusCode::NO_CONTENT);
    let right = json!({ "processId": login["processId"], "code": CODE });
    let right = post(&sidecar, "/complete", right).await;
    for response in [wrong, right] {
        assert_eq!(
            response.unwrap_err(),
            (StatusCode::GONE, "AUTH_ATTEMPT_EXPIRED".to_owned())
        );
    }
}

#[tokio::test]
async fn a_full_store_refuses_before_sending_a_code_and_a_parked_login_expires() {
    let clock = Arc::new(FixedClock::new(
        Utc.with_ymd_and_hms(2026, 12, 5, 9, 0, 0).unwrap(),
    ));
    let (_server, sidecar, state) = linxea_with(|c| c.with_clock(clock.clone())).await;
    let first = start_login(&sidecar).await.unwrap();
    for _ in 1..MAX_PENDING {
        start_login(&sidecar).await.unwrap();
    }
    let full = start_login(&sidecar).await;
    assert_eq!(full.unwrap_err().0, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        state.lock().unwrap().codes_sent,
        MAX_PENDING,
        "no code for a refused login"
    );

    clock.advance(Duration::from_secs(PENDING_TTL_SECONDS + 1));
    let pid = first["processId"].as_str().unwrap();
    let late = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await;
    assert_eq!(late.unwrap_err().1, "AUTH_ATTEMPT_EXPIRED");
}

#[tokio::test]
async fn cancel_health_and_unknown_routes_follow_the_sidecar_contract() {
    let (_server, sidecar, _state) = linxea().await;
    let health = sidecar
        .call_raw(Method::GET, "/health", None)
        .await
        .unwrap();
    assert_eq!(health.body["status"], "ok");
    let pid = start_login(&sidecar).await.unwrap()["processId"]
        .as_str()
        .unwrap()
        .to_owned();
    let cancelled = sidecar
        .call_raw(Method::POST, "/cancel", Some(json!({ "processId": pid })))
        .await
        .unwrap();
    assert_eq!(cancelled.status, StatusCode::NO_CONTENT);
    let after = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await;
    assert_eq!(after.unwrap_err().1, "AUTH_ATTEMPT_EXPIRED");

    let wrong_method = sidecar.call_raw(Method::GET, "/portfolio", None).await;
    assert_eq!(
        wrong_method.unwrap_err().status,
        StatusCode::METHOD_NOT_ALLOWED
    );
    let unknown = sidecar.call_raw(Method::POST, "/positions", None).await;
    assert_eq!(unknown.unwrap_err().status, StatusCode::NOT_FOUND);
    let extra = post(&sidecar, "/cancel", json!({ "processId": "x", "more": 1 })).await;
    assert_eq!(extra.unwrap_err().1, "INVALID_DATA");
}

#[tokio::test]
async fn a_device_linxea_forgot_is_replaced_by_the_one_the_code_remembers() {
    let (_server, sidecar, _state) = linxea().await;
    let stale = json!({ "v": 1, "refreshToken": "old", "userId": USER_ID, "deviceCookies": [
        { "name": ".linxea.remember_device.stale", "value": "old-device", "domain": "127.0.0.1", "path": "/" }
    ] })
    .to_string();
    let started = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD, "sessionState": stale }),
    )
    .await
    .unwrap();
    assert_eq!(started["mfaRequired"], true);
    let pid = started["processId"].as_str().unwrap();
    let done = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await
    .unwrap();
    let names: Vec<_> = parse_session(done["sessionState"].as_str().unwrap())
        .unwrap()
        .device_cookies
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, [DEVICE_COOKIE]);
}

fn contracts_page(page: u64, pages: u64, total: u64, picks: Value) -> Value {
    json!({ "page": page, "itemsPerPage": 1, "totalItemCount": total, "totalPageCount": pages, "items": picks })
}

#[tokio::test]
async fn a_list_over_several_pages_is_read_whole_and_any_inconsistent_one_is_refused() {
    let (_server, sidecar, state) = linxea().await;
    let two = vec![
        contracts_page(1, 2, 2, json!([0])),
        contracts_page(2, 2, 2, json!([1])),
    ];
    state.lock().unwrap().contract_pages = two;
    let session = login_with_code(&sidecar).await;
    let read = post(&sidecar, "/portfolio", json!({ "sessionState": session }))
        .await
        .unwrap();
    assert_eq!(read["contracts"].as_array().unwrap().len(), 2);

    // A genuinely empty list can report zero pages.
    state.lock().unwrap().contract_pages = vec![contracts_page(0, 0, 0, json!([]))];
    let session = login_with_code(&sidecar).await;
    let empty = post(&sidecar, "/portfolio", json!({ "sessionState": session }))
        .await
        .unwrap();
    assert_eq!(empty["contracts"], json!([]));

    let mut missing_total = contracts_page(1, 1, 1, json!([0]));
    missing_total
        .as_object_mut()
        .unwrap()
        .remove("totalItemCount");
    for (pages, code) in [
        // A zero-page response cannot contain a nonempty portfolio.
        (
            vec![contracts_page(1, 0, 1, json!([0]))],
            "PORTFOLIO_INCOMPLETE",
        ),
        // A page lost an item.
        (
            vec![
                contracts_page(1, 2, 2, json!([0])),
                contracts_page(2, 2, 2, json!([])),
            ],
            "PORTFOLIO_INCOMPLETE",
        ),
        // The count moved between pages: the total of the last page alone would match.
        (
            vec![
                contracts_page(1, 2, 2, json!([0])),
                contracts_page(2, 2, 1, json!([])),
            ],
            "PORTFOLIO_INCOMPLETE",
        ),
        // A changed page count must fail even when the item total still matches.
        (
            vec![
                contracts_page(1, 2, 2, json!([0])),
                contracts_page(1, 0, 2, json!([1])),
            ],
            "PORTFOLIO_INCOMPLETE",
        ),
        (
            vec![
                contracts_page(1, 3, 2, json!([0])),
                contracts_page(2, 2, 2, json!([1])),
            ],
            "PORTFOLIO_INCOMPLETE",
        ),
        // Linxea answered page 1 again when page 2 was asked.
        (
            vec![
                contracts_page(1, 2, 2, json!([0])),
                contracts_page(1, 2, 2, json!([1])),
            ],
            "UPSTREAM_FORMAT_CHANGED",
        ),
        (vec![missing_total], "UPSTREAM_FORMAT_CHANGED"),
        (
            vec![contracts_page(1, MAX_PAGES + 1, 5100, json!([0, 1]))],
            "UPSTREAM_FORMAT_CHANGED",
        ),
    ] {
        state.lock().unwrap().contract_pages = pages;
        let session = login_with_code(&sidecar).await;
        let refused = post(&sidecar, "/portfolio", json!({ "sessionState": session })).await;
        assert_eq!(refused.unwrap_err().1, code);
    }
}

#[tokio::test]
async fn slow_operations_share_one_budget_and_the_valuations_still_sync() {
    let (_server, sidecar, state) =
        linxea_with(|c| c.with_operations_budget(Duration::from_millis(300))).await;
    state.lock().unwrap().operations_delay = Duration::from_secs(2);
    let session = login_with_code(&sidecar).await;
    let started = std::time::Instant::now();
    let read = post(&sidecar, "/portfolio", json!({ "sessionState": session }))
        .await
        .unwrap();
    let contracts = read["contracts"].as_array().unwrap();
    assert_eq!(contracts.len(), 2);
    assert!(contracts.iter().all(|c| c["operations"].is_null()));
    assert!(
        started.elapsed() < Duration::from_millis(1500),
        "both contracts gave up within the one shared budget"
    );
    assert_eq!(
        state.lock().unwrap().operations_requests,
        1,
        "past the budget, the second contract's operations are never requested"
    );

    // Even when operations_budget exceeds portfolio_deadline, optional operations stop before the
    // outer route deadline so valuations and the rotated refresh token still return cleanly.
    let (_server2, tight_sidecar, tight_state) = linxea_with(|c| {
        c.with_portfolio_deadline(Duration::from_millis(500))
            .with_operations_budget(Duration::from_secs(20))
    })
    .await;
    tight_state.lock().unwrap().operations_delay = Duration::from_secs(2);
    let session = login_with_code(&tight_sidecar).await;
    let tight_read = post(
        &tight_sidecar,
        "/portfolio",
        json!({ "sessionState": session }),
    )
    .await
    .unwrap();
    let tight_contracts = tight_read["contracts"].as_array().unwrap();
    assert_eq!(tight_contracts.len(), 2);
    assert!(tight_contracts.iter().all(|c| c["operations"].is_null()));
}

#[tokio::test]
async fn the_code_check_answer_decides_between_retry_end_and_format_change() {
    let (_server, sidecar, state) = linxea().await;
    let callback = "/idp/connect/authorize/callback";
    for (status, answer, outcome) in [
        // The last try was the right one.
        (
            200,
            json!({ "verified": true, "remainingAttempts": 0, "redirectUri": callback }),
            "ok",
        ),
        (
            200,
            json!({ "redirectUri": callback }),
            "UPSTREAM_FORMAT_CHANGED",
        ),
        (
            200,
            json!({ "verified": true, "redirectUri": "" }),
            "UPSTREAM_FORMAT_CHANGED",
        ),
        (400, json!({ "remainingAttempts": 1 }), "INVALID_OTP"),
        (
            400,
            json!({ "remainingAttempts": 0 }),
            "AUTH_ATTEMPT_EXPIRED",
        ),
        (403, json!({}), "UPSTREAM_FORMAT_CHANGED"),
        (423, json!({}), "RATE_LIMITED"),
    ] {
        state.lock().unwrap().verify_answer = Some((status, answer));
        let pid = start_login(&sidecar).await.unwrap()["processId"]
            .as_str()
            .unwrap()
            .to_owned();
        let done = post(
            &sidecar,
            "/complete",
            json!({ "processId": pid, "code": CODE }),
        )
        .await;
        let got = done.map(|_| "ok".to_owned()).unwrap_or_else(|e| e.1);
        assert_eq!(got, outcome, "{status}");
    }
}

#[tokio::test]
async fn a_failed_code_request_frees_its_slot_and_a_redirect_loop_ends() {
    let (_server, sidecar, state) = linxea().await;
    state.lock().unwrap().send_code_status = 500;
    for _ in 0..=MAX_PENDING {
        let failed = start_login(&sidecar).await;
        assert_eq!(
            failed.unwrap_err(),
            (StatusCode::BAD_GATEWAY, "UPSTREAM_UNAVAILABLE".to_owned()),
            "the code request failed, not a full store"
        );
    }
    state.lock().unwrap().send_code_status = 200;
    assert!(
        start_login(&sidecar).await.is_ok(),
        "no slot was kept by a failed login"
    );

    state.lock().unwrap().authorize_location = Some("/idp/connect/authorize?again=1".to_owned());
    let looped = start_login(&sidecar).await;
    assert_eq!(looped.unwrap_err().1, "UPSTREAM_FORMAT_CHANGED");
}

#[tokio::test]
async fn unreadable_operations_keep_the_valuation_and_api_failures_map_to_their_codes() {
    let (_server, sidecar, state) = linxea().await;
    let session = login_with_code(&sidecar).await;
    state.lock().unwrap().api_failure = Some(("/operations", 500));
    let read = post(&sidecar, "/portfolio", json!({ "sessionState": session }))
        .await
        .unwrap();
    assert!(read["contracts"][0]["operations"].is_null());
    assert_eq!(read["contracts"][0]["valuationLineCount"], 1);

    for (status, code) in [
        (429, "RATE_LIMITED"),
        (500, "UPSTREAM_UNAVAILABLE"),
        (401, "SESSION_EXPIRED"),
        (403, "UPSTREAM_FORMAT_CHANGED"),
    ] {
        let session = login_with_code(&sidecar).await;
        state.lock().unwrap().api_failure = Some(("/allocations", status));
        let failed = post(&sidecar, "/portfolio", json!({ "sessionState": session })).await;
        assert_eq!(failed.unwrap_err().1, code, "API {status}");
    }
}

#[tokio::test]
async fn the_registry_serves_linxea_under_both_names() {
    let config = picsou::config::Config::load(&picsou::config::Env::from_map([
        ("JWT_SECRET", picsou::testing::JWT_SECRET),
        ("CRYPTO_ENCRYPTION_KEY", picsou::testing::CRYPTO_KEY),
    ]))
    .expect("config");
    let registry = NativeSidecars::from_config(&config);
    assert!(registry.get("linxea").is_some());
    assert!(registry.get("linxea-auth").is_some());
}

#[derive(Clone, Default)]
struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for CaptureWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for CaptureWriter {
    type Writer = CaptureWriter;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Every failure that logs, with the values a log must never hold.
async fn noisy_run() {
    let (_server, sidecar, state) = linxea().await;
    let session = login_with_code(&sidecar).await;
    let pid = start_login(&sidecar).await.unwrap()["processId"]
        .as_str()
        .unwrap()
        .to_owned();
    let _ = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": "000000" }),
    )
    .await;
    let _ = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": "nope" }),
    )
    .await;
    state.lock().unwrap().api_failure = Some(("/operations", 500));
    let _ = post(&sidecar, "/portfolio", json!({ "sessionState": session })).await;
    state.lock().unwrap().refresh_refused = true;
    let _ = post(&sidecar, "/portfolio", json!({ "sessionState": session })).await;
}

#[tokio::test]
async fn logs_never_hold_a_secret_an_identifier_or_an_amount() {
    let writer = CaptureWriter::default();
    // Timestamp digits can match the synthetic values checked below.
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(writer.clone())
        .finish();
    let _serial = crate::LOG_CAPTURE.lock().await;
    let _guard = tracing::subscriber::set_default(subscriber);

    // Other tests register the same callsites with no subscriber at any time: once a first run
    // has registered every one, the cache is rebuilt with this capture in it and the run repeated.
    noisy_run().await;
    tracing::callsite::rebuild_interest_cache();
    writer.0.lock().unwrap().clear();
    noisy_run().await;

    let logs = String::from_utf8(writer.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("Linxea"), "the failures were logged");
    for secret in [
        PASSWORD,
        "nope",
        CODE,
        "000000",
        "member",
        "refresh-",
        "device-value",
        "mfa-token",
        "auth-code",
        USER_ID,
        CONTRACT_VIE,
        "1000",
        "500.5",
        "/api/",
        "/idp/",
    ] {
        super::assert_log_excludes(&logs, secret);
    }
}

#[tokio::test]
async fn an_unattended_login_on_a_forgotten_device_sends_no_code() {
    let (_server, sidecar, state) = linxea().await;

    let started = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD, "allowMfa": false }),
    )
    .await
    .unwrap();

    assert_eq!(started, json!({ "mfaRequired": true, "mfaType": "EMAIL" }));
    assert_eq!(state.lock().unwrap().codes_sent, 0);
}

#[tokio::test]
async fn a_code_of_the_wrong_length_is_refused_before_linxea_counts_a_try() {
    let (_server, sidecar, state) = linxea().await;
    // Any wrong code Linxea saw would now end the attempt.
    state.lock().unwrap().remaining_attempts = 0;
    let started = post(
        &sidecar,
        "/initiate",
        json!({ "identifier": "member", "password": PASSWORD }),
    )
    .await
    .unwrap();
    let pid = started["processId"].as_str().unwrap();

    let bad_pid = post(
        &sidecar,
        "/complete",
        json!({ "processId": "", "code": "12345" }),
    )
    .await;
    assert_eq!(
        bad_pid.unwrap_err(),
        (StatusCode::BAD_REQUEST, "INVALID_DATA".to_owned())
    );

    let short = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": "12345" }),
    )
    .await;

    assert_eq!(
        short.unwrap_err(),
        (StatusCode::BAD_REQUEST, "INVALID_OTP".to_owned())
    );
    let done = post(
        &sidecar,
        "/complete",
        json!({ "processId": pid, "code": CODE }),
    )
    .await
    .unwrap();
    assert!(done["sessionState"].is_string());
}
