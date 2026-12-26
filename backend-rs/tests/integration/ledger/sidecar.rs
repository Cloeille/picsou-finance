use std::collections::{BTreeMap, BTreeSet};

use picsou::db::Db;
use picsou::ledger::sidecar::{SidecarBank, SidecarErrorCode, SourceSyncResult, SyncStatus};
use picsou::testing::TestApp;
use regex::Regex;

async fn constraint_definition(db: &Db, name: &str) -> String {
    if db.is_sqlite() {
        let ddls: Vec<String> = picsou::db::query_scalar(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND sql LIKE $1",
        )
        .bind(format!("%CONSTRAINT {name} %"))
        .fetch_all(db)
        .await
        .unwrap();
        let prefix = format!("CONSTRAINT {name} ");
        for ddl in ddls {
            for line in ddl.lines() {
                if let Some(pos) = line.find(&prefix) {
                    return line[pos + prefix.len()..]
                        .trim()
                        .trim_end_matches(',')
                        .to_owned();
                }
            }
        }
        panic!("{name} exists in sqlite_master");
    }
    picsou::db::query_scalar(
        "SELECT pg_get_constraintdef(c.oid) FROM pg_constraint c WHERE c.conname = $1",
    )
    .bind(name)
    .fetch_optional(db)
    .await
    .unwrap()
    .unwrap_or_else(|| panic!("{name} exists"))
}

fn quoted(text: &str) -> BTreeSet<String> {
    Regex::new(r"'([A-Z_]+)'")
        .unwrap()
        .captures_iter(text)
        .map(|c| c[1].to_owned())
        .collect()
}

/// The codes each bank branch of ck_sidecar_session_last_sync_error quotes.
async fn allowed_by_check(db: &Db) -> BTreeMap<String, BTreeSet<String>> {
    let definition = constraint_definition(db, "ck_sidecar_session_last_sync_error").await;
    let branch = if db.is_sqlite() {
        Regex::new(r"\(bank = '([A-Z_]+)'\) AND \(last_sync_error IN \(([^)]+)\)\)").unwrap()
    } else {
        Regex::new(r"bank\)::text = '([A-Z_]+)'::text\) AND .*?ARRAY\[(.*?)\]").unwrap()
    };
    let mut allowed = BTreeMap::new();
    for c in branch.captures_iter(&definition) {
        let previous = allowed.insert(c[1].to_owned(), quoted(&c[2]));
        assert!(previous.is_none(), "one branch for {}", &c[1]);
    }
    allowed
}

fn own_table_check(bank: SidecarBank) -> &'static str {
    match bank {
        SidecarBank::Lbp => "ck_lbp_session_last_sync_error",
        other => panic!("{other} is stored in sidecar_session"),
    }
}

#[tokio::test]
async fn the_declared_codes_are_exactly_the_banks_branch_of_the_session_check() {
    let app = TestApp::with_admin().await;
    let db = &app.state.db;
    let branches = allowed_by_check(db).await;
    // The built-in banks, and the one value every external connector shares.
    for bank in SidecarBank::ALL
        .iter()
        .copied()
        .chain([SidecarBank::External])
    {
        let declared: BTreeSet<String> =
            bank.codes().iter().map(|c| c.as_str().to_owned()).collect();
        let allowed = if bank.stored_in_sidecar_session() {
            branches.get(bank.as_str()).cloned().unwrap_or_default()
        } else {
            quoted(&constraint_definition(db, own_table_check(bank)).await)
        };
        assert_eq!(allowed, declared, "{bank}");
    }
}

#[tokio::test]
async fn the_session_check_has_one_branch_per_bank_stored_there() {
    let app = TestApp::with_admin().await;
    let banks: BTreeSet<String> = SidecarBank::ALL
        .iter()
        .filter(|b| b.stored_in_sidecar_session())
        // External connectors keep their sessions there too, under one value.
        .chain([&SidecarBank::External])
        .map(|b| b.as_str().to_owned())
        .collect();
    let checked: BTreeSet<String> = allowed_by_check(&app.state.db).await.into_keys().collect();
    assert_eq!(checked, banks);
}

