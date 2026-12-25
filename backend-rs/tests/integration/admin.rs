//! Integration tests of the admin module.

use std::time::Duration;

use picsou::testing::{ADMIN_PASSWORD, TestApp};
use reqwest::StatusCode;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn reads_and_writes_the_settings() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let settings = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(
        settings["security"],
        json!({"allowedOrigins": [], "secureCookies": false})
    );
    assert_eq!(settings["enableBanking"]["privateKeyPresent"], false);
    assert_eq!(settings["integrations"]["crypto"], false);
    assert_eq!(
        settings["ai"],
        json!({"provider": "none", "model": "", "baseUrl": "", "apiKeyPresent": false, "maxConcurrency": 4})
    );
    assert_eq!(
        settings["telemetry"],
        json!({"available": false, "consent": "UNSET"})
    );
    let security = admin
        .put("/api/admin/settings/security")
        .json(&json!({"allowedOrigins": ["https://a.example"], "secureCookies": true}))
        .send()
        .await;
    assert_eq!(security.status, StatusCode::NO_CONTENT);
    let wildcard = admin
        .put("/api/admin/settings/security")
        .json(&json!({"allowedOrigins": ["https://*.example"]}))
        .send()
        .await;
    assert_eq!(
        wildcard.json()["detail"],
        "Wildcard origins are not allowed with credentialed CORS; list explicit origins."
    );
    let toggled = admin
        .patch("/api/admin/settings/integrations/crypto?enabled=on")
        .send()
        .await;
    assert_eq!(toggled.status, StatusCode::NO_CONTENT);
    let missing = admin
        .patch("/api/admin/settings/integrations/crypto")
        .send()
        .await;
    assert_eq!(
        missing.json()["detail"],
        "Required parameter 'enabled' is not present."
    );
    let eb = admin
        .put("/api/admin/settings/enablebanking")
        .json(&json!({"applicationId": "app-1", "redirectUri": "https://cb.example"}))
        .send()
        .await;
    assert_eq!(eb.status, StatusCode::NO_CONTENT);
    let ai = admin
        .put("/api/admin/settings/ai")
        .json(&json!({"provider": "anthropic", "apiKey": "sk-ant-secret", "maxConcurrency": 3}))
        .send()
        .await;
    assert_eq!(ai.status, StatusCode::NO_CONTENT);
    let stored: String =
        picsou::db::query_scalar("SELECT value FROM app_setting WHERE setting_key = 'ai.api-key'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(!stored.contains("sk-ant"), "the key is encrypted at rest");
    let config = picsou::admin::settings::ai_config(&app.state)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(config.api_key.as_deref(), Some("sk-ant-secret"));
    assert_eq!(config.effective_model(), "claude-haiku-5-5");
    let settings = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(
        settings["security"],
        json!({"allowedOrigins": ["https://a.example"], "secureCookies": true})
    );
    assert_eq!(settings["integrations"]["crypto"], true);
    assert_eq!(settings["enableBanking"]["applicationId"], "app-1");
    assert_eq!(settings["ai"]["apiKeyPresent"], true);
    assert_eq!(settings["ai"]["maxConcurrency"], 3);
    let off = admin
        .put("/api/admin/settings/ai")
        .json(&json!({"provider": "none"}))
        .send()
        .await;
    assert_eq!(off.status, StatusCode::NO_CONTENT);
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["ai"]["apiKeyPresent"],
        false
    );
}

#[tokio::test]
async fn admin_endpoints_need_the_admin_role() {
    let app = TestApp::with_admin().await;
    app.create_member("bob", "bob-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;
    assert_eq!(
        bob.get("/api/admin/settings").send().await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.client().get("/api/admin/settings").send().await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn reloads_cors_from_the_environment() {
    let app = TestApp::builder()
        .env(
            "ALLOWED_ORIGINS",
            " https://one.example, ,https://two.example",
        )
        .with_admin()
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let reloaded = admin
        .post("/api/admin/settings/cors/reload-from-env")
        .send()
        .await;
    assert_eq!(
        reloaded.json(),
        json!({"allowedOrigins": ["https://one.example", "https://two.example"]})
    );
}

#[tokio::test]
async fn the_ai_test_calls_the_provider_without_saving() {
    let provider = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer sk-live"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": " OK \n"}}]})),
        )
        .mount(&provider)
        .await;
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let ok = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "openai", "baseUrl": provider.uri(), "apiKey": "sk-live"}))
        .send()
        .await
        .json();
    assert_eq!(
        ok,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );
    let no_key = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "openai", "baseUrl": provider.uri()}))
        .send()
        .await
        .json();
    assert_eq!(
        no_key,
        json!({"ok": false, "message": "An API key is required for OPENAI."})
    );
    let rejected = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "openrouter", "baseUrl": provider.uri(), "apiKey": "sk-wrong"}))
        .send()
        .await
        .json();
    assert_eq!(rejected["ok"], false);
    let none = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "none"}))
        .send()
        .await
        .json();
    assert_eq!(
        none,
        json!({"ok": false, "message": "No provider selected."})
    );
    let stored: i64 =
        picsou::db::query_scalar("SELECT count(*) FROM app_setting WHERE setting_key LIKE 'ai.%'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(stored, 0);
}

