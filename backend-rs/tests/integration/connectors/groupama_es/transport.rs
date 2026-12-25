//! Validate the effective client configuration at startup, before any sign-in.
use picsou::config::{Config, Env};
use picsou::connectors::Connectors;
use picsou::db::{Db, sqlite::SqliteDb};

fn configured(endpoint: &str, ca: Option<&str>) -> anyhow::Result<Connectors> {
    let mut vars = vec![
        ("JWT_SECRET", picsou::testing::JWT_SECRET),
        ("CRYPTO_ENCRYPTION_KEY", picsou::testing::CRYPTO_KEY),
        (super::URL, endpoint),
    ];
    if let Some(ca) = ca {
        vars.push(("GROUPAMA_ES_CA_CERT", ca));
    }
    let config = Config::load(&Env::from_map(vars)).expect("valid application config");
    Connectors::new(&config, Db::from(SqliteDb::open_in_memory().unwrap()))
}

#[tokio::test]
async fn local_groupama_and_https_work_without_a_private_ca() {
    for endpoint in [
        "http://127.0.0.1:8023",
        "http://[::1]:8023",
        "http://localhost:8023",
        "http://groupama-es-auth:8001",
        "https://picsou-groupama-es-auth:8001",
    ] {
        let clients = configured(endpoint, None).unwrap();
        assert_eq!(clients.base_url("groupama-es-auth"), endpoint);
    }
}

#[tokio::test]
async fn a_cluster_name_or_a_lookalike_is_not_a_local_groupama_endpoint() {
    for endpoint in [
        "http://picsou-groupama-es-auth:8001",
        "http://127.0.0.1.example.com:8001",
        "http://other-auth:8001",
        "native://groupama-es-auth",
    ] {
        assert!(configured(endpoint, None).is_err(), "{endpoint}");
    }
    let error = configured("https://synthetic:private@service:8001", None)
        .err()
        .expect("embedded credentials");
    assert!(!format!("{error:#}").contains("synthetic:private"));
}

#[tokio::test]
async fn private_ca_cannot_fall_back_to_http_or_the_default_trust_store() {
    for endpoint in [
        "https://picsou-groupama-es-auth:8001",
        "http://groupama-es-auth:8001",
        "http://localhost:8023",
    ] {
        for ca in ["", "invalid-ca-marker"] {
            let error = configured(endpoint, Some(ca))
                .err()
                .expect("refuse a broken TLS configuration");
            let message = format!("{error:#}");
            assert!(message.contains("GROUPAMA_ES_CA_CERT"), "{message}");
            assert!(!message.contains("invalid-ca-marker"));
        }
    }
}