/// The banks ck_sidecar_session_credentials lets keep an encrypted login.
const STORES_CREDENTIALS: &[SidecarBank] = &[
    SidecarBank::Amex,
    SidecarBank::BanquePopulaire,
    SidecarBank::Bourso,
    SidecarBank::CaisseEpargne,
    SidecarBank::Cic,
    SidecarBank::Cmes,
    SidecarBank::Corum,
    SidecarBank::Linxea,
];

/// A SQLite rebuild of sidecar_session written against an older schema drops another
/// connector's bank, credentials or code from the CHECKs, which only shows when that connector
/// first stores a session. Every bank stored there, with each of its codes, must still fit.
#[tokio::test]
async fn every_bank_stored_in_sidecar_session_can_store_a_session_and_each_of_its_codes() {
    let app = TestApp::with_admin().await;
    let db = &app.state.db;
    let member: i64 = picsou::db::query_scalar("SELECT id FROM family_member ORDER BY id LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    for &bank in SidecarBank::ALL
        .iter()
        .filter(|b| b.stored_in_sidecar_session())
    {
        let region = (bank == SidecarBank::BanquePopulaire).then_some("BRED");
        let credentials = STORES_CREDENTIALS.contains(&bank).then_some("encrypted");
        picsou::db::query(
            "INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials, region) \
             VALUES ($1, $2, '{}', $3, $4)",
        )
        .bind(bank.as_str())
        .bind(member)
        .bind(credentials)
        .bind(region)
        .execute(db)
        .await
        .unwrap_or_else(|e| panic!("a {bank} session: {e}"));
        for code in bank.codes() {
            picsou::db::query(
                "UPDATE sidecar_session SET sync_status = 'FAILED', last_sync_error = $1 \
                 WHERE bank = $2 AND member_id = $3",
            )
            .bind(code.as_str())
            .bind(bank.as_str())
            .bind(member)
            .execute(db)
            .await
            .unwrap_or_else(|e| panic!("{bank} storing {}: {e}", code.as_str()));
        }
    }
}

#[test]
fn every_constant_of_the_shared_enum_belongs_to_at_least_one_bank() {
    let used: BTreeSet<SidecarErrorCode> =
        SidecarBank::ALL.iter().flat_map(|b| b.codes()).collect();
    let all: BTreeSet<SidecarErrorCode> = SidecarErrorCode::ALL.iter().copied().collect();
    assert_eq!(used, all);
}

#[test]
fn every_declared_code_has_a_message_and_no_other_code_does() {
    for &bank in SidecarBank::ALL {
        for &code in SidecarErrorCode::ALL {
            if bank.declares(code) {
                assert!(!bank.message(code).unwrap().trim().is_empty());
                assert_eq!(bank.parse(Some(code.as_str())), Some(code));
                assert_eq!(bank.require_declared(code), Ok(code));
            } else {
                assert_eq!(bank.parse(Some(code.as_str())), None);
                let error = bank.message(code).unwrap_err();
                assert_eq!(
                    error.to_string(),
                    format!("{} does not declare {}", bank.as_str(), code.as_str())
                );
                assert!(bank.require_declared(code).is_err());
            }
        }
        assert_eq!(bank.parse(None), None);
        assert_eq!(bank.parse(Some("NOT_A_CODE")), None);
    }
}

#[test]
fn names_serialize_as_the_java_constants() {
    assert_eq!(
        serde_json::to_string(&SidecarBank::TradeRepublic).unwrap(),
        "\"TRADE_REPUBLIC\""
    );
    assert_eq!(
        serde_json::to_string(&SidecarErrorCode::IdentitySelectionUnsupported).unwrap(),
        "\"IDENTITY_SELECTION_UNSUPPORTED\""
    );
    assert_eq!(SidecarBank::BanquePopulaire.label(), "Banque Populaire");
    assert_eq!(SidecarBank::TradeRepublic.service_name(), "tr-auth");
    assert!(!SidecarBank::Lbp.stored_in_sidecar_session());
    for &code in SidecarErrorCode::ALL {
        assert_eq!(code.as_str().parse::<SidecarErrorCode>(), Ok(code));
        assert_eq!(serde_json::to_value(code).unwrap(), code.as_str());
    }
    let result = SourceSyncResult::from_sync_exception("amex", Some("SESSION_EXPIRED"), None);
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        serde_json::json!({"source": "amex", "status": "NEEDS_REAUTH", "message": "Reauthentication required"})
    );
}