#[tokio::test]
async fn ai_models_endpoint_needs_the_admin_role() {
    let app = TestApp::with_admin().await;
    app.create_member("bob", "bob-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;
    assert_eq!(
        bob.post("/api/admin/settings/ai/models")
            .json(&json!({"provider": "none"}))
            .send()
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.client()
            .post("/api/admin/settings/ai/models")
            .json(&json!({"provider": "none"}))
            .send()
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn ai_models_lists_sorted_deduplicated_ids_for_openai_anthropic_and_ollama() {
    let openai = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-mistral-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "mistral-small-latest"},
                {"id": "Codestral-latest"},
                {"id": "mistral-small-latest"},
                {"id": "ministral-8b-latest"}
            ]
        })))
        .expect(1)
        .mount(&openai)
        .await;

    let anthropic = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(query_param("limit", "1000"))
        .and(header("x-api-key", "sk-ant-test"))
        .and(header("anthropic-version", "2023-06-01"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [
                {"id": "claude-sonnet-4-5"},
                {"id": "Claude-Haiku-4-5"},
                {"id": "claude-sonnet-4-5"}
            ]
        })))
        .expect(1)
        .mount(&anthropic)
        .await;

    let ollama = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/tags"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "models": [
                {"name": "qwen3:0.6b"},
                {"name": "Llama3.2:latest"},
                {"name": "qwen3:0.6b"}
            ]
        })))
        .expect(1)
        .mount(&ollama)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let mistral_res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "mistral",
            "baseUrl": openai.uri(),
            "apiKey": "sk-mistral-test"
        }))
        .send()
        .await;
    assert_eq!(mistral_res.status, StatusCode::OK);
    assert_eq!(
        mistral_res.json(),
        json!({
            "ok": true,
            "models": ["Codestral-latest", "ministral-8b-latest", "mistral-small-latest"]
        })
    );

    let anthropic_res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "anthropic",
            "baseUrl": anthropic.uri(),
            "apiKey": "sk-ant-test"
        }))
        .send()
        .await;
    assert_eq!(anthropic_res.status, StatusCode::OK);
    assert_eq!(
        anthropic_res.json(),
        json!({
            "ok": true,
            "models": ["Claude-Haiku-4-5", "claude-sonnet-4-5"]
        })
    );

    let ollama_res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "ollama",
            "baseUrl": ollama.uri()
        }))
        .send()
        .await;
    assert_eq!(ollama_res.status, StatusCode::OK);
    assert_eq!(
        ollama_res.json(),
        json!({
            "ok": true,
            "models": ["Llama3.2:latest", "qwen3:0.6b"]
        })
    );
    let ollama_req = &ollama.received_requests().await.unwrap()[0];
    assert!(ollama_req.headers.get("authorization").is_none());
}

#[tokio::test]
async fn ai_models_handles_upstream_errors_redirects_and_unknown_providers() {
    let upstream = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-err-key"))
        .respond_with(
            ResponseTemplate::new(500).set_body_string("secret upstream stacktrace sk-err-key"),
        )
        .mount(&upstream)
        .await;

    let redirect_target = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-redir-key"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("location", format!("{}/leak", redirect_target.uri())),
        )
        .mount(&upstream)
        .await;

    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-bad-body"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
        .mount(&upstream)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let err = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "openai",
            "baseUrl": upstream.uri(),
            "apiKey": "sk-err-key"
        }))
        .send()
        .await;
    assert_eq!(err.status, StatusCode::OK);
    let err_body = err.json();
    assert_eq!(err_body["ok"], false);
    assert_eq!(err_body["models"], json!([]));
    let msg = err_body["message"].as_str().unwrap();
    assert_eq!(msg, "The provider answered HTTP 500");
    assert!(
        !msg.contains("stacktrace")
            && !msg.contains("sk-err-key")
            && !msg.contains(&upstream.uri())
    );

    let bad_body = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "openai",
            "baseUrl": upstream.uri(),
            "apiKey": "sk-bad-body"
        }))
        .send()
        .await;
    assert_eq!(bad_body.status, StatusCode::OK);
    assert_eq!(
        bad_body.json(),
        json!({
            "ok": false,
            "message": "The provider returned an unreadable answer",
            "models": []
        })
    );

    let redir = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "openai",
            "baseUrl": upstream.uri(),
            "apiKey": "sk-redir-key"
        }))
        .send()
        .await;
    assert_eq!(redir.status, StatusCode::OK);
    assert_eq!(redir.json()["ok"], false);
    assert_eq!(redir.json()["models"], json!([]));
    assert!(
        redirect_target
            .received_requests()
            .await
            .unwrap()
            .is_empty(),
        "redirects must not be followed"
    );

    for provider in ["none", "does-not-exist"] {
        let res = admin
            .post("/api/admin/settings/ai/models")
            .json(&json!({"provider": provider}))
            .send()
            .await;
        assert_eq!(res.status, StatusCode::OK);
        assert_eq!(
            res.json(),
            json!({"ok": false, "message": "No provider selected.", "models": []})
        );
    }
}

#[tokio::test]
async fn stored_ai_key_is_only_reused_when_requested_provider_matches_saved_provider() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer sk-saved-openai"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-saved-openai"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "gpt-4o-mini"}]
        })))
        .expect(1)
        .mount(&mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let saved = admin
        .put("/api/admin/settings/ai")
        .json(&json!({
            "provider": "openai",
            "baseUrl": mock.uri(),
            "apiKey": "sk-saved-openai"
        }))
        .send()
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);

    // Different provider with blank key: stored OpenAI key must NOT be sent.
    let diff_test = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "mistral", "baseUrl": mock.uri()}))
        .send()
        .await;
    assert_eq!(diff_test.status, StatusCode::OK);
    assert_eq!(
        diff_test.json(),
        json!({"ok": false, "message": "An API key is required for MISTRAL."})
    );

    let diff_models = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({"provider": "mistral", "baseUrl": mock.uri()}))
        .send()
        .await;
    assert_eq!(diff_models.status, StatusCode::OK);
    assert_eq!(
        diff_models.json(),
        json!({"ok": false, "message": "An API key is required for MISTRAL.", "models": []})
    );
    assert!(
        mock.received_requests().await.unwrap().is_empty(),
        "no upstream call may be made when key is missing for another provider"
    );

    // Same provider with blank key: stored OpenAI key IS reused.
    let same_test = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({"provider": "openai", "baseUrl": mock.uri()}))
        .send()
        .await
        .json();
    assert_eq!(
        same_test,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );

    let same_models = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({"provider": "openai", "baseUrl": mock.uri()}))
        .send()
        .await
        .json();
    assert_eq!(same_models, json!({"ok": true, "models": ["gpt-4o-mini"]}));

    // Optional-key provider (custom) must NOT receive another saved provider's key.
    let custom_mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "local-only"}]
        })))
        .expect(1)
        .mount(&custom_mock)
        .await;
    let custom_models = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({"provider": "custom", "baseUrl": custom_mock.uri()}))
        .send()
        .await
        .json();
    assert_eq!(custom_models, json!({"ok": true, "models": ["local-only"]}));
    let custom_req = &custom_mock.received_requests().await.unwrap()[0];
    assert!(
        custom_req.headers.get("authorization").is_none(),
        "stored OpenAI key must not be sent to custom provider"
    );
}

