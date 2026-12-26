use picsou::db::flyway;
use picsou::testing::{DB_USER, TestDatabase, fresh_database};
use sqlx::{Connection, PgConnection, Row};

/// flyway_schema_history of an empty database migrated by the Java 1.1.0 jar (Flyway 11), followed
/// by the rows Flyway writes for the migrations added since (V156 onwards).
const JAVA_HISTORY: &str = include_str!("../fixtures/java_flyway_history.tsv");

async fn connect(database: &TestDatabase) -> PgConnection {
    PgConnection::connect(&database.url()).await.unwrap()
}

async fn history(conn: &mut PgConnection) -> String {
    let rows = sqlx::query(
        "SELECT installed_rank, version, description, type, script, checksum, success FROM flyway_schema_history ORDER BY installed_rank",
    )
    .fetch_all(conn)
    .await
    .unwrap();
    rows.iter()
        .map(|r| {
            format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.get::<i32, _>(0),
                r.get::<Option<String>, _>(1).unwrap_or_default(),
                r.get::<String, _>(2),
                r.get::<String, _>(3),
                r.get::<String, _>(4),
                r.get::<Option<i32>, _>(5)
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
                if r.get::<bool, _>(6) { "t" } else { "f" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn writes_the_history_flyway_writes() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    assert_eq!(history(&mut conn).await.trim(), JAVA_HISTORY.trim());
    let installed_by: String =
        sqlx::query_scalar("SELECT DISTINCT installed_by FROM flyway_schema_history")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!(installed_by, DB_USER);
}

#[tokio::test]
async fn a_migrated_database_needs_nothing() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    assert_eq!(flyway::migrate(&mut conn).await.unwrap(), 0);
}

#[tokio::test]
async fn pending_lists_the_scripts_not_yet_applied() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    assert!(flyway::pending(&mut conn).await.unwrap().is_empty());

    let last: String = sqlx::query_scalar(
        "DELETE FROM flyway_schema_history WHERE installed_rank = (SELECT max(installed_rank) FROM flyway_schema_history) RETURNING script",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(flyway::pending(&mut conn).await.unwrap(), [last]);

    sqlx::query("DROP TABLE flyway_schema_history")
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(
        flyway::pending(&mut conn).await.unwrap().len(),
        flyway::migrations().unwrap().len()
    );
}

#[tokio::test]
async fn the_expected_schema_is_the_one_the_migrations_build() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let snapshot = picsou::db::schema::snapshot(&mut conn).await.unwrap();
    let text = snapshot.join("\n") + "\n";
    if std::env::var_os("PICSOU_WRITE_SCHEMA").is_some() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/src/db/schema.tsv"),
            &text,
        )
        .unwrap();
    }
    assert!(
        text == picsou::db::schema::EXPECTED,
        "a migration changed the schema: PICSOU_WRITE_SCHEMA=1 cargo test the_expected_schema rewrites src/db/schema.tsv"
    );
    picsou::db::schema::check(&mut conn).await.unwrap();
}

fn release_cli(command: &str, database: &TestDatabase) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_picsou"))
        .arg(command)
        .env_clear()
        .env(
            "SPRING_DATASOURCE_URL",
            format!("jdbc:postgresql://127.0.0.1:55432/{}", database.name()),
        )
        .env("SPRING_DATASOURCE_USERNAME", DB_USER)
        .env("SPRING_DATASOURCE_PASSWORD", "trust-ignores-it")
        .output()
        .unwrap()
}