#[test]
fn an_ended_la_premiere_brique_session_asks_for_a_new_sign_in() {
    for code in ["SESSION_EXPIRED", "INVALID_SESSION_STATE"] {
        assert_eq!(
            SourceSyncResult::from_sync_exception("premiere-brique", Some(code), None).status,
            SyncStatus::NeedsReauth
        );
    }
    assert_eq!(
        SourceSyncResult::from_sync_exception("premiere-brique", Some("CAPTCHA_BLOCKED"), None)
            .status,
        SyncStatus::Failed
    );
}

fn status(source: &str, code: Option<&str>, message: &str) -> SyncStatus {
    SourceSyncResult::from_sync_exception(source, code, Some(message)).status
}

fn coded(source: &str, code: SidecarErrorCode) -> SyncStatus {
    status(source, Some(code.as_str()), "provider failure")
}

#[test]
fn sync_exception_status_recognizes_only_exact_connector_authentication_codes() {
    use SidecarErrorCode::{InvalidCredentials, InvalidSessionState, SessionExpired};
    assert_eq!(
        status("trade-republic", Some("SESSION_EXPIRED"), "expired session"),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        status("trade-republic", None, "AUTHENTICATION_ERROR"),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        status(
            "revolut",
            Some("SESSION_EXPIRED"),
            "friendly expired-session message"
        ),
        SyncStatus::NeedsReauth
    );
    for (source, code) in [
        ("bourso", SessionExpired),
        ("bourso", InvalidCredentials),
        ("lbp", SessionExpired),
        ("lbp", InvalidCredentials),
        ("bourse-direct", SessionExpired),
        ("amundi", SessionExpired),
        ("fortuneo", SessionExpired),
        ("amex", SessionExpired),
        ("linxea", SessionExpired),
        ("linxea", InvalidCredentials),
        ("bricks", SessionExpired),
        ("bricks", InvalidCredentials),
        ("bricks", InvalidSessionState),
        ("sg", SessionExpired),
        ("sg", InvalidCredentials),
        ("sg", InvalidSessionState),
    ] {
        assert_eq!(
            coded(source, code),
            SyncStatus::NeedsReauth,
            "{source} {code}"
        );
    }
    assert_eq!(
        status(
            "ibkr",
            Some("SESSION_EXPIRED"),
            "Interactive Brokers: Token has expired. (code 1012)"
        ),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        status(
            "ibkr",
            Some("SESSION_EXPIRED"),
            "Interactive Brokers: Token is invalid. (code 1015)"
        ),
        SyncStatus::NeedsReauth
    );
}

#[test]
fn a_session_ending_error_always_asks_for_reconnection() {
    for &bank in SidecarBank::ALL {
        for code in bank.codes() {
            if bank.ends_session(code) {
                assert_eq!(
                    coded(bank.source(), code),
                    SyncStatus::NeedsReauth,
                    "{bank:?} {code}"
                );
            }
        }
        assert_eq!(
            coded(bank.source(), SidecarErrorCode::UpstreamUnavailable),
            SyncStatus::Failed
        );
    }
    for source in ["bnp", "lbp", "caisse-epargne", "banque-populaire"] {
        assert_eq!(
            coded(source, SidecarErrorCode::InvalidSessionState),
            SyncStatus::NeedsReauth
        );
    }
    assert_eq!(
        coded("sofidy", SidecarErrorCode::SessionExpired),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        coded("sofidy", SidecarErrorCode::MfaInvalid),
        SyncStatus::Failed
    );
}