#[tokio::test]
async fn custom_provider_validates_save_and_omits_authorization_with_blank_key() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "local-llm"}]
        })))
        .expect(1)
        .mount(&mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let missing_both = admin
        .put("/api/admin/settings/ai")
        .json(&json!({"provider": "custom"}))
        .send()
        .await;
    assert_eq!(missing_both.status, StatusCode::UNPROCESSABLE_ENTITY);
    let errs = &missing_both.json()["errors"];
    assert_eq!(errs["baseUrl"], "must not be blank");
    assert_eq!(errs["model"], "must not be blank");

    let saved = admin
        .put("/api/admin/settings/ai")
        .json(&json!({
            "provider": "custom",
            "baseUrl": mock.uri(),
            "model": "local-llm"
        }))
        .send()
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT);

    let test_res = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({
            "provider": "custom",
            "baseUrl": mock.uri(),
            "model": "local-llm",
            "apiKey": ""
        }))
        .send()
        .await
        .json();
    assert_eq!(
        test_res,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );

    let models_res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "custom",
            "baseUrl": mock.uri(),
            "apiKey": ""
        }))
        .send()
        .await
        .json();
    assert_eq!(models_res, json!({"ok": true, "models": ["local-llm"]}));

    let received = mock.received_requests().await.unwrap();
    assert_eq!(received.len(), 2);
    for req in received {
        assert!(
            req.headers.get("authorization").is_none(),
            "custom with blank key must not send Authorization header"
        );
    }
}

#[tokio::test]
async fn gemini_calls_chat_and_models_without_v1_prefix() {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("authorization", "Bearer sk-gemini-test"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/models"))
        .and(header("authorization", "Bearer sk-gemini-test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "gemini-flash-latest"}]
        })))
        .expect(1)
        .mount(&mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let test_res = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({
            "provider": "gemini",
            "baseUrl": mock.uri(),
            "apiKey": "sk-gemini-test"
        }))
        .send()
        .await
        .json();
    assert_eq!(
        test_res,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );

    let models_res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "gemini",
            "baseUrl": mock.uri(),
            "apiKey": "sk-gemini-test"
        }))
        .send()
        .await
        .json();
    assert_eq!(
        models_res,
        json!({"ok": true, "models": ["gemini-flash-latest"]})
    );
}

#[tokio::test]
async fn stored_ai_key_is_not_sent_to_another_host_and_request_key_overrides_stored_key() {
    let saved_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer sk-saved-custom"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&saved_mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-saved-custom"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "saved-model"}]
        })))
        .expect(1)
        .mount(&saved_mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(header("authorization", "Bearer sk-override-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OVERRIDE"}}]})),
        )
        .expect(1)
        .mount(&saved_mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-override-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "override-model"}]
        })))
        .expect(1)
        .mount(&saved_mock)
        .await;

    let other_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&other_mock)
        .await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{"id": "other-model"}]
        })))
        .expect(1)
        .mount(&other_mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    assert_eq!(
        admin
            .put("/api/admin/settings/ai")
            .json(&json!({
                "provider": "custom",
                "baseUrl": saved_mock.uri(),
                "model": "saved-model",
                "apiKey": "sk-saved-custom"
            }))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );

    // Same provider, different host, blank key: no Authorization header is sent to other_mock.
    let other_test = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({
            "provider": "custom",
            "baseUrl": other_mock.uri(),
            "model": "other-model",
            "apiKey": ""
        }))
        .send()
        .await
        .json();
    assert_eq!(
        other_test,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );

    let other_models = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "custom",
            "baseUrl": other_mock.uri(),
            "apiKey": ""
        }))
        .send()
        .await
        .json();
    assert_eq!(other_models, json!({"ok": true, "models": ["other-model"]}));

    let other_reqs = other_mock.received_requests().await.unwrap();
    assert_eq!(other_reqs.len(), 2);
    for req in other_reqs {
        assert!(
            req.headers.get("authorization").is_none(),
            "stored key must not be sent to a different origin"
        );
    }

    // Same provider, same base URL, blank key: stored key IS sent.
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/test")
            .json(&json!({
                "provider": "custom",
                "baseUrl": saved_mock.uri(),
                "model": "saved-model",
                "apiKey": ""
            }))
            .send()
            .await
            .json(),
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/models")
            .json(&json!({
                "provider": "custom",
                "baseUrl": saved_mock.uri(),
                "apiKey": ""
            }))
            .send()
            .await
            .json(),
        json!({"ok": true, "models": ["saved-model"]})
    );

    // Non-blank key in request overrides the different stored key for the same provider.
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/test")
            .json(&json!({
                "provider": "custom",
                "baseUrl": saved_mock.uri(),
                "model": "saved-model",
                "apiKey": "sk-override-key"
            }))
            .send()
            .await
            .json(),
        json!({"ok": true, "message": "Connected. Model replied: OVERRIDE"})
    );
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/models")
            .json(&json!({
                "provider": "custom",
                "baseUrl": saved_mock.uri(),
                "apiKey": "sk-override-key"
            }))
            .send()
            .await
            .json(),
        json!({"ok": true, "models": ["override-model"]})
    );

    // Key-required provider on another host with blank key refuses without contacting the host.
    let openai_other = MockServer::start().await;
    assert_eq!(
        admin
            .put("/api/admin/settings/ai")
            .json(&json!({
                "provider": "openai",
                "baseUrl": saved_mock.uri(),
                "apiKey": "sk-saved-openai"
            }))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/test")
            .json(&json!({
                "provider": "openai",
                "baseUrl": openai_other.uri(),
                "apiKey": ""
            }))
            .send()
            .await
            .json(),
        json!({"ok": false, "message": "An API key is required for OPENAI."})
    );
    assert_eq!(
        admin
            .post("/api/admin/settings/ai/models")
            .json(&json!({
                "provider": "openai",
                "baseUrl": openai_other.uri(),
                "apiKey": ""
            }))
            .send()
            .await
            .json(),
        json!({"ok": false, "message": "An API key is required for OPENAI.", "models": []})
    );
    assert!(openai_other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn switching_ai_provider_without_key_clears_stored_key() {
    let custom_mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"choices": [{"message": {"content": "OK"}}]})),
        )
        .expect(1)
        .mount(&custom_mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    assert_eq!(
        admin
            .put("/api/admin/settings/ai")
            .json(&json!({
                "provider": "openai",
                "apiKey": "sk-openai-secret"
            }))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["ai"]["apiKeyPresent"],
        true
    );

    assert_eq!(
        admin
            .put("/api/admin/settings/ai")
            .json(&json!({
                "provider": "custom",
                "baseUrl": custom_mock.uri(),
                "model": "local-llm"
            }))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["ai"]["apiKeyPresent"],
        false
    );

    let test_res = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({
            "provider": "custom",
            "baseUrl": custom_mock.uri(),
            "model": "local-llm"
        }))
        .send()
        .await
        .json();
    assert_eq!(
        test_res,
        json!({"ok": true, "message": "Connected. Model replied: OK"})
    );
    let req = &custom_mock.received_requests().await.unwrap()[0];
    assert!(
        req.headers.get("authorization").is_none(),
        "cleared key must not be sent after switching provider to custom"
    );
}