#[tokio::test]
async fn the_release_cli_migrates_and_verifies_like_the_java_one() {
    let db = fresh_database().await;
    let migrate = release_cli("migrate", &db);
    assert!(migrate.status.success(), "{migrate:?}");
    let verify = release_cli("verify", &db);
    assert!(verify.status.success(), "{verify:?}");

    let mut conn = connect(&db).await;
    let last: String = sqlx::query_scalar(
        "DELETE FROM flyway_schema_history WHERE installed_rank = (SELECT max(installed_rank) FROM flyway_schema_history) RETURNING script",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    let incomplete = release_cli("verify", &db);
    let stderr = String::from_utf8_lossy(&incomplete.stderr);
    assert_eq!(incomplete.status.code(), Some(1));
    assert!(
        stderr.contains("Migration inventory is incomplete") && stderr.contains(&last),
        "{stderr}"
    );

    let drifted_db = fresh_database().await;
    sqlx::query("ALTER TABLE account DROP COLUMN payment_due_amount")
        .execute(&mut connect(&drifted_db).await)
        .await
        .unwrap();
    let drifted = release_cli("verify", &drifted_db);
    let stderr = String::from_utf8_lossy(&drifted.stderr);
    assert_eq!(drifted.status.code(), Some(1));
    assert!(
        stderr.contains("missing column [payment_due_amount] in table [account]"),
        "{stderr}"
    );

    // A baselined database was not built by these scripts: its columns are not compared.
    sqlx::query(
        "INSERT INTO flyway_schema_history (installed_rank, version, description, type, script, checksum, installed_by, execution_time, success) \
         VALUES (0, '1', '<< Flyway Baseline >>', 'BASELINE', '<< Flyway Baseline >>', NULL, 'picsou', 0, true)",
    )
    .execute(&mut connect(&drifted_db).await)
    .await
    .unwrap();
    let baselined = release_cli("verify", &drifted_db);
    assert!(baselined.status.success(), "{baselined:?}");

    let unknown = release_cli("rollback", &db);
    assert_eq!(unknown.status.code(), Some(1));
    let missing = std::process::Command::new(env!("CARGO_BIN_EXE_picsou"))
        .arg("verify")
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("SPRING_DATASOURCE_URL"));
}

#[tokio::test]
async fn an_applied_version_this_binary_lacks_fails() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    sqlx::query(
        "INSERT INTO flyway_schema_history (installed_rank, version, description, type, script, checksum, installed_by, execution_time, success) \
         VALUES (1000, '9999', 'from the future', 'SQL', 'V9999__from_the_future.sql', 1, 'picsou', 1, true)",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let error = flyway::migrate(&mut conn).await.unwrap_err().to_string();
    assert!(
        error.contains("Detected applied migration not resolved locally: 9999"),
        "{error}"
    );
}

#[tokio::test]
async fn a_changed_checksum_fails() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    sqlx::query("UPDATE flyway_schema_history SET checksum = 42 WHERE version = '2'")
        .execute(&mut conn)
        .await
        .unwrap();
    let error = flyway::migrate(&mut conn).await.unwrap_err().to_string();
    assert!(
        error.contains("Migration checksum mismatch for migration version 2"),
        "{error}"
    );
}

#[tokio::test]
async fn pending_lower_versions_apply_out_of_order() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let max_rank: i32 = sqlx::query_scalar("SELECT max(installed_rank) FROM flyway_schema_history")
        .fetch_one(&mut conn)
        .await
        .unwrap();
    sqlx::query("DELETE FROM flyway_schema_history WHERE version = '154'")
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(flyway::migrate(&mut conn).await.unwrap(), 1);
    let rank: i32 = sqlx::query_scalar(
        "SELECT installed_rank FROM flyway_schema_history WHERE version = '154'",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(rank, max_rank + 1);
}

#[tokio::test]
async fn renumbers_legacy_history_rows() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let rank: i32 =
        sqlx::query_scalar("SELECT installed_rank FROM flyway_schema_history WHERE version = '93'")
            .fetch_one(&mut conn)
            .await
            .unwrap();
    // The 1.1.0 branch recorded today's V93 as V80 before commit 2839c94 renamed it.
    sqlx::query("UPDATE flyway_schema_history SET version = '80', script = 'V80__fortuneo_session.sql' WHERE installed_rank = $1")
        .bind(rank)
        .execute(&mut conn)
        .await
        .unwrap();
    assert_eq!(flyway::migrate(&mut conn).await.unwrap(), 0);
    let script: String =
        sqlx::query_scalar("SELECT script FROM flyway_schema_history WHERE installed_rank = $1")
            .bind(rank)
            .fetch_one(&mut conn)
            .await
            .unwrap();
    assert_eq!(script, "V93__fortuneo_session.sql");
}