#[test]
fn sync_exception_status_keeps_transient_unknown_and_non_auth_errors_failed() {
    use SidecarErrorCode::{AuthAttemptExpired, UpstreamUnavailable};
    for source in [
        "trade-republic",
        "ibkr",
        "revolut",
        "bourso",
        "bourse-direct",
        "amundi",
        "fortuneo",
        "amex",
        "lbp",
        "bricks",
        "sg",
    ] {
        assert_eq!(
            status(source, None, "temporary provider outage"),
            SyncStatus::Failed
        );
        assert_eq!(
            status(source, Some("INTERNAL_ERROR"), "INTERNAL_ERROR"),
            SyncStatus::Failed
        );
        assert_eq!(
            status(source, None, "failure with no code"),
            SyncStatus::Failed
        );
    }
    assert_eq!(
        status(
            "ibkr",
            None,
            "Interactive Brokers: Query is invalid. (code 1014)"
        ),
        SyncStatus::Failed
    );
    assert_eq!(
        status(
            "ibkr",
            None,
            "Interactive Brokers: expired token, invalid query id"
        ),
        SyncStatus::Failed
    );
    for source in [
        "bourso",
        "bourse-direct",
        "amundi",
        "fortuneo",
        "amex",
        "lbp",
    ] {
        assert_eq!(
            coded(source, UpstreamUnavailable),
            SyncStatus::Failed,
            "{source}"
        );
    }
    assert_eq!(coded("amex", AuthAttemptExpired), SyncStatus::Failed);
}

#[test]
fn sync_exception_result_never_exposes_provider_messages_or_unknown_codes() {
    let secret = "provider-secret-token-123";
    let reauth =
        SourceSyncResult::from_sync_exception("revolut", Some("SESSION_EXPIRED"), Some(secret));
    let failed_message = format!("{secret} (code 9999)");
    let failed = SourceSyncResult::from_sync_exception("ibkr", None, Some(&failed_message));
    let arbitrary_code =
        SourceSyncResult::from_sync_exception("bourso", Some(secret), Some(secret));

    assert_eq!(reauth.status, SyncStatus::NeedsReauth);
    assert_eq!(reauth.message, "Reauthentication required");
    assert_eq!(failed.status, SyncStatus::Failed);
    assert_eq!(failed.message, "Sync failed");
    assert_eq!(arbitrary_code.status, SyncStatus::Failed);
    assert_eq!(arbitrary_code.message, "Sync failed");
}

#[test]
fn from_sync_exception_simplefin_and_wise() {
    assert_eq!(
        status("simplefin", Some("SESSION_EXPIRED"), "provider failure"),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        status("simplefin", None, "Bridge unavailable"),
        SyncStatus::Failed
    );
    assert_eq!(
        status("wise", Some("SESSION_EXPIRED"), "provider failure"),
        SyncStatus::NeedsReauth
    );
    assert_eq!(
        status("wise", None, "Wise is limiting requests right now."),
        SyncStatus::Failed
    );
}

/// An external connector's session stores each code of the contract, and none of the columns
/// a built-in bank keeps for itself.
#[tokio::test]
async fn an_external_connector_can_store_a_session_and_each_of_its_codes() {
    let app = TestApp::with_admin().await;
    let db = &app.state.db;
    let member: i64 = picsou::db::query_scalar("SELECT id FROM family_member ORDER BY id LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let bank = SidecarBank::External;
    picsou::db::query(
        "INSERT INTO sidecar_session (bank, member_id, session_state, connector_id, connector_url, connector_name) \
         VALUES ($1, $2, '{}', 'my-club', 'http://my-club:8001', 'My Club')",
    )
    .bind(bank.as_str())
    .bind(member)
    .execute(db)
    .await
    .unwrap();
    for code in bank.codes() {
        picsou::db::query(
            "UPDATE sidecar_session SET sync_status = 'FAILED', last_sync_error = $1 WHERE bank = $2",
        )
        .bind(code.as_str())
        .bind(bank.as_str())
        .execute(db)
        .await
        .unwrap_or_else(|e| panic!("storing {}: {e}", code.as_str()));
    }
    assert_eq!(bank.codes().len(), 16);
    for refused in [
        "UPDATE sidecar_session SET encrypted_credentials = 'enc' WHERE bank = 'EXTERNAL'",
        "UPDATE sidecar_session SET connector_id = '' WHERE bank = 'EXTERNAL'",
        "UPDATE sidecar_session SET connector_url = NULL WHERE bank = 'EXTERNAL'",
        "UPDATE sidecar_session SET connector_name = NULL WHERE bank = 'EXTERNAL'",
    ] {
        assert!(
            picsou::db::query(refused).execute(db).await.is_err(),
            "{refused}"
        );
    }
    // It is no built-in bank: nothing that walks the banks meets it.
    assert!(!SidecarBank::ALL.contains(&bank));
    assert_eq!("EXTERNAL".parse::<SidecarBank>().ok(), Some(bank));
}