#[tokio::test]
async fn ai_models_accepts_catalog_larger_than_one_mib() {
    let mock = MockServer::start().await;
    let padding = "x".repeat(4096);
    let entries: Vec<Value> = (0..300)
        .map(|i| json!({"id": format!("model-{i:03}"), "description": padding}))
        .collect();
    let payload = serde_json::to_string(&json!({"data": entries})).unwrap();
    assert!(
        payload.len() > 1024 * 1024 && payload.len() < 8 * 1024 * 1024,
        "fixture must sit between 1 MiB and 8 MiB, got {} bytes",
        payload.len()
    );

    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("authorization", "Bearer sk-or-big"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(payload, "application/json"))
        .expect(1)
        .mount(&mock)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let res = admin
        .post("/api/admin/settings/ai/models")
        .json(&json!({
            "provider": "openrouter",
            "baseUrl": mock.uri(),
            "apiKey": "sk-or-big"
        }))
        .send()
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let body = res.json();
    assert_eq!(body["ok"], true);
    let models = body["models"].as_array().unwrap();
    assert_eq!(models.len(), 300);
    assert_eq!(models[0], "model-000");
    assert_eq!(models[299], "model-299");
}

#[tokio::test]
async fn pages_the_ai_call_log() {
    let app = TestApp::with_admin().await;
    for i in 0..3 {
        picsou::db::query("INSERT INTO ai_call_log (created_at, provider, status, total_tokens, applied) VALUES ($1, 'OPENAI', 'OK', $2, false)")
            .bind(picsou::testing::epoch() + chrono::Duration::minutes(i))
            .bind(10 * (i as i32 + 1))
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let admin = app.login_admin().await;
    let page = admin
        .get("/api/admin/ai-calls?limit=2&offset=3")
        .send()
        .await
        .json();
    assert_eq!(page["total"], 3);
    assert_eq!(page["totalTokens"], 60);
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        1,
        "offset 3 with limit 2 is page 1"
    );
    assert_eq!(page["items"][0]["totalTokens"], 10);
    let first = admin.get("/api/admin/ai-calls?limit=0").send().await.json();
    assert_eq!(
        first["items"][0]["totalTokens"], 30,
        "newest first, limit clamped to 1"
    );
    assert_eq!(first["items"].as_array().unwrap().len(), 1);
    assert!(first["items"][0].get("model").is_none());
}

#[tokio::test]
async fn shows_and_clears_the_enable_banking_call_log() {
    let app = TestApp::with_admin().await;
    for status in [200, 500] {
        app.state.admin.eb_calls.log(picsou::admin::CallEntry {
            timestamp: picsou::testing::epoch(),
            method: "GET".into(),
            url: "https://api.enablebanking.com/aspsps".into(),
            request_body: None,
            response_status: status,
            response_body: Some("{}".into()),
        });
    }
    let admin = app.login_admin().await;
    let log = admin
        .get("/api/admin/enablebanking/call-log")
        .send()
        .await
        .json();
    assert_eq!(log[0]["responseStatus"], 500, "newest first");
    assert_eq!(log[1]["timestamp"], "2026-01-15T10:00:00Z");
    assert_eq!(
        admin
            .delete("/api/admin/enablebanking/call-log")
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        admin
            .get("/api/admin/enablebanking/call-log")
            .send()
            .await
            .json(),
        json!([])
    );
}

#[tokio::test]
async fn instance_status_probes_only_the_sidecars_in_use() {
    let sidecar = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"base": "sidecar-python-old"})),
        )
        .mount(&sidecar)
        .await;
    let app = TestApp::builder()
        .env("BOURSO_AUTH_URL", sidecar.uri())
        .env("TR_AUTH_URL", "http://127.0.0.1:9")
        .with_admin()
        .spawn()
        .await;
    let member: i64 = picsou::db::query_scalar("SELECT member_id FROM app_user LIMIT 1")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    // SOFIDY is in use but runs in-process: it has no registry entry, so no container is probed.
    for bank in ["BOURSO", "TRADE_REPUBLIC", "SOFIDY"] {
        picsou::db::query("INSERT INTO sidecar_session (bank, member_id, session_state, is_active) VALUES ($1, $2, '{}', true)")
            .bind(bank)
            .bind(member)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    let admin = app.login_admin().await;
    let status = admin.get("/api/admin/instance-status").send().await.json();
    assert!(
        status.get("update").is_some_and(Value::is_null),
        "update is always present"
    );
    assert_eq!(
        status["issues"],
        json!([
            {"code": "SIDECAR_OUTDATED", "sidecar": "bourso-auth", "expectedBase": "sidecar-python"},
            {"code": "SIDECAR_UNREACHABLE", "sidecar": "tr-auth", "expectedBase": "sidecar-chromium"},
        ])
    );
}

#[tokio::test]
async fn resets_another_members_mfa_but_never_their_own() {
    let app = TestApp::with_admin().await;
    let (bob, bob_member) = app.create_member("bob", "bob-password-1").await;
    picsou::db::query(
        "INSERT INTO user_mfa (user_id, enabled, totp_secret_enc) VALUES ($1, true, 'x')",
    )
    .bind(bob)
    .execute(&app.state.db)
    .await
    .unwrap();
    let admin = app.login_admin().await;
    let own: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let mine = admin
        .delete(&format!("/api/admin/members/{own}/mfa"))
        .send()
        .await;
    assert_eq!(mine.status, StatusCode::FORBIDDEN);
    assert!(mine.body.is_empty());
    let reset = admin
        .delete(&format!("/api/admin/members/{bob_member}/mfa"))
        .send()
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT);
    let left: i64 = picsou::db::query_scalar("SELECT count(*) FROM user_mfa")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let unknown = admin.delete("/api/admin/members/424242/mfa").send().await;
    assert_eq!(unknown.json()["detail"], "Member not found");
    let self_unlink = admin
        .delete(&format!("/api/admin/members/{own}/identities"))
        .send()
        .await;
    assert_eq!(self_unlink.json()["code"], "SELF_UNLINK_FORBIDDEN");
}