const V156: &str = "V156__account_holding_isin.sql";

#[tokio::test]
async fn v156_backfills_each_holding_with_the_isin_its_ticker_or_profile_knew() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let v156 = flyway::migrations()
        .unwrap()
        .into_iter()
        .find(|m| m.script == V156)
        .expect("V156 is embedded");
    // Back to the pre-V156 shape, then replay the script over existing rows.
    sqlx::raw_sql(
        "DROP INDEX idx_account_holding_isin; ALTER TABLE account_holding DROP COLUMN isin",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    sqlx::raw_sql(
        "INSERT INTO family_member (id, display_name) VALUES (900, 'Doe');
         INSERT INTO account (id, name, type, currency, current_balance, member_id)
             VALUES (900, 'PEA', 'PEA', 'EUR', 0, 900);
         INSERT INTO account (id, name, type, currency, current_balance, member_id)
             VALUES (901, 'Crypto', 'CRYPTO', 'EUR', 0, 900);
         INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('MULYF', 'ETF', 'LU1829219390');
         INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('CW8.PA', 'ETF', 'LU1681043599');
         INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('BTC', 'ETF', 'US0000000001');
         INSERT INTO security_profile (ticker, asset_type, isin) VALUES ('ETH', 'CRYPTO', 'XF000ETH0015');
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, 'MULYF', 80);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, 'fr0010135103', 3);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, ' cw8.pa ', 2);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, 'XF000BTC0017', 1);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, 'ETH', 1);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (900, 'SOL', 1);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (901, 'BTC', 1);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (901, 'XF000BTC0017', 1);
         INSERT INTO account_holding (account_id, ticker, quantity) VALUES (901, 'FR0010135103', 1);",
    )
    .execute(&mut conn)
    .await
    .unwrap();

    sqlx::raw_sql(sqlx::AssertSqlSafe(v156.sql.as_str()))
        .execute(&mut conn)
        .await
        .unwrap();

    let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as(
        "SELECT account_id, ticker, isin FROM account_holding ORDER BY account_id, ticker",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (900, " cw8.pa ".to_owned(), Some("LU1681043599".to_owned())),
            (900, "ETH".to_owned(), None),
            (900, "MULYF".to_owned(), Some("LU1829219390".to_owned())),
            (900, "SOL".to_owned(), None),
            (900, "XF000BTC0017".to_owned(), None),
            (
                900,
                "fr0010135103".to_owned(),
                Some("FR0010135103".to_owned())
            ),
            (901, "BTC".to_owned(), None),
            (901, "FR0010135103".to_owned(), None),
            (901, "XF000BTC0017".to_owned(), None),
        ]
    );
}