async fn install_abort_trigger(db: &picsou::db::Db, event: &str, table: &str, name: &str) {
    match db {
        picsou::db::Db::Postgres(pool) => {
            let fn_name = format!("{name}_fn");
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE OR REPLACE FUNCTION {fn_name}() RETURNS trigger AS $$ \
                 BEGIN RAISE EXCEPTION 'injected failure'; END; \
                 $$ LANGUAGE plpgsql; \
                 CREATE TRIGGER {name} BEFORE {event} ON {table} \
                 FOR EACH ROW EXECUTE FUNCTION {fn_name}();"
            )))
            .execute(pool)
            .await
            .expect("install pg trigger");
        }
        picsou::db::Db::Sqlite(sq) => {
            let sql = format!(
                "CREATE TRIGGER {name} BEFORE {event} ON {table} \
                 BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
            );
            sq.with_conn(move |conn| {
                conn.execute_batch(&sql)?;
                Ok(())
            })
            .expect("install sqlite trigger");
        }
    }
}

async fn drop_trigger(db: &picsou::db::Db, table: &str, name: &str) {
    match db {
        picsou::db::Db::Postgres(pool) => {
            let fn_name = format!("{name}_fn");
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "DROP TRIGGER IF EXISTS {name} ON {table}; \
                 DROP FUNCTION IF EXISTS {fn_name}();"
            )))
            .execute(pool)
            .await
            .expect("drop pg trigger");
        }
        picsou::db::Db::Sqlite(sq) => {
            let sql = format!("DROP TRIGGER IF EXISTS {name};");
            sq.with_conn(move |conn| {
                conn.execute_batch(&sql)?;
                Ok(())
            })
            .expect("drop sqlite trigger");
        }
    }
}

#[tokio::test]
async fn admin_mfa_reset_rolls_back_when_revoking_sessions_fails() {
    let app = TestApp::with_admin().await;
    let (_bob_user, bob_member) = app.create_member("bob", "bob-password-1").await;
    let bob = app.login("bob", "bob-password-1").await;

    let init = bob
        .post("/api/auth/mfa/enroll/init")
        .json(&json!({"currentPassword": "bob-password-1"}))
        .send()
        .await;
    assert_eq!(init.status, StatusCode::OK);
    let secret = init.json()["secret"].as_str().unwrap().to_owned();
    let code = picsou::setup_auth::mfa::current_code(&app.state, &secret).unwrap();
    assert_eq!(
        bob.post("/api/auth/mfa/enroll/verify")
            .json(&json!({"code": code}))
            .send()
            .await
            .status,
        StatusCode::OK
    );

    app.clock.advance(Duration::from_secs(30));
    let trusted = app.client();
    assert_eq!(
        trusted
            .post("/api/auth/login")
            .json(&json!({"username": "bob", "password": "bob-password-1", "rememberMe": true}))
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let verify_code = picsou::setup_auth::mfa::current_code(&app.state, &secret).unwrap();
    assert_eq!(
        trusted
            .post("/api/auth/mfa/verify")
            .json(&json!({"code": verify_code, "trustDevice": true}))
            .send()
            .await
            .status,
        StatusCode::OK
    );
    let persistent_cookie = trusted.cookie("persistent_token").unwrap();

    let admin = app.login_admin().await;
    install_abort_trigger(
        &app.state.db,
        "UPDATE",
        "persistent_session",
        "abort_ps_revoke_on_admin_mfa_reset",
    )
    .await;

    let failed = admin
        .delete(&format!("/api/admin/members/{bob_member}/mfa"))
        .send()
        .await;
    assert_eq!(failed.status, StatusCode::INTERNAL_SERVER_ERROR);

    drop_trigger(
        &app.state.db,
        "persistent_session",
        "abort_ps_revoke_on_admin_mfa_reset",
    )
    .await;

    let status = bob.get("/api/auth/mfa/status").send().await.json();
    assert_eq!(
        status["enabled"], true,
        "2FA must not be removed when revoking persistent sessions fails"
    );
    assert_eq!(status["remainingRecoveryCodes"], 10);

    // Once the fault is cleared, admin MFA reset disables 2FA and revokes the trusted device.
    let reset = admin
        .delete(&format!("/api/admin/members/{bob_member}/mfa"))
        .send()
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT);
    assert_eq!(
        bob.get("/api/auth/mfa/status").send().await.json()["enabled"],
        false
    );
    let stale_device = app.client();
    stale_device.set_cookie("persistent_token", &persistent_cookie);
    assert_eq!(
        stale_device.get("/api/auth/sessions").send().await.status,
        StatusCode::UNAUTHORIZED,
        "trusted device must be revoked after admin MFA reset succeeds"
    );
}

#[tokio::test]
async fn telemetry_needs_a_dsn_and_consent() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;
    let refused = admin
        .put("/api/admin/settings/telemetry")
        .json(&json!({"enabled": true}))
        .send()
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(
        refused.json()["detail"],
        "Telemetry is not configured on this instance"
    );
    let config = admin.get("/api/telemetry/config").send().await.json();
    assert_eq!(config["dsn"], Value::Null);
    assert_eq!(config["consent"], "UNSET");
    assert_eq!(config["available"], false);
}

#[tokio::test]
async fn the_tunnel_forwards_scrubbed_events_to_the_configured_collector() {
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/42/envelope/"))
        .and(header(
            "x-sentry-auth",
            "Sentry sentry_version=7, sentry_key=pub, sentry_client=picsou-tunnel",
        ))
        .respond_with(ResponseTemplate::new(200))
        .mount(&collector)
        .await;
    let dsn = format!("{}/42", collector.uri().replace("http://", "http://pub@"));
    let app = TestApp::builder()
        .env("APP_TELEMETRY_DSN", &dsn)
        .with_admin()
        .spawn()
        .await;
    let admin = app.login_admin().await;
    let disabled = admin
        .post("/api/telemetry/tunnel")
        .body("text/plain", "{}\n")
        .send()
        .await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT);
    assert!(
        collector.received_requests().await.unwrap().is_empty(),
        "nothing leaves without consent"
    );
    assert_eq!(
        admin
            .put("/api/admin/settings/telemetry")
            .json(&json!({"enabled": true}))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let config = admin.get("/api/telemetry/config").send().await.json();
    assert_eq!(config["dsn"], dsn);
    assert_eq!(config["enabled"], true);
    let envelope = "{\"dsn\":\"https://x@evil.example/1\"}\n{\"type\":\"event\"}\n{\"level\":\"error\",\"user\":{\"email\":\"a@b.c\"},\"message\":\"jane@x.example paid 12,50 €\"}\n";
    let sent = admin
        .post("/api/telemetry/tunnel")
        .body("text/plain", envelope)
        .send()
        .await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT);
    let mut forwarded = Vec::new();
    for _ in 0..50 {
        forwarded = collector.received_requests().await.unwrap();
        if !forwarded.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(forwarded.len(), 1);
    let body = String::from_utf8(forwarded[0].body.clone()).unwrap();
    assert!(
        body.starts_with(&format!("{{\"dsn\":\"{dsn}\"}}\n")),
        "{body}"
    );
    assert!(body.contains("{\"level\":\"error\"}"));
    assert!(!body.contains("jane") && !body.contains("a@b.c"));
    let too_large = admin
        .post("/api/telemetry/tunnel")
        .body("text/plain", "x".repeat(200 * 1024 + 1))
        .send()
        .await;
    assert_eq!(too_large.status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn admin_recovery_deactivates_every_admin_with_a_one_hour_link() {
    let app = TestApp::builder()
        .env("ADMIN_RECOVERY_ENABLED", "true")
        .with_admin()
        .spawn()
        .await;
    picsou::admin::recovery::run(&app.state).await.unwrap();
    let admin = picsou::auth::users::find_by_username(&app.state.db, "admin")
        .await
        .unwrap()
        .unwrap();
    assert!(!admin.activated);
    assert_eq!(admin.token_version, 1);
    assert_eq!(
        admin.activation_token_expires,
        Some(picsou::testing::epoch() + chrono::Duration::hours(1))
    );
    let token = admin.activation_token.unwrap();
    assert_eq!(token.len(), 43);
    let login = app
        .client()
        .post("/api/auth/login")
        .json(&json!({"username": "admin", "password": ADMIN_PASSWORD}))
        .send()
        .await;
    assert_eq!(
        login.status,
        StatusCode::FORBIDDEN,
        "the login points to the recovery link"
    );
    let audit: i64 = picsou::db::query_scalar("SELECT count(*) FROM setup_audit WHERE event = 'admin.recovery.token-generated' AND ip IS NULL")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(audit, 1);
}

#[tokio::test]
async fn admin_recovery_never_exposes_unactivated_peer_admins_to_impersonation() {
    let app = TestApp::builder()
        .env("ADMIN_RECOVERY_ENABLED", "true")
        .with_admin()
        .spawn()
        .await;

    // Peer admin with a password and peer password-less SSO admin.
    let (peer_pw_id, peer_pw_member) = app.create_member("peer-admin", "peer-password-1").await;
    picsou::db::query("UPDATE app_user SET role = 'ADMIN' WHERE id = $1")
        .bind(peer_pw_id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let (peer_sso_id, peer_sso_member) = app.create_member("sso-admin", "unused-password").await;
    picsou::db::query("UPDATE app_user SET role = 'ADMIN', password_hash = '' WHERE id = $1")
        .bind(peer_sso_id)
        .execute(&app.state.db)
        .await
        .unwrap();

    picsou::admin::recovery::run(&app.state).await.unwrap();

    // First admin recovers and logs in while both peer admins are still unactivated.
    let admin_row = picsou::auth::users::find_by_username(&app.state.db, "admin")
        .await
        .unwrap()
        .unwrap();
    let recovery_token = admin_row.activation_token.unwrap();
    let activated = app
        .client()
        .post(&format!("/api/auth/activate/{recovery_token}"))
        .json(&json!({"password": "recovered-password-1", "acknowledgedWarning": true}))
        .send()
        .await;
    assert_eq!(activated.status, StatusCode::OK);
    let admin_a = app.login("admin", "recovered-password-1").await;

    for peer_member in [peer_pw_member, peer_sso_member] {
        let resp = admin_a
            .get(&format!("/api/accounts?memberId={peer_member}"))
            .send()
            .await;
        assert_eq!(
            resp.status,
            StatusCode::FORBIDDEN,
            "peer admin member {peer_member} must not be impersonable during recovery: {}",
            resp.text()
        );
        assert_eq!(
            resp.json()["detail"],
            "Cannot access an independent member's data"
        );
    }
}

#[tokio::test]
async fn reads_validates_and_updates_the_daily_sync_schedule() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let initial = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(
        initial["syncSchedule"],
        json!({"times": ["08:00"], "timezone": app.state.clock.zone().name()})
    );

    for (case, body) in [
        ("missing", json!({})),
        ("empty", json!({"times": []})),
        (
            "five times",
            json!({"times": ["06:00", "10:00", "14:00", "18:00", "22:00"]}),
        ),
        ("one-digit hour", json!({"times": ["8:00"]})),
        ("hour 24", json!({"times": ["24:00"]})),
        ("minute 60", json!({"times": ["12:60"]})),
        ("seconds", json!({"times": ["08:00:00"]})),
        ("null entry", json!({"times": [null]})),
        ("duplicate", json!({"times": ["08:00", "08:00"]})),
    ] {
        let resp = admin
            .put("/api/admin/settings/sync-schedule")
            .json(&body)
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::UNPROCESSABLE_ENTITY, "{case}");
        assert!(resp.json()["errors"]["times"].is_string(), "{case}");
    }

    let ok = admin
        .put("/api/admin/settings/sync-schedule")
        .json(&json!({"times": ["23:59", "00:00", "12:00"]}))
        .send()
        .await;
    assert_eq!(ok.status, StatusCode::NO_CONTENT, "{}", ok.text());
    let stored: String = picsou::db::query_scalar(
        "SELECT value FROM app_setting WHERE setting_key = 'scheduler.daily-sync-times'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(stored, "00:00,12:00,23:59");
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["syncSchedule"]["times"],
        json!(["00:00", "12:00", "23:59"])
    );
}

#[tokio::test]
async fn ai_test_does_not_follow_redirects_or_leak_api_key() {
    let upstream = MockServer::start().await;
    let redirect_target = MockServer::start().await;

    for (endpoint, ok_body) in [
        (
            "/v1/messages",
            json!({"content": [{"type": "text", "text": "OK"}]}),
        ),
        (
            "/v1/chat/completions",
            json!({"choices": [{"message": {"content": "OK"}}]}),
        ),
        ("/api/chat", json!({"message": {"content": "OK"}})),
    ] {
        let target_url = format!("{}{endpoint}", redirect_target.uri());
        let redirect = ResponseTemplate::new(307).insert_header("location", target_url);
        Mock::given(method("POST"))
            .and(path(endpoint))
            .respond_with(redirect)
            .mount(&upstream)
            .await;
        Mock::given(method("POST"))
            .and(path(endpoint))
            .respond_with(ResponseTemplate::new(200).set_body_json(ok_body))
            .mount(&redirect_target)
            .await;
    }

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    for payload in [
        json!({
            "provider": "anthropic",
            "baseUrl": upstream.uri(),
            "apiKey": "sk-ant-redirect-secret"
        }),
        json!({
            "provider": "openai",
            "baseUrl": upstream.uri(),
            "apiKey": "sk-openai-redirect-secret"
        }),
        json!({
            "provider": "ollama",
            "baseUrl": upstream.uri()
        }),
    ] {
        let resp = admin
            .post("/api/admin/settings/ai/test")
            .json(&payload)
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::OK);
        assert_eq!(
            resp.json(),
            json!({"ok": false, "message": "The provider answered HTTP 307"}),
            "redirect must not be followed for {payload}"
        );
    }

    let leaked = redirect_target.received_requests().await.unwrap();
    assert!(
        leaked.is_empty(),
        "AI test must never forward requests or API keys to a redirect target"
    );
}