#[tokio::test]
async fn v180_makes_the_balance_typed_with_an_account_its_first_statement() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let v180 = flyway::migrations()
        .unwrap()
        .into_iter()
        .find(|m| m.script == "V180__opening_balance_statements.sql")
        .expect("V180 is embedded");
    // Back to the shape before it, then replay the script over existing rows.
    sqlx::raw_sql("ALTER TABLE balance_snapshot DROP COLUMN opening")
        .execute(&mut conn)
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"INSERT INTO family_member (id, display_name) VALUES (900, 'Doe');
             INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id, external_account_id, created_at) VALUES
                 (1, 'Typed once', 'CHECKING', 'EUR', 1000, TRUE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (2, 'Typed twice', 'SAVINGS', 'EUR', 1200, TRUE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (3, 'Has a row', 'CHECKING', 'EUR', -50, TRUE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (4, 'Has a statement', 'CHECKING', 'EUR', 300, TRUE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (5, 'Loan', 'LOAN', 'EUR', 5000, TRUE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (6, 'From a file', 'CHECKING', 'EUR', 700, TRUE, 900, 'finary_1', '2026-01-02T08:00:00Z'),
                 (7, 'Synced', 'CHECKING', 'EUR', 800, FALSE, 900, NULL, '2026-01-02T08:00:00Z'),
                 (8, 'Taken over', 'CHECKING', 'EUR', 900, TRUE, 900, 'bank-1', '2026-01-02T08:00:00Z');
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at, statement_entered_at) VALUES
                 (8, '2026-01-03', 900, 900, 'MANUAL', '2026-01-03T07:00:00Z', '2026-01-03T07:00:00Z'),
                 (8, '2026-01-04', 950, 950, 'MANUAL', '2026-01-04T07:00:00Z', '2026-01-04T09:00:00Z');
             INSERT INTO "transaction" (account_id, date, description, amount, native_currency) VALUES
                 (3, '2026-01-04', 'Expense', -50, 'EUR');
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source) VALUES
                 (1, '2026-01-02', 1000, 1000, 'DERIVED'),
                 (1, '2026-01-03', 1000, 1000, 'DERIVED'),
                 (2, '2026-01-02', 1000, 1000, 'DERIVED'),
                 (2, '2026-01-03', 1200, 1200, 'DERIVED'),
                 (2, '2026-01-04', 1200, 1200, 'DERIVED'),
                 (3, '2026-01-04', -50, -50, 'DERIVED'),
                 (4, '2026-01-02', 300, 300, 'DERIVED'),
                 (4, '2026-01-03', 300, 300, 'MANUAL'),
                 (5, '2026-01-02', 5000, 5000, 'DERIVED'),
                 (6, '2026-01-02', 700, 700, 'DERIVED'),
                 (7, '2026-01-02', 800, 800, 'DERIVED');"#,
    )
    .execute(&mut conn)
    .await
    .unwrap();

    sqlx::raw_sql(sqlx::AssertSqlSafe(v180.sql.as_str()))
        .execute(&mut conn)
        .await
        .unwrap();

    let statements: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT s.account_id, s.date::text, TRUNC(s.native_balance)::text FROM balance_snapshot s \
         JOIN account a ON a.id = s.account_id \
         WHERE s.source = 'MANUAL' AND s.opening = 'GIVEN' AND s.statement_entered_at = a.created_at \
         ORDER BY s.account_id",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    let statement = |id, date: &str, balance: &str| (id, date.to_owned(), balance.to_owned());
    assert_eq!(
        statements,
        [
            statement(1, "2026-01-02", "1000"),
            statement(2, "2026-01-03", "1200"),
        ]
    );
    // The bank gave the first at its sync, the member typed the second over it.
    let typed: Vec<(String, bool)> = sqlx::query_as(
        "SELECT date::text, statement_entered_at IS NOT NULL FROM balance_snapshot \
         WHERE account_id = 8 ORDER BY date",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(
        typed,
        [
            ("2026-01-03".to_owned(), false),
            ("2026-01-04".to_owned(), true)
        ]
    );
}

/// The first point was drawn from a transaction three days later, the third written just after midnight
/// in Paris.
#[tokio::test]
async fn v181_marks_the_points_finary_gave() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let v181 = flyway::migrations()
        .unwrap()
        .into_iter()
        .find(|m| m.script == "V181__points_a_source_gave.sql")
        .expect("V181 is embedded");
    sqlx::raw_sql(
        r#"INSERT INTO family_member (id, display_name) VALUES (900, 'Doe');
             INSERT INTO account (id, name, type, currency, current_balance, is_manual, member_id, external_account_id) VALUES
                 (1, 'By its balance', 'SAVINGS', 'EUR', 1500, TRUE, 900, 'finary_savings_1'),
                 (2, 'With a hand entry', 'SAVINGS', 'EUR', 1500, TRUE, 900, 'finary_savings_2'),
                 (3, 'Loan', 'LOAN', 'EUR', 1500, TRUE, 900, 'finary_loans_3'),
                 (4, 'By hand', 'SAVINGS', 'EUR', 1500, TRUE, 900, NULL),
                 (5, 'Emptied by a deleted entry', 'SAVINGS', 'EUR', 1500, TRUE, 900, 'finary_savings_5'),
                 (6, 'Securities', 'PEA', 'EUR', 1500, TRUE, 900, 'finary_investments_6');
             INSERT INTO "transaction" (account_id, date, description, amount, native_currency, is_manual) VALUES
                 (1, '2026-01-02', 'Expense', -50, 'EUR', FALSE),
                 (2, '2026-01-02', 'Expense', -50, 'EUR', TRUE);
             INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, source, created_at) VALUES
                 (1, '2026-01-02', 1400, 1400, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (1, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (1, '2026-01-06', 1500, 1500, 'DERIVED', '2026-01-05T23:05:00Z'),
                 (2, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (3, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (4, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (5, '2026-01-04', 0, 0, 'DERIVED', '2026-01-04T09:00:00Z'),
                 (5, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z'),
                 (6, '2026-01-05', 1500, 1500, 'DERIVED', '2026-01-05T07:00:00Z');"#,
    )
    .execute(&mut conn)
    .await
    .unwrap();

    sqlx::raw_sql(sqlx::AssertSqlSafe(v181.sql.as_str()))
        .execute(&mut conn)
        .await
        .unwrap();

    let given: Vec<(i64, String)> = sqlx::query_as(
        "SELECT account_id, date::text FROM balance_snapshot \
         WHERE statement_entered_at = created_at ORDER BY account_id, date",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(
        given,
        [
            (1, "2026-01-05".to_owned()),
            (1, "2026-01-06".to_owned()),
            (5, "2026-01-05".to_owned()),
        ]
    );
}

#[tokio::test]
async fn v156_refuses_a_malformed_isin() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    sqlx::raw_sql(
        "INSERT INTO family_member (id, display_name) VALUES (900, 'Doe');
         INSERT INTO account (id, name, type, currency, current_balance, member_id)
             VALUES (900, 'PEA', 'PEA', 'EUR', 0, 900);",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    for bad in ["lu1829219390", "LU182921939A", "LU18292193"] {
        let error = sqlx::query(
            "INSERT INTO account_holding (account_id, ticker, quantity, isin) VALUES (900, 'X', 1, $1)",
        )
        .bind(bad)
        .execute(&mut conn)
        .await
        .unwrap_err()
        .to_string();
        assert!(error.contains("isin"), "{bad}: {error}");
    }
}

const V168: &str = "V168__trade_republic_trades_as_transfer.sql";

#[tokio::test]
async fn v168_reclassifies_auto_tr_cash_legs_and_drops_unused_purchase_category() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let v168 = flyway::migrations()
        .unwrap()
        .into_iter()
        .find(|m| m.script == V168)
        .expect("V168 is embedded");

    sqlx::raw_sql(
        "INSERT INTO family_member (id, display_name) VALUES
             (901, 'Alice'),
             (902, 'Bob'),
             (903, 'Carol'),
             (904, 'Dave'),
             (905, 'Eve');
         INSERT INTO account (id, member_id, name, type, provider, currency, current_balance, is_manual) VALUES
             (910, 901, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', 100, FALSE),
             (920, 902, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', 100, FALSE),
             (921, 902, 'Other Bank', 'CHECKING', 'OtherBank', 'EUR', 100, FALSE),
             (930, 903, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', 100, FALSE),
             (940, 904, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', 100, FALSE),
             (950, 905, 'TR Cash', 'CHECKING', 'Trade Republic', 'EUR', 100, FALSE);
         INSERT INTO category (id, member_id, slug, name, kind, archived) VALUES
             (9101, 901, 'investissement', 'Investissement', 'TRANSFER'::category_kind, FALSE),
             (9102, 901, 'investissement-titres', 'Investissement', 'EXPENSE'::category_kind, FALSE),
             (9201, 902, 'investissement', 'Investissement', 'TRANSFER'::category_kind, FALSE),
             (9202, 902, 'investissement-titres', 'Investissement', 'EXPENSE'::category_kind, FALSE),
             (9301, 903, 'investissement', 'Investissement', 'TRANSFER'::category_kind, FALSE),
             (9302, 903, 'investissement-titres', 'Investissement', 'EXPENSE'::category_kind, FALSE),
             (9401, 904, 'investissement', 'Investissement', 'TRANSFER'::category_kind, TRUE),
             (9402, 904, 'investissement-titres', 'Investissement', 'EXPENSE'::category_kind, FALSE),
             (9501, 905, 'investissement', 'Investissement', 'EXPENSE'::category_kind, FALSE),
             (9502, 905, 'investissement-titres', 'Investissement', 'EXPENSE'::category_kind, FALSE);
         INSERT INTO \"transaction\"
             (id, account_id, date, description, amount, category, is_manual, category_manual, external_id, category_id)
         VALUES
             (9001, 910, '2026-01-05', 'BUY World ETF', -100, 'TRADING', FALSE, FALSE, 'tr-1_cash', 9102),
             (9002, 910, '2026-01-06', 'SELL World ETF', 50, 'trading', FALSE, FALSE, 'tr-2_cash', 9102),
             (9003, 920, '2026-01-05', 'Auto TR buy', -100, 'TRADING', FALSE, FALSE, 'tr-b1_cash', 9202),
             (9004, 920, '2026-01-06', 'Manual category', -200, 'TRADING', FALSE, TRUE, 'tr-b2_cash', 9202),
             (9005, 920, '2026-01-07', 'Manual row', -300, 'TRADING', TRUE, FALSE, 'tr-b3_cash', 9202),
             (9006, 921, '2026-01-08', 'Other bank', -50, 'TRADING', FALSE, FALSE, 'other-1_cash', 9202),
             (9007, 930, '2026-01-05', 'Auto TR buy', -100, 'TRADING', FALSE, FALSE, 'tr-c1_cash', 9302),
             (9008, 940, '2026-01-05', 'Archived target', -100, 'TRADING', FALSE, FALSE, 'tr-d1_cash', 9402),
             (9009, 950, '2026-01-05', 'Non-transfer target', -100, 'TRADING', FALSE, FALSE, 'tr-e1_cash', 9502);
         INSERT INTO budget (id, member_id, category_id, monthly_limit)
             VALUES (901, 903, 9302, 500.00);
         INSERT INTO categorization_rule (id, member_id, match_type, pattern, category_id)
             VALUES (901, 903, 'KEYWORD', 'etf', 9302);",
    )
    .execute(&mut conn)
    .await
    .unwrap();

    sqlx::raw_sql(sqlx::AssertSqlSafe(v168.sql.as_str()))
        .execute(&mut conn)
        .await
        .unwrap();

    let tx_categories: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT id, category_id FROM \"transaction\" ORDER BY id")
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert_eq!(
        tx_categories,
        vec![
            (9001, Some(9101)),
            (9002, Some(9101)),
            (9003, Some(9201)),
            (9004, Some(9202)),
            (9005, Some(9202)),
            (9006, Some(9202)),
            (9007, Some(9301)),
            (9008, Some(9402)),
            (9009, Some(9502)),
        ]
    );

    let remaining_old: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM category WHERE slug = 'investissement-titres' ORDER BY id",
    )
    .fetch_all(&mut conn)
    .await
    .unwrap();
    assert_eq!(remaining_old, vec![9202, 9302, 9402, 9502]);
}

const V185: &str = "V185__external_connector_session.sql";

/// Every column of the stored sessions, as text.
async fn stored_sessions(conn: &mut PgConnection) -> Vec<String> {
    sqlx::query_scalar("SELECT (to_jsonb(s) - 'connector_id' - 'connector_url' - 'connector_name')::text FROM sidecar_session s ORDER BY id")
        .fetch_all(conn)
        .await
        .unwrap()
}

#[tokio::test]
async fn v185_accepts_external_connectors_and_keeps_the_stored_sessions() {
    let db = fresh_database().await;
    let mut conn = connect(&db).await;
    let v185 = flyway::migrations()
        .unwrap()
        .into_iter()
        .find(|m| m.script == V185)
        .expect("V185 is embedded");

    // The table as the migration before left it, with sessions stored in it.
    sqlx::raw_sql(
        "ALTER TABLE sidecar_session DROP CONSTRAINT ck_sidecar_session_connector;
         ALTER TABLE sidecar_session DROP CONSTRAINT uq_sidecar_session_bank_member;
         ALTER TABLE sidecar_session DROP COLUMN connector_id;
         ALTER TABLE sidecar_session DROP COLUMN connector_url;
         ALTER TABLE sidecar_session DROP COLUMN connector_name;
         ALTER TABLE sidecar_session ADD CONSTRAINT uq_sidecar_session_bank_member UNIQUE (bank, member_id);
         INSERT INTO family_member (id, display_name) VALUES (901, 'Alice');
         INSERT INTO sidecar_session (bank, member_id, session_state, skipped_accounts, last_successful_sync_at)
             VALUES ('BOURSO', 901, 'a', '1', '2026-01-02T03:04:05Z');
         INSERT INTO sidecar_session (bank, member_id, session_state, region)
             VALUES ('BANQUE_POPULAIRE', 901, 'b', 'BRED');
         INSERT INTO sidecar_session (bank, member_id, session_state, sync_status, last_sync_error)
             VALUES ('PREMIERE_BRIQUE', 901, 'c', 'FAILED', 'CAPTCHA_BLOCKED');
         INSERT INTO sidecar_session (bank, member_id, session_state, encrypted_credentials)
             VALUES ('LINXEA', 901, 'd', 'enc');",
    )
    .execute(&mut conn)
    .await
    .unwrap();
    let before = stored_sessions(&mut conn).await;
    assert_eq!(before.len(), 4);

    sqlx::raw_sql(sqlx::AssertSqlSafe(v185.sql.as_str()))
        .execute(&mut conn)
        .await
        .unwrap();

    // Every stored session is the row it was, and belongs to no connector.
    assert_eq!(stored_sessions(&mut conn).await, before);
    let named: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sidecar_session WHERE connector_id <> '' OR connector_url IS NOT NULL OR connector_name IS NOT NULL",
    )
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(named, 0);

    // One session per member and connector, whatever the number of connectors.
    let external = |connector: &str| {
        format!(
            "INSERT INTO sidecar_session (bank, member_id, session_state, connector_id, connector_url, connector_name) \
             VALUES ('EXTERNAL', 901, 'e', '{connector}', 'http://my-club:8001', 'My Club')"
        )
    };
    for connector in ["my-club", "other"] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(external(connector)))
            .execute(&mut conn)
            .await
            .unwrap();
    }
    // Only an external session names a connector, and it always does.
    for refused in [
        external("my-club"),
        "INSERT INTO sidecar_session (bank, member_id, session_state) VALUES ('EXTERNAL', 901, 'x')".to_owned(),
        "INSERT INTO sidecar_session (bank, member_id, session_state, connector_id) VALUES ('EXTERNAL', 901, 'x', 'third')".to_owned(),
        "INSERT INTO sidecar_session (bank, member_id, session_state, connector_id) VALUES ('FORTUNEO', 901, 'x', 'third')".to_owned(),
        "UPDATE sidecar_session SET encrypted_credentials = 'enc' WHERE bank = 'EXTERNAL'".to_owned(),
        "UPDATE sidecar_session SET sync_status = 'FAILED', last_sync_error = 'KEYPAD_EXPIRED' WHERE bank = 'EXTERNAL'".to_owned(),
    ] {
        let outcome = sqlx::raw_sql(sqlx::AssertSqlSafe(refused.clone()))
            .execute(&mut conn)
            .await;
        assert!(outcome.is_err(), "{refused}");
    }
}