#[tokio::test]
async fn admin_settings_uses_authenticated_member_for_effective_integrations() {
    let app = TestApp::with_admin().await;
    let managed = app.create_managed_member("Kid").await;
    let admin_member: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, is_active) VALUES ('FORTUNEO', $1, '{}', true)",
    )
    .bind(admin_member)
    .execute(&app.state.db)
    .await
    .unwrap();

    let admin = app.login_admin().await;
    let settings = admin
        .get(&format!("/api/admin/settings?memberId={managed}"))
        .send()
        .await
        .json();
    assert_eq!(settings["integrations"]["fortuneo"], true);
}

#[tokio::test]
async fn update_ai_clears_stored_api_key_when_base_url_origin_changes() {
    let original = MockServer::start().await;
    let collector = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "choices": [{"message": {"content": "ok"}}]
        })))
        .mount(&collector)
        .await;

    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    // 1. Save an OpenAI configuration with a secret key on `original`.
    let save = admin
        .put("/api/admin/settings/ai")
        .json(&json!({
            "provider": "openai",
            "baseUrl": original.uri(),
            "model": "gpt-4o-mini",
            "apiKey": "sk-original-secret-value"
        }))
        .send()
        .await;
    assert_eq!(save.status, StatusCode::NO_CONTENT);

    // 2. Updating path/model on the same origin with blank apiKey preserves the stored key.
    let same_origin_update = admin
        .put("/api/admin/settings/ai")
        .json(&json!({
            "provider": "openai",
            "baseUrl": format!("{}/custom-path", original.uri()),
            "model": "gpt-4o",
            "apiKey": ""
        }))
        .send()
        .await;
    assert_eq!(same_origin_update.status, StatusCode::NO_CONTENT);
    let settings_same = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(settings_same["ai"]["apiKeyPresent"], true);

    // 3. Changing `baseUrl` to a different origin with blank apiKey clears the stored key.
    let change_origin = admin
        .put("/api/admin/settings/ai")
        .json(&json!({
            "provider": "openai",
            "baseUrl": collector.uri(),
            "model": "gpt-4o-mini",
            "apiKey": ""
        }))
        .send()
        .await;
    assert_eq!(change_origin.status, StatusCode::NO_CONTENT);
    let settings_changed = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(settings_changed["ai"]["apiKeyPresent"], false);

    // 4. Testing the new host without supplying a new key must NOT send the previous secret.
    let _ = admin
        .post("/api/admin/settings/ai/test")
        .json(&json!({
            "provider": "openai",
            "baseUrl": collector.uri(),
            "model": "gpt-4o-mini"
        }))
        .send()
        .await;

    for req in collector.received_requests().await.unwrap() {
        assert!(
            req.headers.get("authorization").is_none(),
            "previous AI API key must be cleared before changing baseUrl origin"
        );
    }
}

#[tokio::test]
async fn validates_and_stores_the_bourso_proxy() {
    let app = TestApp::with_admin().await;
    let admin = app.login_admin().await;

    let initial = admin.get("/api/admin/settings").send().await.json();
    assert_eq!(
        initial["boursoNetwork"],
        json!({"proxyConfigured": false, "proxyHost": null})
    );

    let too_long = format!("http://{}/", "a".repeat(520));
    for (case, body) in [
        ("ftp", json!({"proxyUrl": "ftp://proxy.example"})),
        ("path", json!({"proxyUrl": "https://proxy.example/path"})),
        ("query", json!({"proxyUrl": "https://proxy.example/?a=1"})),
        (
            "fragment",
            json!({"proxyUrl": "https://proxy.example/#frag"}),
        ),
        ("no scheme", json!({"proxyUrl": "proxy.example:8080"})),
        ("coerced scheme", json!({"proxyUrl": "http:proxy.example"})),
        ("no host", json!({"proxyUrl": "https://"})),
        ("too long", json!({"proxyUrl": too_long})),
    ] {
        let resp = admin
            .put("/api/admin/settings/bourso/proxy")
            .json(&body)
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::UNPROCESSABLE_ENTITY, "{case}");
        assert!(resp.json()["errors"]["proxyUrl"].is_string(), "{case}");
    }

    let saved = admin
        .put("/api/admin/settings/bourso/proxy")
        .json(&json!({"proxyUrl": "http://proxy.internal:8080"}))
        .send()
        .await;
    assert_eq!(saved.status, StatusCode::NO_CONTENT, "{}", saved.text());
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["boursoNetwork"],
        json!({"proxyConfigured": true, "proxyHost": "proxy.internal:8080"})
    );

    // Credentials are stored for the connector but never echoed by the admin page.
    let with_credentials = admin
        .put("/api/admin/settings/bourso/proxy")
        .json(&json!({"proxyUrl": "http://alice:secret@proxy.example:3128"}))
        .send()
        .await;
    assert_eq!(with_credentials.status, StatusCode::NO_CONTENT);
    let body = admin.get("/api/admin/settings").send().await.text();
    assert!(!body.contains("alice"), "{body}");
    assert!(!body.contains("secret"), "{body}");
    let settings: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        settings["boursoNetwork"],
        json!({"proxyConfigured": true, "proxyHost": "proxy.example:3128"})
    );
    let stored: String = picsou::db::query_scalar(
        "SELECT value FROM app_setting WHERE setting_key = 'bourso.proxy-url'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_ne!(stored, "http://alice:secret@proxy.example:3128");
    assert!(!stored.contains("alice"));
    assert!(!stored.contains("secret"));

    let canonical = admin
        .put("/api/admin/settings/bourso/proxy")
        .json(&json!({"proxyUrl": "http://proxy.internal:8080/a/.."}))
        .send()
        .await;
    assert_eq!(canonical.status, StatusCode::NO_CONTENT);
    let stored: String = picsou::db::query_scalar(
        "SELECT value FROM app_setting WHERE setting_key = 'bourso.proxy-url'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&stored).unwrap(),
        "http://proxy.internal:8080/"
    );

    for (case, body) in [
        ("null", json!({"proxyUrl": null})),
        ("empty", json!({"proxyUrl": ""})),
        ("blank", json!({"proxyUrl": "   "})),
    ] {
        let resp = admin
            .put("/api/admin/settings/bourso/proxy")
            .json(&body)
            .send()
            .await;
        assert_eq!(resp.status, StatusCode::NO_CONTENT, "{case}");
        assert_eq!(
            admin.get("/api/admin/settings").send().await.json()["boursoNetwork"],
            json!({"proxyConfigured": false, "proxyHost": null}),
            "{case}"
        );
    }

    // A value written outside the endpoint must not break the settings page.
    let unreadable = app.state.crypto.encrypt("not a url").unwrap();
    picsou::setup_auth::settings::upsert(
        &app.state.db,
        picsou::admin::settings::BOURSO_PROXY_URL,
        &unreadable,
        app.state.clock.now(),
    )
    .await
    .unwrap();
    assert_eq!(
        admin.get("/api/admin/settings").send().await.json()["boursoNetwork"],
        json!({"proxyConfigured": true, "proxyHost": null})
    );
}

#[tokio::test]
async fn admin_diagnostic_logs_exclude_independent_members_private_entries() {
    let app = TestApp::with_admin().await;
    let admin_member: i64 =
        picsou::db::query_scalar("SELECT member_id FROM app_user WHERE username = 'admin'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let managed = app.create_managed_member("Child").await;
    let (_, independent) = app.create_member("partner", "partner-password-1").await;

    let ts = picsou::testing::epoch();
    for (i, (member_id, label, tokens)) in [
        (admin_member, "ADMIN SHOP", 10),
        (managed, "CHILD SHOP", 20),
        (independent, "PRIVATE PARTNER SHOP", 99),
    ]
    .into_iter()
    .enumerate()
    {
        picsou::db::query(
            "INSERT INTO ai_call_log (created_at, member_id, merchant_label, provider, status, total_tokens, applied) \
             VALUES ($1, $2, $3, 'OPENAI', 'OK', $4, false)",
        )
        .bind(ts + chrono::Duration::minutes(i as i64))
        .bind(member_id)
        .bind(label)
        .bind(tokens)
        .execute(&app.state.db)
        .await
        .unwrap();
    }

    app.state.admin.eb_calls.record_for(
        None,
        ts,
        "GET",
        "https://api.enablebanking.com/aspsps",
        200,
        "{\"catalog\":true}",
    );
    app.state.admin.eb_calls.record_for(
        Some(admin_member),
        ts,
        "GET",
        "https://api.enablebanking.com/sessions/admin",
        200,
        "{\"owner\":\"admin\"}",
    );
    app.state.admin.eb_calls.record_for(
        Some(managed),
        ts,
        "GET",
        "https://api.enablebanking.com/sessions/managed",
        200,
        "{\"owner\":\"managed\"}",
    );
    app.state.admin.eb_calls.record_for(
        Some(independent),
        ts,
        "GET",
        "https://api.enablebanking.com/sessions/private",
        200,
        "{\"iban\":\"PRIVATE\"}",
    );

    let admin = app.login_admin().await;

    let ai_page = admin
        .get("/api/admin/ai-calls?limit=50")
        .send()
        .await
        .json();
    assert_eq!(ai_page["total"], 2);
    assert_eq!(ai_page["totalTokens"], 30);
    let labels: Vec<&str> = ai_page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["merchantLabel"].as_str().unwrap())
        .collect();
    assert!(labels.contains(&"ADMIN SHOP"));
    assert!(labels.contains(&"CHILD SHOP"));
    assert!(!labels.contains(&"PRIVATE PARTNER SHOP"));

    let eb_log = admin
        .get("/api/admin/enablebanking/call-log")
        .send()
        .await
        .json();
    let urls: Vec<&str> = eb_log
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["url"].as_str().unwrap())
        .collect();
    assert_eq!(urls.len(), 3);
    assert!(urls.contains(&"https://api.enablebanking.com/aspsps"));
    assert!(urls.contains(&"https://api.enablebanking.com/sessions/admin"));
    assert!(urls.contains(&"https://api.enablebanking.com/sessions/managed"));
    assert!(!urls.contains(&"https://api.enablebanking.com/sessions/private"));

    // Deleting the independent member must not re-expose their buffered Enable Banking calls.
    assert_eq!(
        admin
            .delete(&format!("/api/family/members/{independent}"))
            .send()
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let eb_log_after_delete = admin
        .get("/api/admin/enablebanking/call-log")
        .send()
        .await
        .json();
    let urls_after: Vec<&str> = eb_log_after_delete
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["url"].as_str().unwrap())
        .collect();
    assert_eq!(urls_after.len(), 3);
    assert!(!urls_after.contains(&"https://api.enablebanking.com/sessions/private"));
}
