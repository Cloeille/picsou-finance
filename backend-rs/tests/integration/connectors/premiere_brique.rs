//! La Première Brique over HTTP, the sidecar stubbed: the one-call sign-in, and a snapshot written
//! as one crowdfunding account with a line per loan and subscription, and the wallet, with the
//! session the sidecar refreshed. Synthetic figures only.

use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::AccountType;
use picsou::ledger::sidecar::SidecarBank;
use picsou::testing::{Client, TestApp};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::support::{
    admin, answer, app_with_sidecar, balances, check_kept_by_hand, d, fail, n, seed_relabelled,
    session_of, settle, store_session,
};

const URL: &str = "PREMIERE_BRIQUE_AUTH_URL";
const BANK: SidecarBank = SidecarBank::PremiereBrique;
const BASE: &str = "/api/premiere-brique";

fn loan(id: &str, name: &str, invested: &str, value: &str) -> Value {
    json!({
        "loanId": id, "kind": "OPERATION", "name": name, "status": "Finalisée",
        "investedEur": n(invested), "capitalRepaidEur": n("0"), "valueEur": n(value),
        "repaid": value == "0", "late": false
    })
}

fn pending(project: &str, amount: &str) -> Value {
    json!({
        "project": project, "amountEur": n(amount),
        "subscribedAt": "2026-12-05T10:00:00+01:00", "operationIds": ["op-1"]
    })
}

/// A portfolio answer: `pending` None stands for a wallet export the sidecar could not read.
fn snapshot(loans: Vec<Value>, wallet: &str, pending: Option<Vec<Value>>) -> Value {
    let total: Decimal = loans
        .iter()
        .map(|l| d(l["valueEur"].to_string().trim_matches('"')))
        .sum();
    json!({
        "currency": "EUR", "loans": loans, "loansTotalEur": n(&total.to_string()),
        "instalments": [], "walletEur": n(wallet),
        "walletOperations": if pending.is_some() { json!([]) } else { Value::Null },
        "walletOperationsTotalEur": if pending.is_some() { n(wallet) } else { Value::Null },
        "walletReconciled": if pending.is_some() { json!(true) } else { Value::Null },
        "pendingSubscriptions": pending.map_or(Value::Null, |p| json!(p)),
        "snapshotComplete": true,
        "sessionState": "{\"cookies\":[\"refreshed\"]}"
    })
}

async fn sync(app: &TestApp, client: &Client) -> Value {
    let queued = client.post(&format!("{BASE}/sync")).send().await;
    assert_eq!(queued.status, 202, "{}", queued.text());
    settle(app).await;
    client.get(&format!("{BASE}/status")).send().await.json()
}

/// (name, type, balance, invested) of the account with `external_id`, if any.
async fn account(
    app: &TestApp,
    external_id: &str,
) -> Option<(i64, String, String, Decimal, Option<Decimal>)> {
    picsou::db::query_as(
        "SELECT id, name, type::text, current_balance, provider_invested_eur FROM account \
         WHERE external_account_id = $1 AND deleted_at IS NULL",
    )
    .bind(external_id)
    .fetch_optional(&app.state.db)
    .await
    .unwrap()
}

const LOANS: &str = "premiere_brique_loans";

/// (ticker, name, value, gain) of the loans account's lines, by name.
async fn lines(app: &TestApp) -> Vec<(String, String, Decimal, Decimal)> {
    picsou::db::query_as(
        "SELECT h.ticker, h.name, h.provider_value_eur, h.provider_pnl_eur FROM account_holding h \
         JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = $1 AND a.deleted_at IS NULL ORDER BY h.name",
    )
    .bind(LOANS)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_sign_in_stores_the_session_and_its_import_writes_every_account() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/initiate",
        json!({ "processId": null, "mfaRequired": false, "mfaType": null, "sessionState": "{\"cookies\":[]}" }),
    )
    .await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![
                loan("L1", "Projet Alpha", "1000", "750"),
                loan("L2", "Projet Beta", "500", "0"),
            ],
            "12.34",
            Some(vec![pending("Résidence Sapin 🎄", "250")]),
        ),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let signed_in = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send()
        .await;
    assert_eq!(signed_in.status, 200, "{}", signed_in.text());
    assert_eq!(signed_in.json()["isActive"], true);
    settle(&app).await;

    let status: Value = client.get(&format!("{BASE}/status")).send().await.json();
    assert_eq!(status["syncStatus"], "SUCCESS", "{status}");
    let loans = account(&app, LOANS).await.unwrap();
    assert_eq!((loans.2.as_str(), loans.3), ("CROWDFUNDING", d("1000")));
    // A loan repaid before its first import gets no line, and no loan gets an account.
    let written = lines(&app).await;
    assert_eq!(
        written
            .iter()
            .map(|l| (l.1.as_str(), l.2))
            .collect::<Vec<_>>(),
        vec![("Projet Alpha", d("750")), ("Résidence Sapin", d("250"))]
    );
    assert!(written[0].0.starts_with("LPB-OPERATION-"), "{written:?}");
    assert!(account(&app, "premiere_brique_loan_L1").await.is_none());
    let wallet = account(&app, "premiere_brique_wallet").await.unwrap();
    assert_eq!((wallet.2.as_str(), wallet.3), ("CHECKING", d("12.34")));
    // The session the sidecar refreshed replaces the one the sign-in stored.
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "{\"cookies\":[\"refreshed\"]}"
    );
}

#[tokio::test]
async fn a_line_costs_the_capital_still_owed_so_repaid_capital_is_no_loss() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "600")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let holdings: Value = client
        .get(&format!("/api/accounts/{id}/holdings"))
        .send()
        .await
        .json();
    let figure = |field: &str| holdings[0][field].as_f64();
    assert_eq!(
        (
            figure("currentValueEur"),
            figure("costBasisEur"),
            figure("pnlEur")
        ),
        (Some(600.0), Some(600.0), Some(0.0)),
        "{holdings}"
    );
    // The day's snapshot agrees: no loss on the 400 already repaid.
    let (balance, invested): (Decimal, Decimal) = picsou::db::query_as(
        "SELECT balance, invested_amount FROM balance_snapshot WHERE account_id = $1",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((balance, invested), (d("600"), d("600")));
}

#[tokio::test]
async fn the_accounts_per_loan_an_earlier_import_wrote_are_removed() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let now = app.state.clock.now();
    // The member renamed one provider label: the external id still says where it came from.
    for (external_id, name, provider, account_type, balance) in [
        (
            "premiere_brique_loan_L1",
            "Projet Alpha",
            "LPB",
            AccountType::Crowdfunding,
            "750",
        ),
        (
            "premiere_brique_pending_le-sapin",
            "Mon Sapin",
            "La Première Brique",
            AccountType::Crowdfunding,
            "300",
        ),
        (
            "premiere_brique_wallet",
            "La Première Brique",
            "La Première Brique",
            AccountType::Checking,
            "0",
        ),
    ] {
        let mut draft = NewAccount::new(member_id, name, account_type);
        draft.provider = Some(provider.to_owned());
        draft.external_account_id = Some(external_id.to_owned());
        draft.is_manual = false;
        draft.current_balance = d(balance);
        accounts::insert(&app.state.db, &draft, now).await.unwrap();
    }
    // Last seen by an import a few days before this one.
    let seen: chrono::DateTime<chrono::Utc> = "2026-01-10T08:00:00Z".parse().unwrap();
    picsou::db::query("UPDATE account SET last_synced_at = $1 WHERE external_account_id = $2")
        .bind(seen)
        .bind("premiere_brique_pending_le-sapin")
        .execute(&app.state.db)
        .await
        .unwrap();
    // The first read after them cannot be trusted with the subscriptions: the one the
    // subscription account held is carried over, not dropped.
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("L1", "Projet Alpha", "1000", "750")], "5", None),
    )
    .await;

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(account(&app, "premiere_brique_loan_L1").await.is_none());
    assert!(
        account(&app, "premiere_brique_pending_le-sapin")
            .await
            .is_none()
    );
    // The wallet is not one of them: the same account carries on.
    assert_eq!(
        account(&app, "premiere_brique_wallet").await.unwrap().3,
        d("5")
    );
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("1050"));
    assert_eq!(
        lines(&app)
            .await
            .iter()
            .map(|l| (l.1.as_str(), l.2))
            .collect::<Vec<_>>(),
        vec![("Mon Sapin", d("300")), ("Projet Alpha", d("750"))]
    );
    // This read did not confirm it: it keeps the time it was last seen.
    let carried: Option<chrono::DateTime<chrono::Utc>> = picsou::db::query_scalar(
        "SELECT h.last_synced_at FROM account_holding h JOIN account a ON a.id = h.account_id \
         WHERE a.external_account_id = $1 AND h.name = 'Mon Sapin'",
    )
    .bind(LOANS)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(carried, Some(seen));
    let live: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM account WHERE external_account_id LIKE 'premiere_brique_%' \
         AND deleted_at IS NULL",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(live, 2);
}

#[tokio::test]
async fn the_loans_account_stays_hidden_when_the_accounts_it_replaces_were() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let now = app.state.clock.now();
    for external_id in ["premiere_brique_loan_L1", "premiere_brique_loan_L2"] {
        let mut draft = NewAccount::new(member_id, "Ancien", AccountType::Crowdfunding);
        draft.provider = Some("La Première Brique".to_owned());
        draft.external_account_id = Some(external_id.to_owned());
        draft.is_manual = false;
        let id = accounts::insert(&app.state.db, &draft, now)
            .await
            .unwrap()
            .id;
        picsou::db::query("UPDATE account SET hidden = TRUE WHERE id = $1")
            .bind(id)
            .execute(&app.state.db)
            .await
            .unwrap();
    }
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "750")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let hidden: bool = picsou::db::query_scalar("SELECT hidden FROM account WHERE id = $1")
        .bind(id)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(hidden);
}

/// Day → net worth of every past day of the dashboard's curve and of `/history` over `ids`.
async fn past_curves(
    client: &Client,
    ids: &[i64],
    today: &str,
) -> (Vec<(String, f64)>, Vec<(String, f64)>) {
    let past = |points: &Value| -> Vec<(String, f64)> {
        points
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["date"].as_str().unwrap() < today)
            .map(|p| {
                (
                    p["date"].as_str().unwrap().to_owned(),
                    p["total"].as_f64().unwrap(),
                )
            })
            .collect()
    };
    let dashboard: Value = client.get("/api/dashboard").send().await.json();
    let ids = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
    // No account given: the dashboard's curve alone.
    let history: Value = if ids.is_empty() {
        json!([])
    } else {
        client
            .get(&format!("/api/history?accountIds={ids}&months=1"))
            .send()
            .await
            .json()
    };
    (past(&dashboard["netWorthHistory"]), past(&history))
}

#[tokio::test]
async fn the_migration_keeps_the_past_curve_and_the_goals_and_leaves_nothing_to_restore() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-16T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let now = app.state.clock.now();
    // A loan imported on the 13th, repaid in part on the 15th; a subscription seen on the 14th.
    let mut old = Vec::new();
    for (external_id, name, points) in [
        (
            "premiere_brique_loan_L1",
            "Projet Alpha",
            // Read again this morning, before the migration: that day is the sync's, never copied.
            vec![
                ("2026-12-13", "1000"),
                ("2026-12-15", "900"),
                ("2026-12-16", "950"),
            ],
        ),
        (
            "premiere_brique_pending_le-sapin",
            "Le Sapin",
            vec![("2026-12-14", "300")],
        ),
    ] {
        let mut draft = NewAccount::new(member_id, name, AccountType::Crowdfunding);
        draft.provider = Some("La Première Brique".to_owned());
        draft.external_account_id = Some(external_id.to_owned());
        draft.is_manual = false;
        draft.current_balance = d(points.last().unwrap().1);
        let id = accounts::insert(&app.state.db, &draft, now)
            .await
            .unwrap()
            .id;
        for (date, balance) in points {
            picsou::db::query(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
                 VALUES ($1, $2, $3, $3, $4, 'DERIVED')",
            )
            .bind(id)
            .bind(date.parse::<chrono::NaiveDate>().unwrap())
            .bind(d(balance))
            .bind(now)
            .execute(&app.state.db)
            .await
            .unwrap();
        }
        old.push(id);
    }
    // A repaid loan's account, kept at 0: it holds no money, so a goal needs not count it.
    let repaid = old_account(
        &app,
        member_id,
        "premiere_brique_loan_L0",
        false,
        &[("2026-12-12", "0")],
    )
    .await;
    old.push(repaid);
    let goal = client
        .post("/api/goals")
        .json(&json!({
            "name": "Apport", "type": "SAVINGS_TARGET", "targetAmount": 10000,
            "deadline": "2027-01-31", "accountIds": [old[0], old[1]]
        }))
        .send()
        .await;
    assert_eq!(goal.status, 201, "{}", goal.text());
    let goal_id = goal.json()["id"].as_i64().unwrap();
    // A goal that counted only the loan: it would count every loan once migrated, so it loses LPB.
    let partial = client
        .post("/api/goals")
        .json(&json!({
            "name": "Travaux", "type": "SAVINGS_TARGET", "targetAmount": 5000,
            "deadline": "2027-01-31", "accountIds": [old[0]]
        }))
        .send()
        .await;
    assert_eq!(partial.status, 201, "{}", partial.text());
    let partial_id = partial.json()["id"].as_i64().unwrap();
    // An old account the member turned manual (and retyped) is theirs: neither copied nor deleted.
    let mut kept = NewAccount::new(member_id, "Prêt repris", AccountType::PeerLoan);
    kept.provider = Some("La Première Brique".to_owned());
    kept.external_account_id = Some("premiere_brique_loan_kept".to_owned());
    kept.is_manual = true;
    kept.current_balance = d("50");
    let kept = accounts::insert(&app.state.db, &kept, now)
        .await
        .unwrap()
        .id;
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, 50, 50, $3, 'DERIVED')",
    )
    .bind(kept)
    .bind("2026-12-14".parse::<chrono::NaiveDate>().unwrap())
    .bind(now)
    .execute(&app.state.db)
    .await
    .unwrap();
    old.push(kept);
    let before = past_curves(&client, &old, "2026-12-16").await;
    assert!(
        before
            .0
            .iter()
            .any(|(day, total)| day == "2026-12-15" && *total == 1250.0)
    );

    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "900")],
            "0",
            Some(vec![pending("Le Sapin", "300")]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let loans = account(&app, LOANS).await.unwrap().0;
    assert_eq!(
        account(&app, "premiere_brique_loan_kept").await.unwrap().3,
        d("50")
    );
    // The copy stops at yesterday: today's point is the one the sync wrote from its lines.
    let today_point: Decimal = picsou::db::query_scalar(
        "SELECT balance FROM balance_snapshot WHERE account_id = $1 AND date = $2",
    )
    .bind(loans)
    .bind("2026-12-16".parse::<chrono::NaiveDate>().unwrap())
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(today_point, d("1200"));
    // Every past day the same, each counted once; today, the loans account alone.
    assert_eq!(
        past_curves(&client, &[loans, kept], "2026-12-16").await,
        before
    );
    let today: Value = client.get("/api/dashboard").send().await.json();
    assert_eq!(today["totalNetWorth"].as_f64(), Some(1250.0));
    // The goal counts the loans account; the old accounts are gone, not in the bin.
    let linked: Vec<i64> =
        picsou::db::query_scalar("SELECT account_id FROM goal_account WHERE goal_id = $1")
            .bind(goal_id)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(linked, vec![loans]);
    let partial_links: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM goal_account WHERE goal_id = $1")
            .bind(partial_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        partial_links, 0,
        "a goal that counted some old accounts loses LPB"
    );
    // Matched in Rust: in SQL, `_` would also match the loans account's own id.
    let ids: Vec<String> = picsou::db::query_scalar(
        "SELECT external_account_id FROM account \
         WHERE external_account_id IS NOT NULL AND is_manual = FALSE",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert!(
        !ids.iter().any(|id| id.starts_with("premiere_brique_loan_")
            || id.starts_with("premiere_brique_pending_")),
        "{ids:?}"
    );
    let deleted: Value = client.get("/api/accounts/deleted").send().await.json();
    assert_eq!(deleted.as_array().map(Vec::len), Some(0), "{deleted}");

    // A second import changes nothing.
    let points: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot WHERE account_id = $1")
            .bind(loans)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        past_curves(&client, &[loans, kept], "2026-12-16").await,
        before
    );
    let again: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot WHERE account_id = $1")
            .bind(loans)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(again, points);
}

/// An old account per loan, as #1107 wrote it, with one point a day given.
async fn old_account(
    app: &TestApp,
    member_id: i64,
    external_id: &str,
    hidden: bool,
    points: &[(&str, &str)],
) -> i64 {
    let now = app.state.clock.now();
    let mut draft = NewAccount::new(member_id, "Ancien", AccountType::Crowdfunding);
    draft.provider = Some("La Première Brique".to_owned());
    draft.external_account_id = Some(external_id.to_owned());
    draft.is_manual = false;
    draft.current_balance = d(points.last().map_or("0", |p| p.1));
    let id = accounts::insert(&app.state.db, &draft, now)
        .await
        .unwrap()
        .id;
    picsou::db::query("UPDATE account SET hidden = $2 WHERE id = $1")
        .bind(id)
        .bind(hidden)
        .execute(&app.state.db)
        .await
        .unwrap();
    for (date, balance) in points {
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ($1, $2, $3, $3, $4, 'DERIVED')",
        )
        .bind(id)
        .bind(date.parse::<chrono::NaiveDate>().unwrap())
        .bind(d(balance))
        .bind(now)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    id
}

/// Two curves read the same way a chart reads them: on every date of either, the latest value on
/// or before it. The migration writes a point a day where the old accounts had a few.
fn assert_same_curve(left: &[(String, f64)], right: &[(String, f64)]) {
    let at = |curve: &[(String, f64)], day: &str| {
        curve
            .iter()
            .rfind(|(d, _)| d.as_str() <= day)
            .map(|(_, v)| *v)
    };
    let mut days: Vec<&str> = left.iter().chain(right).map(|(d, _)| d.as_str()).collect();
    days.sort_unstable();
    days.dedup();
    for day in days {
        assert_eq!(
            at(left, day),
            at(right, day),
            "on {day}: {left:?} vs {right:?}"
        );
    }
}

#[tokio::test]
async fn a_hidden_old_account_stays_out_of_the_curve_and_one_restored_later_is_only_removed() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-16T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    old_account(
        &app,
        member_id,
        "premiere_brique_loan_L1",
        false,
        &[("2026-12-13", "1000")],
    )
    .await;
    // Hidden: in no net worth the member saw, so in no past day of the loans account either.
    let hidden = old_account(
        &app,
        member_id,
        "premiere_brique_loan_L2",
        true,
        &[("2026-12-13", "4000")],
    )
    .await;
    add_transaction(&app, hidden, "Hidden note", None).await;
    let before = past_curves(&client, &[], "2026-12-16").await.0;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![
                loan("L1", "Projet Alpha", "1000", "1000"),
                loan("L2", "Projet Beta", "4000", "4000"),
            ],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_same_curve(&past_curves(&client, &[], "2026-12-16").await.0, &before);
    // Its transaction moved into a visible account: kept, out of the budget as it was.
    let neutral: bool = picsou::db::query_scalar(
        "SELECT budget_neutral FROM transaction WHERE description = 'Hidden note'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(neutral);

    // An old account that shows up after the migration (deleted before it, then restored): it was
    // in no curve, and the loans account's days are written. It goes, the import does not fail.
    let loans = account(&app, LOANS).await.unwrap().0;
    old_account(
        &app,
        member_id,
        "premiere_brique_loan_L3",
        false,
        &[("2026-12-14", "700")],
    )
    .await;
    let points: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot WHERE account_id = $1")
            .bind(loans)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(account(&app, "premiere_brique_loan_L3").await.is_none());
    assert_same_curve(&past_curves(&client, &[], "2026-12-16").await.0, &before);
    let again: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM balance_snapshot WHERE account_id = $1")
            .bind(loans)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(again, points);
}

/// Adds a transaction to `account`, with an external id or none.
async fn add_transaction(
    app: &TestApp,
    account: i64,
    description: &str,
    external_id: Option<&str>,
) {
    picsou::db::query(
        "INSERT INTO transaction (account_id, date, description, amount, native_currency, is_manual, \
         external_id) VALUES ($1, $2, $3, 100, 'EUR', TRUE, $4)",
    )
    .bind(account)
    .bind("2026-12-14".parse::<chrono::NaiveDate>().unwrap())
    .bind(description)
    .bind(external_id)
    .execute(&app.state.db)
    .await
    .unwrap();
}

/// The descriptions of the transactions on `account`, sorted.
async fn descriptions(app: &TestApp, account: i64) -> Vec<String> {
    picsou::db::query_scalar(
        "SELECT description FROM transaction WHERE account_id = $1 ORDER BY description",
    )
    .bind(account)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn a_loans_account_the_member_made_manual_is_never_overwritten() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    picsou::db::query(
        "UPDATE account SET is_manual = TRUE, name = 'Mes prêts', current_balance = 5 \
         WHERE external_account_id = $1",
    )
    .bind(LOANS)
    .execute(&app.state.db)
    .await
    .unwrap();
    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "900")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let mine = account(&app, LOANS).await.unwrap();
    assert_eq!((mine.1.as_str(), mine.3), ("Mes prêts", d("5")));
    // No second loans account either.
    let count: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM account WHERE type = 'CROWDFUNDING' AND deleted_at IS NULL",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn a_goal_on_repaid_loans_only_keeps_its_link() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Every old account is at 0: the goal counted 0 € of La Première Brique, and still links it.
    let repaid = old_account(
        &app,
        member_id,
        "premiere_brique_loan_L1",
        false,
        &[("2026-01-10", "0")],
    )
    .await;
    let goal = client
        .post("/api/goals")
        .json(&json!({
            "name": "Apport", "type": "SAVINGS_TARGET", "targetAmount": 1000,
            "deadline": "2027-01-31", "accountIds": [repaid]
        }))
        .send()
        .await;
    assert_eq!(goal.status, 201, "{}", goal.text());
    let goal_id = goal.json()["id"].as_i64().unwrap();
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "0")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let loans = account(&app, LOANS).await.unwrap().0;
    let linked: Vec<i64> =
        picsou::db::query_scalar("SELECT account_id FROM goal_account WHERE goal_id = $1")
            .bind(goal_id)
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(linked, vec![loans]);
}

#[tokio::test]
async fn a_goal_on_repaid_loans_only_does_not_count_a_new_loan() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let repaid = old_account(
        &app,
        member_id,
        "premiere_brique_loan_L1",
        false,
        &[("2026-01-10", "0")],
    )
    .await;
    let goal = client
        .post("/api/goals")
        .json(&json!({
            "name": "Apport", "type": "SAVINGS_TARGET", "targetAmount": 1000,
            "deadline": "2027-01-31", "accountIds": [repaid]
        }))
        .send()
        .await;
    assert_eq!(goal.status, 201, "{}", goal.text());
    let goal_id = goal.json()["id"].as_i64().unwrap();
    // A loan made since the old connector's last import: the loans account holds 5,000 €.
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![
                loan("L1", "Projet Alpha", "1000", "0"),
                loan("L2", "Projet Beta", "5000", "5000"),
            ],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let links: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM goal_account WHERE goal_id = $1")
            .bind(goal_id)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        links, 0,
        "a goal that counted 0 € does not start counting 5,000 €"
    );
}

#[tokio::test]
async fn two_old_subscription_accounts_of_one_project_add_up() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // One external id under two provider labels: two accounts, one project.
    let now = app.state.clock.now();
    for (provider, balance) in [("La Première Brique", "100"), ("LPB", "50")] {
        let mut draft = NewAccount::new(member_id, "Zeta", AccountType::Crowdfunding);
        draft.provider = Some(provider.to_owned());
        draft.external_account_id = Some("premiere_brique_pending_projet-zeta".to_owned());
        draft.is_manual = false;
        draft.current_balance = d(balance);
        accounts::insert(&app.state.db, &draft, now).await.unwrap();
    }
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", None)).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("150"));
}

#[tokio::test]
async fn without_a_loans_account_the_old_accounts_are_left_alone() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // The member deletes the loans account, then an old account comes back from the bin.
    picsou::db::query(
        "UPDATE account SET deleted_at = CURRENT_TIMESTAMP WHERE external_account_id = $1",
    )
    .bind(LOANS)
    .execute(&app.state.db)
    .await
    .unwrap();
    old_account(
        &app,
        member_id,
        "premiere_brique_loan_L1",
        false,
        &[("2026-12-14", "700")],
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        account(&app, "premiere_brique_loan_L1").await.unwrap().3,
        d("700")
    );
}

#[tokio::test]
async fn a_subscription_account_restored_after_the_migration_is_only_removed() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    old_account(
        &app,
        member_id,
        "premiere_brique_pending_projet-zeta",
        false,
        &[("2026-12-14", "300")],
    )
    .await;
    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("L1", "Projet Alpha", "1000", "1000")], "0", None),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(
        account(&app, "premiere_brique_pending_projet-zeta")
            .await
            .is_none()
    );
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("1000"));
}

#[tokio::test]
async fn what_the_member_typed_on_an_old_account_moves_to_the_loans_account() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-16T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let old = old_account(
        &app,
        member_id,
        "premiere_brique_loan_L1",
        false,
        &[("2026-12-13", "1000")],
    )
    .await;
    add_transaction(&app, old, "Note", None).await;
    add_transaction(&app, old, "Imported", Some("csv:1")).await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let loans = account(&app, LOANS).await.unwrap();
    assert_eq!(descriptions(&app, loans.0).await, ["Imported", "Note"]);
    // A crowdfunding account's balance is its lines': the transactions move nothing.
    assert_eq!(loans.3, d("1000"));
    assert!(account(&app, "premiere_brique_loan_L1").await.is_none());

    // An old account that shows up later, with the same imported line and one of its own: the
    // copy of a line the loans account holds goes with it, the other moves.
    let again = old_account(&app, member_id, "premiere_brique_loan_L2", false, &[]).await;
    add_transaction(&app, again, "Imported", Some("csv:1")).await;
    add_transaction(&app, again, "Other note", None).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        descriptions(&app, loans.0).await,
        ["Imported", "Note", "Other note"]
    );
    assert!(account(&app, "premiere_brique_loan_L2").await.is_none());
}

#[tokio::test]
async fn a_subscription_whose_collection_closed_becomes_its_loan() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Le Sapin 🎄", "250")])),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let account_id = account(&app, LOANS).await.unwrap().0;

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L9", "Le Sapin", "250", "250")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let loans = account(&app, LOANS).await.unwrap();
    assert_eq!(loans.0, account_id, "the same account carries on");
    assert_eq!(loans.3, d("250"));
    let written = lines(&app).await;
    assert_eq!(written.len(), 1);
    assert!(written[0].0.starts_with("LPB-OPERATION-"));
    assert_eq!(written[0].2, d("250"));
}

#[tokio::test]
async fn a_new_subscription_to_a_funded_project_updates_its_line() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("hash-of-january", "Projet Alpha", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    let before = lines(&app).await;

    // The same loan, more invested: LPB now dates it to the second subscription, which changes
    // the sidecar's loan id.
    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("hash-of-june", "Projet Alpha", "1500", "1500")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let after = lines(&app).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].0, before[0].0, "one line, the same one");
    assert_eq!(after[0].2, d("1500"));
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("1500"));
}

#[tokio::test]
async fn a_project_name_that_loses_its_emoji_keeps_its_line() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Le Cabas 🎄", "1000", "1000")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    let before = lines(&app).await;

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Le Cabas", "1000", "900")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let after = lines(&app).await;
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].0, before[0].0);
    assert_eq!((after[0].1.as_str(), after[0].2), ("Le Cabas", d("900")));
}

#[tokio::test]
async fn never_lent_and_nothing_collecting_writes_no_loans_account() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "5", Some(vec![]))).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(account(&app, LOANS).await.is_none());
    assert_eq!(
        account(&app, "premiere_brique_wallet").await.unwrap().3,
        d("5")
    );
}

#[tokio::test]
async fn only_repaid_loans_on_the_first_import_write_a_loans_account_at_zero() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "0")],
            "5",
            Some(vec![]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // The repaid loans need an account to be shown from: it holds no line and is worth 0.
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("0"));
    assert!(lines(&app).await.is_empty());
}

#[tokio::test]
async fn a_cancelled_subscription_goes_but_an_unread_wallet_export_changes_nothing() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Projet Zeta", "300")])),
    )
    .await;
    sync(&app, &client).await;

    // The wallet export failed: the subscriptions are unknown, not gone.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", None)).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("300"));
    assert_eq!(lines(&app).await[0].1, "Projet Zeta");

    // Read again, without it: cancelled.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", Some(vec![]))).await;
    sync(&app, &client).await;
    assert_eq!(account(&app, LOANS).await.unwrap().3, Decimal::ZERO);
    assert!(lines(&app).await.is_empty());
}

#[tokio::test]
async fn a_repaid_loan_leaves_the_account() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "400")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Projet Alpha", "1000", "0")],
            "0",
            Some(vec![]),
        ),
    )
    .await;
    sync(&app, &client).await;
    assert_eq!(account(&app, LOANS).await.unwrap().3, Decimal::ZERO);
    assert!(lines(&app).await.is_empty());
}

#[tokio::test]
async fn loans_that_miss_their_total_fail_the_import_and_write_nothing() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "0",
        Some(vec![]),
    );
    body["loansTotalEur"] = n("751");
    answer(&sidecar, "/portfolio", body).await;

    let status = sync(&app, &client).await;
    assert_eq!(
        (
            status["syncStatus"].clone(),
            status["lastSyncError"].clone()
        ),
        (json!("FAILED"), json!("PORTFOLIO_INCOMPLETE"))
    );
    assert!(account(&app, LOANS).await.is_none());
}

#[tokio::test]
async fn a_loan_named_without_a_letter_or_digit_fails_the_import() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Its project key is empty: two such loans would share one line.
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("L1", "🏠🏠", "1000", "1000")], "0", Some(vec![])),
    )
    .await;
    let status = sync(&app, &client).await;
    assert_eq!(status["lastSyncError"], "INVALID_DATA", "{status}");
    assert!(account(&app, LOANS).await.is_none());
}

#[tokio::test]
async fn an_expired_session_ends_it_and_a_refused_recaptcha_keeps_its_code() {
    let sidecar = MockServer::start().await;
    fail(
        &sidecar,
        "/portfolio",
        401,
        json!({ "detail": "SESSION_EXPIRED" }),
    )
    .await;
    fail(
        &sidecar,
        "/initiate",
        403,
        json!({ "detail": "CAPTCHA_BLOCKED" }),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;

    let status = sync(&app, &client).await;
    assert_eq!(status["lastSyncError"], "SESSION_EXPIRED");
    assert!(!session_of(&app, BANK, member_id).await.unwrap().active);

    let refused = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send()
        .await;
    assert_eq!(
        refused.json()["code"],
        "CAPTCHA_BLOCKED",
        "{}",
        refused.text()
    );
}

#[tokio::test]
async fn a_blank_field_is_refused_before_the_sidecar_is_called() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, _) = admin(&app).await;
    let refused = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": " ", "password": "secret" }))
        .send()
        .await;
    assert_eq!(refused.status, 422, "{}", refused.text());
    assert!(sidecar.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_collection_closing_while_the_wallet_export_failed_counts_the_money_once() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Le Sapin 🎄", "1000")])),
    )
    .await;
    sync(&app, &client).await;

    sidecar.reset().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("L9", "Le Sapin", "1000", "1000")], "0", None),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // The stored subscription line gives way to the loan: never the money twice.
    let written = lines(&app).await;
    assert_eq!(written.len(), 1);
    assert!(written[0].0.starts_with("LPB-OPERATION-"));
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("1000"));
}

#[tokio::test]
async fn a_subscription_the_sidecar_still_lists_is_not_counted_once_its_project_has_a_loan() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(
            vec![loan("L1", "Le Sapin", "500", "500")],
            "0",
            Some(vec![
                pending("Le Sapin 🎄", "500"),
                pending("Projet Zeta", "100"),
                pending("PROJET ZETA", "50"),
            ]),
        ),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // Two labels with one key add up instead of overwriting each other.
    assert_eq!(
        lines(&app)
            .await
            .iter()
            .map(|l| (l.1.as_str(), l.2))
            .collect::<Vec<_>>(),
        vec![("Le Sapin", d("500")), ("Projet Zeta", d("150"))]
    );
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("650"));
}

#[tokio::test]
async fn a_refused_read_still_keeps_the_cookies_lpb_rewrote() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "0",
        Some(vec![]),
    );
    body["loansTotalEur"] = n("751");
    answer(&sidecar, "/portfolio", body).await;

    assert_eq!(
        sync(&app, &client).await["lastSyncError"],
        "PORTFOLIO_INCOMPLETE"
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "{\"cookies\":[\"refreshed\"]}"
    );
}

#[tokio::test]
async fn a_disconnect_during_the_sign_in_is_not_undone_by_it() {
    let sidecar = MockServer::start().await;
    // The sidecar holds its answer for 2 s; the test disconnects as soon as the sign-in reached
    // it, so the disconnect always lands while the sign-in waits.
    let reached = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = reached.clone();
    wiremock::Mock::given(wiremock::matchers::method("POST"))
        .and(wiremock::matchers::path("/initiate"))
        .respond_with(move |_: &wiremock::Request| {
            seen.store(true, std::sync::atomic::Ordering::SeqCst);
            wiremock::ResponseTemplate::new(200)
                .set_body_json(json!({ "mfaRequired": false, "sessionState": "{\"cookies\":[]}" }))
                .set_delay(std::time::Duration::from_secs(2))
        })
        .mount(&sidecar)
        .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;

    let signing_in = client
        .post(&format!("{BASE}/auth"))
        .json(&json!({ "email": "member@example.com", "password": "secret" }))
        .send();
    let disconnecting = async {
        while !reached.load(std::sync::atomic::Ordering::SeqCst) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        client.delete(&format!("{BASE}/session")).send().await
    };
    let (signed_in, disconnected) = tokio::join!(signing_in, disconnecting);

    assert_eq!(disconnected.status, 204);
    assert_ne!(signed_in.status, 200, "{}", signed_in.text());
    assert!(session_of(&app, BANK, member_id).await.is_none());
}

#[tokio::test]
async fn an_unreconciled_wallet_leaves_the_subscriptions_as_they_were() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![], "0", Some(vec![pending("Projet Zeta", "300")])),
    )
    .await;
    sync(&app, &client).await;

    // A subscription made between the balance and the operations: both would hold it.
    sidecar.reset().await;
    let mut body = snapshot(
        vec![],
        "1000",
        Some(vec![
            pending("Projet Zeta", "300"),
            pending("Projet Eta", "1000"),
        ]),
    );
    body["walletReconciled"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let written = lines(&app).await;
    assert_eq!(written.len(), 1);
    assert_eq!(
        (written[0].1.as_str(), written[0].2),
        ("Projet Zeta", d("300"))
    );
}

#[tokio::test]
async fn verified_cookie_renewal_survives_failed_collection() {
    super::support::check_cookie_renewal(BANK, URL, "/portfolio", None, ".lapremierebrique.fr")
        .await;
}

#[tokio::test]
async fn a_renewal_survives_rollback_of_the_account_write() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, owner) = admin(&app).await;
    store_session(&app, BANK, owner, "before").await;
    let db = &app.state.db;
    // Force a rollback after the accounts were written, in the same transaction
    // as the SUCCESS transition. A replacement cookie is already valid by then.
    db.execute_batch(if db.is_sqlite() {
        "CREATE TRIGGER refuse_commit BEFORE UPDATE ON sidecar_session \
         WHEN NEW.sync_status = 'SUCCESS' BEGIN SELECT RAISE(ABORT, 'commit failed'); END;"
    } else {
        "CREATE FUNCTION refuse_commit() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN RAISE EXCEPTION 'commit failed'; END $$; \
         CREATE TRIGGER refuse_commit BEFORE UPDATE ON sidecar_session \
         FOR EACH ROW WHEN (NEW.sync_status = 'SUCCESS') EXECUTE FUNCTION refuse_commit();"
    })
    .await
    .unwrap();
    let mut body = snapshot(vec![], "41", None);
    body["sessionState"] = json!("replacement");
    answer(&sidecar, "/portfolio", body).await;
    let failed = sync(&app, &client).await;
    assert_eq!(failed["lastSyncError"], "INTERNAL_ERROR");
    assert_eq!(failed["isActive"], true);
    assert_eq!(
        super::support::count(&app, "SELECT count(*) FROM account").await,
        0
    );
    db.execute_batch(if db.is_sqlite() {
        "DROP TRIGGER refuse_commit"
    } else {
        "DROP TRIGGER refuse_commit ON sidecar_session"
    })
    .await
    .unwrap();
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "42", None)).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let requests = sidecar.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].body_json::<Value>().unwrap(),
        json!({"sessionState":"replacement"})
    );
}

fn operation(id: &str, kind: &str, amount: &str, at: &str) -> Value {
    json!({
        "operationId": id, "kind": kind, "label": format!("{kind} {id}"), "project": null,
        "instalmentNumber": null, "method": null, "amountEur": n(amount), "status": "Réussi",
        "succeeded": true, "executedAt": at
    })
}

/// (description, amount) of the wallet's transactions, oldest first.
async fn wallet_transactions(app: &TestApp) -> Vec<(String, Decimal)> {
    let wallet = account(app, "premiere_brique_wallet").await.unwrap().0;
    picsou::db::query_as(
        "SELECT description, amount FROM transaction WHERE account_id = $1 ORDER BY date, id",
    )
    .bind(wallet)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

async fn category_of(app: &TestApp, description: &str) -> Option<String> {
    picsou::db::query_scalar(
        "SELECT c.slug FROM \"transaction\" t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.description = $1",
    )
    .bind(description)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn wallet_operations_become_gross_transactions_and_taxes_once() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    // Before the sign-in: moving the clock afterwards would age its session.
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut operations = vec![
        operation("top-up", "TOP_UP", "1000.00", "2026-12-01T10:00:00+01:00"),
        operation(
            "subscription",
            "SUBSCRIPTION",
            "-500.00",
            "2026-12-02T10:00:00+01:00",
        ),
        operation(
            "repayment",
            "REPAYMENT",
            "10.00",
            "2026-12-06T05:47:00+01:00",
        ),
        operation("csg", "CSG_CRDS", "-1.00", "2026-12-06T05:47:01+01:00"),
        operation("ir", "INCOME_TAX", "-0.70", "2026-12-06T05:47:01+01:00"),
        // An hour old, its withholdings not in the export yet: written gross all the same.
        operation("fresh", "REPAYMENT", "5.00", "2026-12-10T11:00:00+01:00"),
    ];
    let mut failed = operation("failed", "TOP_UP", "50.00", "2026-12-03T10:00:00+01:00");
    failed["succeeded"] = json!(false);
    failed["status"] = json!("Échec");
    operations.push(failed);
    operations[2]["project"] = json!("Projet Alpha 🏗️");
    operations[2]["instalmentNumber"] = json!(2);
    operations[5]["project"] = json!("Projet Alpha 🏗️");
    operations[5]["instalmentNumber"] = json!(3);
    // The schedule's instalments of those ranks, for the same gross amounts: 8 € of the first is
    // capital, none of the second (interest only).
    let schedule = json!([
        {
            "project": "Projet Alpha", "kind": "OPERATION", "number": 2, "status": "Payée",
            "paid": true, "dueOn": "2026-12-06", "paidOn": "2026-12-06", "amountEur": n("10.00"),
            "capitalOwedBeforeEur": n("100.00"), "interestEur": n("2.00"),
            "capitalEur": n("8.00"), "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        },
        {
            "project": "Projet Alpha", "kind": "OPERATION", "number": 3, "status": "Payée",
            "paid": true, "dueOn": "2026-12-10", "paidOn": "2026-12-10", "amountEur": n("5.00"),
            "capitalOwedBeforeEur": n("92.00"), "interestEur": n("5.00"),
            "capitalEur": n("0"), "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }
    ]);
    let mut body = snapshot(vec![], "513.30", Some(vec![]));
    body["walletOperations"] = json!(operations);
    body["instalments"] = schedule;
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("TOP_UP top-up".to_owned(), d("1000.00")),
            ("SUBSCRIPTION subscription".to_owned(), d("-500.00")),
            ("REPAYMENT repayment (capital)".to_owned(), d("8.00")),
            ("REPAYMENT repayment".to_owned(), d("2.00")),
            ("CSG_CRDS csg · REPAYMENT repayment".to_owned(), d("-1.00")),
            ("INCOME_TAX ir · REPAYMENT repayment".to_owned(), d("-0.70")),
            ("REPAYMENT fresh".to_owned(), d("5.00")),
        ]
    );
    // Money moved between the member's own accounts is not spending, nor income.
    for moved in [
        "TOP_UP top-up",
        "SUBSCRIPTION subscription",
        "REPAYMENT repayment (capital)",
    ] {
        assert_eq!(
            category_of(&app, moved).await.as_deref(),
            Some("virement-interne"),
            "{moved}"
        );
    }
    // The interest a repayment brings is capital income; an interest-only one is all interest.
    for interest in ["REPAYMENT repayment", "REPAYMENT fresh"] {
        assert_eq!(
            category_of(&app, interest).await.as_deref(),
            Some("revenus-capital"),
            "{interest}"
        );
    }
    // A move to or from a loan has no other side: out of the budget and of transfer pairing. A
    // top-up's other side is on the bank: it stays in.
    for (description, neutral) in [
        ("SUBSCRIPTION subscription", true),
        ("REPAYMENT repayment (capital)", true),
        ("TOP_UP top-up", false),
        ("REPAYMENT repayment", false),
    ] {
        let budget_neutral: bool = picsou::db::query_scalar(
            "SELECT budget_neutral FROM transaction WHERE description = $1",
        )
        .bind(description)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
        assert_eq!(budget_neutral, neutral, "{description}");
    }
    // A tax is a fee and interest is interest, so transfer pairing never retypes either; the
    // capital returned stays a plain transfer leg.
    for (description, tx_type) in [
        ("CSG_CRDS csg · REPAYMENT repayment", Some("FEE")),
        ("INCOME_TAX ir · REPAYMENT repayment", Some("FEE")),
        ("REPAYMENT repayment", Some("INTEREST")),
        ("REPAYMENT fresh", Some("INTEREST")),
        ("REPAYMENT repayment (capital)", None),
    ] {
        let stored: Option<String> =
            picsou::db::query_scalar("SELECT tx_type FROM transaction WHERE description = $1")
                .bind(description)
                .fetch_one(&app.state.db)
                .await
                .unwrap();
        assert_eq!(stored.as_deref(), tx_type, "{description}");
    }
    // What LPB withholds on a repayment is a tax.
    for withheld in [
        "CSG_CRDS csg · REPAYMENT repayment",
        "INCOME_TAX ir · REPAYMENT repayment",
    ] {
        assert_eq!(
            category_of(&app, withheld).await.as_deref(),
            Some("impots"),
            "{withheld}"
        );
    }

    // The next read has the fresh repayment's withholdings: only they are new, nothing twice.
    sidecar.reset().await;
    operations.push(operation(
        "csg-2",
        "CSG_CRDS",
        "-0.50",
        "2026-12-10T11:00:01+01:00",
    ));
    operations.push(operation(
        "ir-2",
        "INCOME_TAX",
        "-0.35",
        "2026-12-10T11:00:01+01:00",
    ));
    let mut body = snapshot(vec![], "512.45", Some(vec![]));
    body["walletOperations"] = json!(operations);
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let written = wallet_transactions(&app).await;
    assert_eq!(written.len(), 9, "{written:?}");
    assert_eq!(
        written[7..],
        [
            ("CSG_CRDS csg-2 · REPAYMENT fresh".to_owned(), d("-0.50")),
            ("INCOME_TAX ir-2 · REPAYMENT fresh".to_owned(), d("-0.35"))
        ]
    );

    // A read that does not add up to the balance writes no transaction.
    sidecar.reset().await;
    operations.push(operation(
        "late",
        "TOP_UP",
        "20.00",
        "2026-12-09T10:00:00+01:00",
    ));
    body["walletOperations"] = json!(operations);
    body["walletReconciled"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 9);
}

#[tokio::test]
async fn the_wallets_own_interest_is_capital_income_typed_interest() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(vec![], "1000.50", Some(vec![]));
    body["walletOperations"] = json!([
        operation("top-up", "TOP_UP", "1000.00", "2026-12-01T10:00:00+01:00"),
        operation(
            "wallet",
            "WALLET_INTEREST",
            "0.50",
            "2026-12-05T10:00:00+01:00"
        ),
    ]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let stored: (Option<String>, Option<String>) = picsou::db::query_as(
        "SELECT t.tx_type, c.slug FROM transaction t LEFT JOIN category c ON c.id = t.category_id \
         WHERE t.description = 'WALLET_INTEREST wallet'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        stored,
        (
            Some("INTEREST".to_owned()),
            Some("revenus-capital".to_owned())
        )
    );
}

/// The gross amount is right either way, and nothing on a stored row says that it was rounded (#1342).
#[tokio::test]
async fn a_split_rounded_from_a_near_line_stays_once_the_schedule_states_the_exact_one() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let mut repayment = operation("rep", "REPAYMENT", "60.00", "2026-12-04T05:47:00+01:00");
    repayment["project"] = json!("Projet Alpha");
    repayment["instalmentNumber"] = json!(2);
    let read = |gross: &str, parts: [&str; 4]| {
        let mut body = snapshot(
            vec![loan("L1", "Projet Alpha", "500", "460")],
            "60",
            Some(vec![]),
        );
        body["walletOperations"] = json!([repayment]);
        body["instalments"] = json!([instalment("Projet Alpha", 2, true, "2026-12-04", parts)]);
        body["instalments"][0]["amountEur"] = n(gross);
        body
    };

    // 3 cents from the only line of its rank: its capital, the rest as interest.
    let rounded = read("60.03", ["40", "20.03", "0", "0"]);
    let exact = read("60.00", ["40.02", "19.98", "0", "0"]);
    two_syncs(&app, &sidecar, rounded, exact).await;

    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("REPAYMENT rep (capital)".to_owned(), d("40")),
            ("REPAYMENT rep".to_owned(), d("20")),
        ]
    );
}

#[tokio::test]
async fn a_settled_split_a_failing_twin_and_a_stale_subscription_write_nothing_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut pending_twin = operation("twin", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
    pending_twin["succeeded"] = json!(false);
    pending_twin["status"] = json!("En cours");
    let mut repayment = operation("rep", "REPAYMENT", "10.00", "2026-12-06T05:47:00+01:00");
    repayment["project"] = json!("Lot ❶ 🏗️");
    repayment["instalmentNumber"] = json!(2);
    let instalment = |capital: &str| {
        json!([{
            "project": "Lot ❶", "kind": "OPERATION", "number": 2, "status": "Payée",
            "paid": true, "dueOn": "2026-12-06", "paidOn": "2026-12-06", "amountEur": n("10.00"),
            "capitalOwedBeforeEur": n("10.00"), "interestEur": n("0"), "capitalEur": n(capital),
            "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }])
    };
    let mut body = snapshot(
        vec![loan("L9", "Lot ❶ 🏗️", "300", "290")],
        "110",
        Some(vec![]),
    );
    body["walletOperations"] = json!([
        pending_twin.clone(),
        operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00"),
        repayment.clone(),
    ]);
    // All capital: only the capital line is written.
    body["instalments"] = instalment("10.00");
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 2);
    // The loan's line shows its name without emoji; the dingbat digit stays.
    assert_eq!(lines(&app).await[0].1, "Lot ❶");
    // The twin failed, the schedule now says interest only.
    sidecar.reset().await;
    pending_twin["status"] = json!("Échec");
    body["walletOperations"] = json!([
        pending_twin,
        operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00"),
        repayment,
    ]);
    body["instalments"] = instalment("0");
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("TOP_UP top-up".to_owned(), d("100.00")),
            ("REPAYMENT rep (capital)".to_owned(), d("10.00")),
        ]
    );
    // A subscription account of that project left over from earlier, under another name (the
    // member renamed it): only its external id ties it to the project.
    picsou::db::query(
        "INSERT INTO account (name, type, currency, current_balance, is_manual, member_id, \
         provider, external_account_id) \
         VALUES ('Lot', 'CROWDFUNDING', 'EUR', 300, false, $1, 'La Première Brique', \
         'premiere_brique_pending_lot-❶')",
    )
    .bind(member_id)
    .execute(&app.state.db)
    .await
    .unwrap();

    // Without the wallet export, the project's loan still says the subscription is over: the
    // left-over account goes, and its money is not counted next to the loan.
    sidecar.reset().await;
    let mut unread = snapshot(vec![loan("L9", "Lot ❶ 🏗️", "300", "290")], "110", None);
    unread["instalments"] = instalment("0");
    answer(&sidecar, "/portfolio", unread).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert!(
        account(&app, "premiere_brique_pending_lot-❶")
            .await
            .is_none()
    );
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("290"));
    assert_eq!(lines(&app).await.len(), 1);
}

#[tokio::test]
async fn an_unreadable_wallet_operation_leaves_the_wallet_import_out_not_the_read() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Alpha", "1000", "750")],
        "100",
        Some(vec![]),
    );
    let mut broken = operation("top-up", "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
    // No offset: not a time the import can place.
    broken["executedAt"] = json!("2026-12-01T10:00:00");
    body["walletOperations"] = json!([broken]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(account(&app, LOANS).await.unwrap().3, d("750"));
    assert_eq!(
        account(&app, "premiere_brique_wallet").await.unwrap().3,
        d("100")
    );
    assert!(wallet_transactions(&app).await.is_empty());
}

#[tokio::test]
async fn a_twin_listed_the_other_way_round_with_swapped_ids_writes_nothing_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Two identical top-ups (same label, amount and second): the sidecar numbers such twins in
    // the export's order, so when LPB lists them the other way round their ids swap.
    let twin = |id: &str, succeeded: bool| {
        let mut op = operation(id, "TOP_UP", "100.00", "2026-12-01T10:00:00+01:00");
        op["label"] = json!("Crédit du compte");
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let mut body = snapshot(vec![], "100", Some(vec![]));
    body["walletOperations"] = json!([twin("twin-1", true), twin("twin-2", false)]);
    answer(&sidecar, "/portfolio", body.clone()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 1);

    // The pending twin now listed first takes the first id; the successful one the second.
    sidecar.reset().await;
    body["walletOperations"] = json!([twin("twin-1", false), twin("twin-2", true)]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(wallet_transactions(&app).await.len(), 1);
}

#[tokio::test]
async fn a_pending_repayment_of_another_project_at_the_same_second_is_not_counted_twice() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let repayment = |id: &str, project: &str, succeeded: bool| {
        let mut op = operation(id, "REPAYMENT", "10.00", "2026-11-24T08:35:26+01:00");
        op["project"] = json!(project);
        op["instalmentNumber"] = json!(3);
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let read = |operations: Vec<Value>, wallet: &str| {
        let mut body = snapshot(vec![], wallet, Some(vec![]));
        body["walletOperations"] = json!(operations);
        body
    };
    let total = |rows: Vec<(String, Decimal)>| rows.into_iter().map(|(_, a)| a).sum::<Decimal>();

    answer(
        &sidecar,
        "/portfolio",
        read(vec![repayment("b", "Projet B", true)], "10"),
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("10.00"));

    // A repayment of a project that sorts first, same amount and second, still pending.
    sidecar.reset().await;
    let pending = vec![
        repayment("a", "Projet A", false),
        repayment("b", "Projet B", true),
    ];
    answer(&sidecar, "/portfolio", read(pending, "10")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("10.00"));

    // It goes through: one more transaction, the totals right.
    sidecar.reset().await;
    let done = vec![
        repayment("a", "Projet A", true),
        repayment("b", "Projet B", true),
    ];
    answer(&sidecar, "/portfolio", read(done, "20")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // Each under its own name: the one stored first keeps its number.
    let mut rows = wallet_transactions(&app).await;
    rows.sort();
    assert_eq!(
        rows,
        [
            ("REPAYMENT a".to_owned(), d("10.00")),
            ("REPAYMENT b".to_owned(), d("10.00")),
        ]
    );
}

#[tokio::test]
async fn a_withholding_after_a_pending_repayment_names_no_earlier_one() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut pending = operation("later", "REPAYMENT", "12.00", "2026-10-05T15:00:00+02:00");
    pending["succeeded"] = json!(false);
    pending["status"] = json!("En cours");
    let mut body = snapshot(vec![], "9.40", Some(vec![]));
    body["walletOperations"] = json!([
        operation("earlier", "REPAYMENT", "10.00", "2026-10-05T09:00:00+02:00"),
        pending,
        operation("ir", "INCOME_TAX", "-0.60", "2026-10-05T15:00:01+02:00"),
    ]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // The tax keeps LPB's label: it was taken on the pending repayment, not the earlier one.
    assert_eq!(
        wallet_transactions(&app).await,
        [
            ("REPAYMENT earlier".to_owned(), d("10.00")),
            ("INCOME_TAX ir".to_owned(), d("-0.60")),
        ]
    );
}

#[tokio::test]
async fn a_gift_code_succeeding_at_an_interest_only_repayment_s_second_adds_only_itself() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut repayment = operation("rep", "REPAYMENT", "9.99", "2026-11-24T08:35:26+01:00");
    repayment["project"] = json!("Projet Alpha");
    repayment["instalmentNumber"] = json!(5);
    let gift = |succeeded: bool| {
        let mut op = operation("gift", "GIFT_CODE", "9.99", "2026-11-24T08:35:26+01:00");
        op["succeeded"] = json!(succeeded);
        op["status"] = json!(if succeeded { "Réussi" } else { "En cours" });
        op
    };
    let read = |gift_done: bool, wallet: &str| {
        let mut body = snapshot(vec![], wallet, Some(vec![]));
        body["walletOperations"] = json!([gift(gift_done), repayment.clone()]);
        // An interest-only instalment: the repayment is written as `:interest` only.
        body["instalments"] = json!([{
            "project": "Projet Alpha", "kind": "OPERATION", "number": 5, "status": "Payée",
            "paid": true, "dueOn": "2026-11-24", "paidOn": "2026-11-24", "amountEur": n("9.99"),
            "capitalOwedBeforeEur": n("1000.00"), "interestEur": n("9.99"), "capitalEur": n("0"),
            "bonusEur": n("0"), "penaltyEur": n("0"), "extended": false
        }]);
        body
    };
    let total = |rows: Vec<(String, Decimal)>| rows.into_iter().map(|(_, a)| a).sum::<Decimal>();

    answer(&sidecar, "/portfolio", read(false, "9.99")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(total(wallet_transactions(&app).await), d("9.99"));

    // The gift code goes through: only its own 9.99 is new.
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", read(true, "19.98")).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rows = wallet_transactions(&app).await;
    assert_eq!(total(rows.clone()), d("19.98"), "{rows:?}");
}

#[tokio::test]
async fn a_relabelled_account_is_migrated_unless_the_member_made_it_manual() {
    let sidecar = MockServer::start().await;
    answer(
        &sidecar,
        "/portfolio",
        snapshot(vec![loan("1", "Le Sapin", "250", "250")], "0", Some(vec![])),
    )
    .await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    for (id, name, kind, manual) in [
        ("premiere_brique_loan_gone", "Alpha", "CROWDFUNDING", false),
        ("premiere_brique_loan_kept", "Beta", "PEER_LOAN", true),
        // Retyped, even still synced: the member's, kept with what its type carries.
        ("premiere_brique_loan_retyped", "Gamma", "LOAN", false),
        (
            "premiere_brique_pending_le-sapin",
            "Le Sapin",
            "CROWDFUNDING",
            false,
        ),
    ] {
        seed_relabelled(&app, member_id, id, name, kind, manual).await;
    }

    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // Relabelled or not, an old account is found by its external id and migrated; the one the
    // member made manual is theirs and stays. The subscription became its loan's line.
    assert_eq!(
        balances(&app).await,
        vec![
            ("premiere_brique_loan_kept".into(), d("50")),
            ("premiere_brique_loan_retyped".into(), d("50")),
            ("premiere_brique_loans".into(), d("250")),
            ("premiere_brique_wallet".into(), d("0")),
        ]
    );
    assert_eq!(lines(&app).await.len(), 1);
}

fn instalment(project: &str, number: u32, paid: bool, due: &str, parts: [&str; 4]) -> Value {
    let [capital, interest, bonus, penalty] = parts;
    json!({
        "project": project, "kind": "OPERATION", "number": number,
        "status": if paid { "Payée" } else { "Programmée" }, "paid": paid,
        "dueOn": due, "paidOn": if paid { json!(due) } else { Value::Null },
        "capitalEur": n(capital), "interestEur": n(interest),
        "bonusEur": n(bonus), "penaltyEur": n(penalty), "extended": false
    })
}

/// A running loan (1 000 lent, 400 back) and a repaid one (500 lent, all back), with their
/// schedules: today is 15 January 2026.
fn two_loans() -> Value {
    let mut running = loan("L1", "Projet Alpha", "1000", "600");
    running["capitalRepaidEur"] = n("400");
    running["ratePercent"] = n("10.5");
    running["collectedOn"] = json!("2025-01-10");
    running["maturityOn"] = json!("2027-01-10");
    let mut repaid = loan("L2", "Projet Beta", "500", "0");
    repaid["capitalRepaidEur"] = n("500");
    repaid["status"] = json!("Remboursé");
    let mut body = snapshot(vec![running, repaid], "0", Some(vec![]));
    body["instalments"] = json!([
        instalment(
            "Projet Alpha",
            1,
            true,
            "2025-11-01",
            ["400", "50", "5", "0"]
        ),
        instalment(
            "Projet Alpha",
            2,
            false,
            "2026-01-01",
            ["0", "10", "0", "0"]
        ),
        instalment(
            "Projet Alpha",
            3,
            false,
            "2026-06-01",
            ["0", "10", "0", "0"]
        ),
        instalment(
            "Projet Alpha",
            4,
            false,
            "2027-06-01",
            ["600", "10", "0", "0"]
        ),
        instalment(
            "Projet Beta",
            1,
            true,
            "2025-10-01",
            ["500", "60", "0", "3"]
        ),
    ]);
    // Alpha went into extension: with an instalment past due, it is late.
    body["instalments"][3]["extended"] = json!(true);
    body
}

/// (name, status, rate, collected on, invested, capital repaid, repaid) of a stored loan.
type StoredLoanRow = (
    String,
    Option<String>,
    Option<Decimal>,
    Option<chrono::NaiveDate>,
    Decimal,
    Decimal,
    bool,
);

async fn stored_loans(app: &TestApp) -> Vec<StoredLoanRow> {
    picsou::db::query_as(
        "SELECT l.name, l.status, l.rate_percent, l.collected_on, l.invested_eur, \
         l.capital_repaid_eur, l.repaid FROM crowdfunding_loan l \
         JOIN account a ON a.id = l.account_id \
         WHERE a.external_account_id = $1 AND l.provider = 'PREMIERE_BRIQUE' ORDER BY l.id",
    )
    .bind(LOANS)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

/// (loan name, rank, paid, due on, interest, penalty) of a stored instalment.
type StoredInstalmentRow = (
    String,
    Option<i32>,
    bool,
    Option<chrono::NaiveDate>,
    Option<Decimal>,
    Option<Decimal>,
);

async fn stored_instalments(app: &TestApp) -> Vec<StoredInstalmentRow> {
    picsou::db::query_as(
        "SELECT l.name, i.number, i.paid, i.due_on, i.interest_eur, i.penalty_eur \
         FROM crowdfunding_instalment i JOIN crowdfunding_loan l ON l.id = i.loan_id \
         ORDER BY l.id, i.number",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

/// Projet Beta alone, its schedule again: Projet Alpha is no longer listed.
fn only_beta() -> Value {
    let mut repaid = loan("L2", "Projet Beta", "500", "0");
    repaid["capitalRepaidEur"] = n("500");
    let mut body = snapshot(vec![repaid], "0", Some(vec![]));
    body["instalments"] = json!([instalment(
        "Projet Beta",
        1,
        true,
        "2025-10-01",
        ["500", "60", "0", "3"]
    )]);
    body
}

fn date(value: &str) -> Option<chrono::NaiveDate> {
    Some(value.parse().unwrap())
}

#[tokio::test]
async fn every_loan_is_stored_with_its_schedule_finished_ones_included() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(
        stored_loans(&app).await,
        [
            (
                "Projet Alpha".to_owned(),
                Some("Finalisée".to_owned()),
                Some(d("10.5")),
                date("2025-01-10"),
                d("1000"),
                d("400"),
                false
            ),
            (
                "Projet Beta".to_owned(),
                Some("Remboursé".to_owned()),
                None,
                None,
                d("500"),
                d("500"),
                true
            ),
        ]
    );
    let schedule = stored_instalments(&app).await;
    assert_eq!(schedule.len(), 5, "{schedule:?}");
    assert_eq!(
        schedule[0],
        (
            "Projet Alpha".to_owned(),
            Some(1),
            true,
            date("2025-11-01"),
            Some(d("50")),
            Some(d("0"))
        )
    );
    assert_eq!(schedule[4].5, Some(d("3")), "the penalty is kept");
}

#[tokio::test]
async fn a_loan_a_later_read_omits_keeps_its_paid_instalments_only() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // LPB said Projet Alpha was late, then stops listing it.
    let mut first = two_loans();
    first["loans"][0]["late"] = json!(true);
    answer(&sidecar, "/portfolio", first).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", only_beta()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(stored_loans(&app).await.len(), 2, "Projet Alpha is kept");
    let late: Vec<bool> =
        picsou::db::query_scalar("SELECT late FROM crowdfunding_loan ORDER BY id")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert_eq!(
        late,
        [false, false],
        "nothing scheduled is left to be late on"
    );
    let schedule: Vec<(String, Option<i32>, bool)> = stored_instalments(&app)
        .await
        .into_iter()
        .map(|(name, number, paid, ..)| (name, number, paid))
        .collect();
    // Alpha's scheduled instalments went (they would turn overdue unread); Beta's is there once.
    assert_eq!(
        schedule,
        [
            ("Projet Alpha".to_owned(), Some(1), true),
            ("Projet Beta".to_owned(), Some(1), true)
        ]
    );
}

#[tokio::test]
async fn a_loan_the_schedule_does_not_cover_keeps_its_stored_schedule() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    app.clock.advance(std::time::Duration::from_secs(60));
    // Both loans listed again, but the schedule only covers Projet Beta.
    let mut body = two_loans();
    body["instalments"] = json!([instalment(
        "Projet Beta",
        1,
        true,
        "2025-10-01",
        ["500", "60", "0", "3"]
    )]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let alpha: Vec<(String, Option<i32>, bool)> = stored_instalments(&app)
        .await
        .into_iter()
        .filter(|(name, ..)| name == "Projet Alpha")
        .map(|(name, number, paid, ..)| (name, number, paid))
        .collect();
    assert_eq!(
        alpha.len(),
        4,
        "Alpha's paid history and schedule are kept: {alpha:?}"
    );
    let late: bool =
        picsou::db::query_scalar("SELECT late FROM crowdfunding_loan WHERE name = 'Projet Alpha'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(late, "its late flag stays as last judged");
    // Its sync time stays too, so the read side shows it stale.
    let times: Vec<(String, chrono::DateTime<chrono::Utc>)> =
        picsou::db::query_as("SELECT name, last_synced_at FROM crowdfunding_loan ORDER BY name")
            .fetch_all(&app.state.db)
            .await
            .unwrap();
    assert!(
        times[0].1 < times[1].1,
        "Alpha kept its time, Beta moved on: {times:?}"
    );
}

#[tokio::test]
async fn an_empty_schedule_sheet_keeps_every_schedule_and_still_takes_lpb_s_repaid() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    // The schedule sheet came back empty; LPB now says Alpha is repaid.
    let mut body = two_loans();
    body["loans"][0]["status"] = json!("Remboursée");
    body["loans"][0]["repaid"] = json!(true);
    body["loans"][0]["capitalRepaidEur"] = n("1000");
    body["loans"][0]["valueEur"] = n("0");
    body["loansTotalEur"] = n("0");
    body["instalments"] = json!([]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(stored_instalments(&app).await.len(), 5, "no schedule wiped");
    let (repaid, late): (bool, bool) = picsou::db::query_as(
        "SELECT repaid, late FROM crowdfunding_loan WHERE name = 'Projet Alpha'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((repaid, late), (true, false));
}

#[tokio::test]
async fn an_empty_schedule_sheet_never_cleans_up_the_loans_it_does_not_list() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    // Only Beta listed, and the schedule sheet came back empty.
    let mut body = only_beta();
    body["instalments"] = json!([]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let alpha = stored_instalments(&app)
        .await
        .into_iter()
        .filter(|(name, ..)| name == "Projet Alpha")
        .count();
    assert_eq!(
        alpha, 4,
        "Alpha's schedule is kept, scheduled lines included"
    );
    let late: bool =
        picsou::db::query_scalar("SELECT late FROM crowdfunding_loan WHERE name = 'Projet Alpha'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(late);
}

#[tokio::test]
async fn an_empty_schedule_sheet_never_turns_a_repaid_loan_running_again() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Still "Finalisée", its capital all back, nothing scheduled: stored repaid.
    let body = |instalments: Value| {
        let mut settled = loan("L1", "Projet Alpha", "500", "0");
        settled["capitalRepaidEur"] = n("500");
        settled["repaid"] = json!(false);
        let running = loan("L2", "Projet Beta", "1000", "1000");
        let mut body = snapshot(vec![settled, running], "0", Some(vec![]));
        body["instalments"] = instalments;
        body
    };
    answer(
        &sidecar,
        "/portfolio",
        body(json!([instalment(
            "Projet Alpha",
            1,
            true,
            "2025-10-01",
            ["500", "40", "0", "0"]
        )])),
    )
    .await;
    sync(&app, &client).await;
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", body(json!([]))).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let repaid: bool = picsou::db::query_scalar(
        "SELECT repaid FROM crowdfunding_loan WHERE name = 'Projet Alpha'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert!(
        repaid,
        "a read without a schedule never makes it running again"
    );
}

#[tokio::test]
async fn a_loan_lpb_now_says_repaid_is_no_longer_late_without_its_schedule() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    // Alpha, late until now, is "Remboursée" at LPB; the schedule only covers Beta.
    let mut body = two_loans();
    body["loans"][0]["status"] = json!("Remboursée");
    body["loans"][0]["repaid"] = json!(true);
    body["loans"][0]["capitalRepaidEur"] = n("1000");
    body["loans"][0]["valueEur"] = n("0");
    body["loansTotalEur"] = n("0");
    body["instalments"] = json!([instalment(
        "Projet Beta",
        1,
        true,
        "2025-10-01",
        ["500", "60", "0", "3"]
    )]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let (repaid, late): (bool, bool) = picsou::db::query_as(
        "SELECT repaid, late FROM crowdfunding_loan WHERE name = 'Projet Alpha'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        (repaid, late),
        (true, false),
        "repaid wins over the late flag kept"
    );
}

#[tokio::test]
async fn a_loans_account_the_member_made_manual_gets_no_loan_written() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    picsou::db::query("UPDATE account SET is_manual = $1 WHERE external_account_id = $2")
        .bind(true)
        .bind(LOANS)
        .execute(&app.state.db)
        .await
        .unwrap();
    sidecar.reset().await;
    // LPB now says more capital came back: the member's account is theirs, nothing changes.
    let mut body = two_loans();
    body["loans"][0]["capitalRepaidEur"] = n("500");
    body["loans"][0]["valueEur"] = n("500");
    body["loansTotalEur"] = n("500");
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(stored_loans(&app).await[0].5, d("400"));
}

#[tokio::test]
async fn a_loan_whose_capital_is_back_with_nothing_scheduled_is_stored_finished() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Still "Finalisée" at LPB, its capital all back, nothing left scheduled.
    let mut settled = loan("L1", "Projet Alpha", "500", "0");
    settled["capitalRepaidEur"] = n("500");
    settled["repaid"] = json!(false);
    // A running loan, so the loans account exists.
    let running = loan("L2", "Projet Beta", "1000", "1000");
    let mut body = snapshot(vec![settled, running], "0", Some(vec![]));
    body["instalments"] = json!([instalment(
        "Projet Alpha",
        1,
        true,
        "2025-10-01",
        ["500", "40", "0", "0"]
    )]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let (repaid, late): (bool, bool) = picsou::db::query_as(
        "SELECT repaid, late FROM crowdfunding_loan WHERE name = 'Projet Alpha'",
    )
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!((repaid, late), (true, false));
}

#[tokio::test]
async fn two_subscriptions_to_one_project_store_one_instalment_per_rank_unless_half_paid() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = snapshot(
        vec![loan("L1", "Projet Delta", "500", "450")],
        "0",
        Some(vec![]),
    );
    // LPB schedules each subscription on its own: every rank comes twice.
    let mut half = instalment("Projet Delta", 2, false, "2026-01-01", ["4", "1", "0", "0"]);
    half["status"] = json!("Programmée");
    body["instalments"] = json!([
        instalment("Projet Delta", 1, true, "2025-12-01", ["40", "4", "0", "0"]),
        instalment("Projet Delta", 1, true, "2025-12-01", ["10", "1", "0", "0"]),
        instalment("Projet Delta", 2, true, "2026-01-01", ["40", "4", "0", "0"]),
        half,
    ]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // (rank, paid, capital, interest)
    type Line = (Option<i32>, bool, Option<Decimal>, Option<Decimal>);
    let lines: Vec<Line> = picsou::db::query_as(
        "SELECT number, paid, capital_eur, interest_eur FROM crowdfunding_instalment \
         ORDER BY number, paid DESC",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        lines,
        [
            (Some(1), true, Some(d("50")), Some(d("5"))),
            (Some(2), true, Some(d("40")), Some(d("4"))),
            (Some(2), false, Some(d("4")), Some(d("1"))),
        ]
    );
}

#[tokio::test]
async fn a_read_listing_no_loan_leaves_the_stored_schedules_alone() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    // An export whose loans sheet came back empty.
    answer(&sidecar, "/portfolio", snapshot(vec![], "0", Some(vec![]))).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(stored_instalments(&app).await.len(), 5, "no schedule wiped");
}

#[tokio::test]
async fn loan_details_that_cannot_be_read_hold_up_nothing_else() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = two_loans();
    // The lines need no repaid capital; the loans' details do.
    body["loans"][0]
        .as_object_mut()
        .unwrap()
        .remove("capitalRepaidEur");
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert!(stored_loans(&app).await.is_empty());
    assert_eq!(
        lines(&app).await.len(),
        1,
        "Projet Alpha's line is still written"
    );
    let session = session_of(&app, BANK, member_id).await.unwrap();
    assert_eq!(
        app.state.crypto.decrypt(&session.session_state).unwrap(),
        "{\"cookies\":[\"refreshed\"]}"
    );
}

#[tokio::test]
async fn every_loan_is_stored_with_its_schedule_and_read_through_its_account() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let loans: Value = client
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    assert_eq!(loans.as_array().map(Vec::len), Some(2), "{loans}");
    let (alpha, beta) = (&loans[0], &loans[1]);
    let figure = |loan: &Value, field: &str| loan[field].as_f64();
    assert_eq!(alpha["name"], "Projet Alpha");
    assert_eq!(alpha["provider"], "PREMIERE_BRIQUE");
    assert_eq!(alpha["collectedOn"], "2025-01-10");
    assert_eq!(
        [
            "ratePercent",
            "investedEur",
            "capitalRepaidEur",
            "remainingEur",
            "interestEur",
            "gainEur",
            "gainPercent"
        ]
        .map(|f| figure(alpha, f)),
        // 50 of interest and a bonus of 5, which counts as interest.
        [10.5, 1000.0, 400.0, 600.0, 55.0, 55.0, 5.5].map(Some),
        "{alpha}"
    );
    assert_eq!(alpha["bonusEur"].as_f64(), Some(5.0));
    // The January instalment is past due and unpaid; a running loan has realized nothing yet.
    assert_eq!(
        (&alpha["state"], &beta["state"]),
        (&json!("LATE"), &json!("FINISHED"))
    );
    assert_eq!(alpha["late"], true);
    assert_eq!(alpha["nextDueOn"], "2026-01-01");
    // Late since its unpaid January instalment, the one overdue.
    assert_eq!(alpha["lateSince"], "2026-01-01");
    assert_eq!(alpha["overdueCount"], 1);
    assert!(loans[1].get("lateSince").is_none(), "{}", loans[1]);
    // The ticker is the one of the loan's line in the account: the link is exact.
    let line = lines(&app).await;
    assert_eq!(line.len(), 1, "{line:?}");
    assert_eq!(alpha["ticker"], line[0].0.as_str());
    assert!(
        loans[1].get("ticker").is_none(),
        "a repaid loan has no line"
    );
    assert!(alpha.get("realizedEur").is_none(), "{alpha}");
    // Finished: 500 back + 63 of interest (a penalty of 3 included) − 500 lent.
    assert_eq!(beta["repaid"], true);
    assert_eq!(
        [
            "remainingEur",
            "interestEur",
            "penaltyEur",
            "realizedEur",
            "gainEur"
        ]
        .map(|f| figure(beta, f)),
        [0.0, 63.0, 3.0, 63.0, 63.0].map(Some),
        "{beta}"
    );

    let detail: Value = client
        .get(&format!("/api/accounts/{id}/loans/{}", alpha["id"]))
        .send()
        .await
        .json();
    let schedule = detail["instalments"].as_array().unwrap();
    assert_eq!(schedule.len(), 4, "{detail}");
    assert_eq!(schedule[0]["paidOn"], "2025-11-01");
    assert_eq!(
        (
            schedule[0]["interestEur"].as_f64(),
            schedule[0]["bonusEur"].as_f64()
        ),
        (Some(55.0), Some(5.0)),
        "an instalment's interest includes its bonus"
    );
    assert_eq!(schedule[1]["overdue"], true);
    assert_eq!(detail["gainEur"].as_f64(), Some(55.0));

    // Within 12 months: the overdue January one and June's; June 2027 is too far.
    let upcoming: Value = client
        .get(&format!("/api/accounts/{id}/instalments/upcoming"))
        .send()
        .await
        .json();
    let due: Vec<(&str, bool)> = upcoming
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["dueOn"].as_str().unwrap(), i["overdue"] == true))
        .collect();
    assert_eq!(
        due,
        [("2026-01-01", true), ("2026-06-01", false)],
        "{upcoming}"
    );
    let wider = client
        .get(&format!(
            "/api/accounts/{id}/instalments/upcoming?months=24"
        ))
        .send()
        .await;
    assert_eq!(wider.json().as_array().map(Vec::len), Some(3));
    for months in ["0", "121", "-1", "abc"] {
        let refused = client
            .get(&format!(
                "/api/accounts/{id}/instalments/upcoming?months={months}"
            ))
            .send()
            .await;
        assert_eq!(refused.status, 400, "months={months}");
        assert!(refused.json()["detail"].is_string(), "months={months}");
    }

    // Another member reads none of it.
    let (other, _) = super::support::member(&app, "other-member").await;
    for path in [
        format!("/api/accounts/{id}/loans"),
        format!("/api/accounts/{id}/loans/{}", alpha["id"]),
        format!("/api/accounts/{id}/instalments/upcoming"),
    ] {
        assert_eq!(other.get(&path).send().await.status, 404, "{path}");
    }
}

#[tokio::test]
async fn a_loan_a_later_read_omits_is_neither_late_nor_due() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    // A later import.
    app.clock.advance(std::time::Duration::from_secs(60));
    answer(&sidecar, "/portfolio", only_beta()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let loans: Value = client
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    assert_eq!(loans.as_array().map(Vec::len), Some(2), "{loans}");
    let alpha = &loans[0];
    assert_eq!(alpha["name"], "Projet Alpha");
    assert_eq!(alpha["interestEur"].as_f64(), Some(55.0));
    // Its scheduled instalments went, so none turns overdue unread.
    assert_eq!(alpha["late"], false, "{alpha}");
    assert!(alpha.get("nextDueOn").is_none(), "{alpha}");
    // Not in the last export: stale, but still keyed to its line for the screen to check.
    assert_eq!(
        (&alpha["stale"], &loans[1]["stale"]),
        (&json!(true), &json!(false))
    );
    assert!(alpha["ticker"].is_string(), "{alpha}");
    let upcoming: Value = client
        .get(&format!("/api/accounts/{id}/instalments/upcoming"))
        .send()
        .await
        .json();
    assert_eq!(upcoming, json!([]));
}

#[tokio::test]
async fn past_zero_instalments_of_a_loan_not_in_extension_are_not_due() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Interest capitalised: the schedule lists zero instalments LPB does not ask for, some
    // already past, and the loan never went into extension.
    let mut body = snapshot(
        vec![loan("L1", "Projet Delta", "1000", "1000")],
        "0",
        Some(vec![]),
    );
    body["instalments"] = json!([
        instalment("Projet Delta", 1, false, "2025-11-01", ["0", "0", "0", "0"]),
        instalment("Projet Delta", 2, false, "2026-01-01", ["0", "0", "0", "0"]),
        instalment(
            "Projet Delta",
            3,
            false,
            "2026-06-01",
            ["1000", "120", "0", "0"]
        ),
    ]);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let loans: Value = client
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    assert_eq!(loans[0]["late"], false, "{loans}");
    assert_eq!(loans[0]["nextDueOn"], "2026-06-01");
    let detail: Value = client
        .get(&format!("/api/accounts/{id}/loans/{}", loans[0]["id"]))
        .send()
        .await
        .json();
    assert!(
        detail["instalments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["overdue"] == false),
        "{detail}"
    );
    let upcoming: Value = client
        .get(&format!("/api/accounts/{id}/instalments/upcoming"))
        .send()
        .await
        .json();
    let due: Vec<&str> = upcoming
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["dueOn"].as_str().unwrap())
        .collect();
    assert_eq!(due, ["2026-06-01"], "{upcoming}");
}

#[tokio::test]
async fn a_late_loan_with_only_zero_instalments_due_owes_nothing_yet() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Interest capitalised, then an extension: LPB lists the loan as late, but asks for nothing yet.
    let mut body = snapshot(
        vec![loan("L1", "Projet Delta", "1000", "1000")],
        "0",
        Some(vec![]),
    );
    body["instalments"] = json!([
        instalment("Projet Delta", 1, false, "2025-11-01", ["0", "0", "0", "0"]),
        instalment("Projet Delta", 2, false, "2025-12-01", ["0", "0", "0", "0"]),
        instalment(
            "Projet Delta",
            3,
            false,
            "2026-06-01",
            ["1000", "120", "0", "0"]
        ),
    ]);
    body["instalments"][1]["extended"] = json!(true);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let loans: Value = client
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    let delta = &loans[0];
    assert_eq!(delta["late"], true, "{delta}");
    assert_eq!(delta["overdueCount"], 0);
    assert_eq!(
        delta["lateSince"], "2025-12-01",
        "its first instalment in extension"
    );
    let upcoming: Value = client
        .get(&format!("/api/accounts/{id}/instalments/upcoming"))
        .send()
        .await
        .json();
    let due: Vec<&str> = upcoming
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["dueOn"].as_str().unwrap())
        .collect();
    assert_eq!(due, ["2026-06-01"], "{upcoming}");
}

#[tokio::test]
async fn a_loan_a_platform_reports_without_a_schedule_reads_with_its_gaps() {
    // Another platform may give no status, rate, maturity nor schedule: none is required.
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    let now = app.state.clock.now();
    let draft = NewAccount::new(member_id, "Crowdfunding", AccountType::Crowdfunding);
    let account = accounts::insert(&app.state.db, &draft, now).await.unwrap();
    picsou::db::query(
        "INSERT INTO crowdfunding_loan (account_id, provider, product, project_key, name, \
         invested_eur, capital_repaid_eur, repaid, late, last_synced_at) \
         VALUES ($1, 'PREMIERE_BRIQUE', 'RENTAL', 'property-42', 'Immeuble', $2, $3, $4, $4, $5)",
    )
    .bind(account.id)
    .bind(d("500"))
    .bind(Decimal::ZERO)
    .bind(false)
    .bind(now)
    .execute(&app.state.db)
    .await
    .unwrap();

    let loans: Value = client
        .get(&format!("/api/accounts/{}/loans", account.id))
        .send()
        .await
        .json();
    let loan = &loans[0];
    for absent in [
        "status",
        "ratePercent",
        "maturityOn",
        "lateSince",
        "nextDueOn",
    ] {
        assert!(loan.get(absent).is_none(), "{absent}: {loan}");
    }
    assert_eq!(
        (loan["overdueCount"].as_u64(), loan["remainingEur"].as_f64()),
        (Some(0), Some(500.0))
    );
    let detail: Value = client
        .get(&format!(
            "/api/accounts/{}/loans/{}",
            account.id, loan["id"]
        ))
        .send()
        .await
        .json();
    assert_eq!(detail["instalments"], json!([]));
}

#[tokio::test]
async fn an_import_that_skips_the_loans_details_leaves_them_stale_with_their_tickers() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    sync(&app, &client).await;
    sidecar.reset().await;
    app.clock.advance(std::time::Duration::from_secs(60));
    // The lines are written again; the loans' details cannot be read this time.
    let mut body = two_loans();
    body["loans"][0]
        .as_object_mut()
        .unwrap()
        .remove("capitalRepaidEur");
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let loans: Value = client
        .get(&format!("/api/accounts/{id}/loans"))
        .send()
        .await
        .json();
    assert!(
        loans.as_array().unwrap().iter().all(|l| l["stale"] == true),
        "{loans}"
    );
    // Alpha's line is still in the account: its ticker says which one.
    let line = lines(&app).await;
    assert_eq!(loans[0]["ticker"], line[0].0.as_str());
}

fn repayment(id: &str, project: &str, amount: &str, at: &str) -> Value {
    let mut op = operation(id, "REPAYMENT", amount, at);
    op["project"] = json!(project);
    op["instalmentNumber"] = json!(1);
    op
}

/// (date, balance, invested, source) of an account's points, oldest first.
async fn history(
    app: &TestApp,
    external_id: &str,
) -> Vec<(chrono::NaiveDate, Decimal, Decimal, String)> {
    let id = account(app, external_id).await.unwrap().0;
    picsou::db::query_as(
        "SELECT date, balance, invested_amount, source::text FROM balance_snapshot \
         WHERE account_id = $1 ORDER BY date",
    )
    .bind(id)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

/// The points where an account's value changes: the days a filled history only carries over
/// are left out. The first point always stays.
fn changes(
    points: Vec<(chrono::NaiveDate, Decimal, Decimal, String)>,
) -> Vec<(chrono::NaiveDate, Decimal, Decimal, String)> {
    let mut kept: Vec<(chrono::NaiveDate, Decimal, Decimal, String)> = Vec::new();
    for point in points {
        if kept
            .last()
            .is_none_or(|last| last.1 != point.1 || last.2 != point.2)
        {
            kept.push(point);
        }
    }
    kept
}

/// Whether an account has a point on every day from its first one to `today`.
fn every_day(points: &[(chrono::NaiveDate, Decimal, Decimal, String)], today: &str) -> bool {
    let today = date(today).unwrap();
    let first = points[0].0;
    points.len() as i64 == (today - first).num_days() + 1
        && points
            .windows(2)
            .all(|pair| pair[1].0 == pair[0].0.succ_opt().unwrap())
}

/// A wallet topped up once, three subscriptions (one cancelled, one still collecting), a running
/// loan 400 back of 1 000, and a finished one that returned 300 of its 500: today is 10 December.
fn a_year_of_loans() -> Value {
    let mut running = loan("L1", "Projet Alpha", "1000", "600");
    running["capitalRepaidEur"] = n("400");
    let mut lost = loan("L2", "Projet Beta", "500", "0");
    lost["capitalRepaidEur"] = n("300");
    let mut body = snapshot(
        vec![running, lost],
        "1980",
        Some(vec![pending("Projet Gamma", "300")]),
    );
    body["walletOperations"] = json!([
        operation("top-up", "TOP_UP", "3000", "2026-01-02T10:00:00+01:00"),
        operation(
            "alpha",
            "SUBSCRIPTION",
            "-1000",
            "2026-01-05T10:00:00+01:00"
        ),
        operation("beta", "SUBSCRIPTION", "-500", "2026-02-01T10:00:00+01:00"),
        operation("delta", "SUBSCRIPTION", "-200", "2026-03-01T10:00:00+01:00"),
        operation(
            "delta-back",
            "SUBSCRIPTION_CANCELLED",
            "200",
            "2026-03-10T10:00:00+01:00"
        ),
        repayment(
            "alpha-1",
            "Projet Alpha",
            "450",
            "2026-06-01T10:00:00+02:00"
        ),
        repayment("beta-1", "Projet Beta", "330", "2026-09-01T10:00:00+02:00"),
        operation("gamma", "SUBSCRIPTION", "-300", "2026-12-05T10:00:00+01:00"),
    ]);
    body["walletOperationsTotalEur"] = n("1980");
    body["instalments"] = json!([
        instalment(
            "Projet Alpha",
            1,
            true,
            "2026-06-01",
            ["400", "50", "0", "0"]
        ),
        instalment(
            "Projet Alpha",
            2,
            false,
            "2027-06-01",
            ["600", "10", "0", "0"]
        ),
        instalment(
            "Projet Beta",
            1,
            true,
            "2026-09-01",
            ["300", "30", "0", "0"]
        ),
    ]);
    body
}

#[tokio::test]
async fn the_first_import_rebuilds_the_history_of_the_loans_and_the_wallet() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // Every past day has a point, so a window starting between two moves still counts the loans.
    assert!(every_day(&history(&app, LOANS).await, "2026-12-10"));
    assert!(every_day(
        &history(&app, "premiere_brique_wallet").await,
        "2026-12-10"
    ));
    let loans: Vec<(String, Decimal, Decimal)> = changes(history(&app, LOANS).await)
        .into_iter()
        .map(|(day, balance, invested, _)| (day.to_string(), balance, invested))
        .collect();
    let point = |day: &str, value: &str| (day.to_owned(), d(value), d(value));
    assert_eq!(
        loans,
        vec![
            point("2026-01-05", "1000"),
            point("2026-02-01", "1500"),
            point("2026-03-01", "1700"),
            // The cancellation gives the 200 back.
            point("2026-03-10", "1500"),
            // Alpha's first instalment returns 400 of capital.
            point("2026-06-01", "1100"),
            // Beta's last payment returns 300 and loses the other 200.
            point("2026-09-01", "600"),
            // Gamma, still collecting, counts from its subscription.
            point("2026-12-05", "900"),
        ]
    );
    let sources: Vec<String> = history(&app, LOANS)
        .await
        .into_iter()
        .map(|p| p.3)
        .collect();
    assert!(sources.iter().all(|s| s == "DERIVED"), "{sources:?}");

    let wallet: Vec<(String, Decimal)> = history(&app, "premiere_brique_wallet")
        .await
        .into_iter()
        .map(|(day, balance, _, _)| (day.to_string(), balance))
        .collect();
    assert!(
        wallet.contains(&("2026-01-02".to_owned(), d("3000"))),
        "{wallet:?}"
    );
    assert!(
        wallet.contains(&("2026-06-01".to_owned(), d("1950"))),
        "{wallet:?}"
    );
    assert_eq!(wallet.last(), Some(&("2026-12-10".to_owned(), d("1980"))));
    // A day the wallet did not move carries its balance.
    assert!(
        wallet.contains(&("2026-01-03".to_owned(), d("3000"))),
        "{wallet:?}"
    );
}

#[tokio::test]
async fn a_rebuilt_day_never_replaces_a_point_already_there() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    // A point the member typed on 1 June, then the history written again by the next import.
    let id = account(&app, LOANS).await.unwrap().0;
    picsou::db::query("DELETE FROM balance_snapshot WHERE account_id = $1 AND date < $2")
        .bind(id)
        .bind(date("2026-12-10"))
        .execute(&app.state.db)
        .await
        .unwrap();
    picsou::db::query(
        "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
         VALUES ($1, $2, 1234, 1234, $3, 'MANUAL')",
    )
    .bind(id)
    .bind(date("2026-06-01"))
    .bind(app.state.clock.now())
    .execute(&app.state.db)
    .await
    .unwrap();
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let loans = history(&app, LOANS).await;
    let on = |day: &str| {
        loans
            .iter()
            .find(|p| p.0 == date(day).unwrap())
            .map(|p| (p.1, p.3.clone()))
    };
    assert_eq!(on("2026-06-01"), Some((d("1234"), "MANUAL".to_owned())));
    assert_eq!(on("2026-09-01"), Some((d("600"), "DERIVED".to_owned())));
}

#[tokio::test]
async fn a_history_that_misses_today_by_more_than_a_cent_is_not_written() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Alpha owes 2 cents less than the wallet's operations and the schedule say.
    let mut body = a_year_of_loans();
    body["loans"][0]["valueEur"] = n("599.98");
    body["loansTotalEur"] = n("599.98");
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let loans = history(&app, LOANS).await;
    assert_eq!(loans.len(), 1, "{loans:?}");
    assert_eq!(loans[0].1, d("899.98"));
}

#[tokio::test]
async fn an_unreconciled_wallet_rebuilds_no_history() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = a_year_of_loans();
    body["walletReconciled"] = json!(false);
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(history(&app, LOANS).await.len(), 1);
    assert_eq!(history(&app, "premiere_brique_wallet").await.len(), 1);
}

#[tokio::test]
async fn a_finished_loan_a_later_read_omits_still_counts_in_the_history() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let id = account(&app, LOANS).await.unwrap().0;
    picsou::db::query("DELETE FROM balance_snapshot WHERE account_id = $1")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();

    // A later read no longer lists Beta, finished: its stored payment still counts.
    let mut body = a_year_of_loans();
    body["loans"] = json!([body["loans"][0].clone()]);
    body["loansTotalEur"] = n("600");
    body["instalments"] = json!([
        body["instalments"][0].clone(),
        body["instalments"][1].clone()
    ]);
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let loans = history(&app, LOANS).await;
    assert_eq!(changes(loans.clone()).len(), 7, "{loans:?}");
    let on_september = loans.iter().find(|p| p.0 == date("2026-09-01").unwrap());
    assert_eq!(on_september.map(|p| p.1), Some(d("600")));
}

/// The import of 5 December at 09:00 Paris, before Gamma's subscription later that morning.
fn before_gamma() -> Value {
    let mut body = a_year_of_loans();
    body["walletOperations"].as_array_mut().unwrap().pop();
    body["pendingSubscriptions"] = json!([]);
    body["walletEur"] = n("2280");
    body["walletOperationsTotalEur"] = n("2280");
    body
}

/// Syncs `first` on 5 December, then `second` on 9 December.
async fn two_syncs(app: &TestApp, sidecar: &MockServer, first: Value, second: Value) {
    app.clock.set("2026-12-05T08:00:00Z".parse().unwrap());
    let (client, member_id) = admin(app).await;
    store_session(app, BANK, member_id, "state-1").await;
    answer(sidecar, "/portfolio", first).await;
    assert_eq!(sync(app, &client).await["syncStatus"], "SUCCESS");
    app.clock.set("2026-12-09T08:00:00Z".parse().unwrap());
    let client = app.login_admin().await;
    sidecar.reset().await;
    answer(sidecar, "/portfolio", second).await;
    assert_eq!(sync(app, &client).await["syncStatus"], "SUCCESS");
}

async fn balance_on(app: &TestApp, external_id: &str, day: &str) -> Option<Decimal> {
    history(app, external_id)
        .await
        .into_iter()
        .find(|p| p.0 == date(day).unwrap())
        .map(|p| p.1)
}

#[tokio::test]
async fn a_later_import_fills_the_days_since_the_last_one_with_their_closing_values() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    two_syncs(&app, &sidecar, before_gamma(), a_year_of_loans()).await;

    // The 5th keeps the point read that morning; the days after it end with Gamma subscribed.
    assert_eq!(balance_on(&app, LOANS, "2026-12-05").await, Some(d("600")));
    for day in ["2026-12-06", "2026-12-07", "2026-12-08"] {
        assert_eq!(balance_on(&app, LOANS, day).await, Some(d("900")), "{day}");
        assert_eq!(
            balance_on(&app, "premiere_brique_wallet", day).await,
            Some(d("1980")),
            "{day}"
        );
    }
    // One point a day from the first subscription to today, written once.
    let loans = history(&app, LOANS).await;
    let first = date("2026-01-05").unwrap();
    assert_eq!(loans.first().map(|p| p.0), Some(first));
    assert_eq!(
        loans.len() as i64,
        (date("2026-12-09").unwrap() - first).num_days() + 1
    );
}

#[tokio::test]
async fn a_refused_import_leaves_the_days_since_the_last_one_blank() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    // Alpha owes 2 cents less than the operations and the schedule say on the 9th.
    let mut off = a_year_of_loans();
    off["loans"][0]["valueEur"] = n("599.98");
    off["loansTotalEur"] = n("599.98");
    two_syncs(&app, &sidecar, before_gamma(), off).await;

    for day in ["2026-12-06", "2026-12-07", "2026-12-08"] {
        assert_eq!(balance_on(&app, LOANS, day).await, None, "{day}");
    }
    // The wallet's own history does not depend on the loans'.
    assert_eq!(
        balance_on(&app, "premiere_brique_wallet", "2026-12-07").await,
        Some(d("1980"))
    );
}

/// Sets the point of `day` to `balance`, as written at `written_at`.
async fn rewrite_point(
    app: &TestApp,
    external_id: &str,
    day: &str,
    balance: &str,
    written_at: &str,
) {
    let id = account(app, external_id).await.unwrap().0;
    let written_at: chrono::DateTime<chrono::Utc> = written_at.parse().unwrap();
    picsou::db::query(
        "UPDATE balance_snapshot SET balance = $1, invested_amount = $1, created_at = $2 \
         WHERE account_id = $3 AND date = $4",
    )
    .bind(d(balance))
    .bind(written_at)
    .bind(id)
    .bind(date(day))
    .execute(&app.state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_derived_point_that_misses_the_rebuilt_day_is_replaced_once() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    let rebuilt = (
        history(&app, LOANS).await,
        history(&app, "premiere_brique_wallet").await,
    );

    // Copies written after their day (a migration's), with other values.
    rewrite_point(&app, LOANS, "2026-07-01", "5000", "2026-12-10T10:00:00Z").await;
    rewrite_point(
        &app,
        "premiere_brique_wallet",
        "2026-07-01",
        "1",
        "2026-12-10T10:00:00Z",
    )
    .await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(balance_on(&app, LOANS, "2026-07-01").await, Some(d("1100")));
    assert_eq!(
        balance_on(&app, "premiere_brique_wallet", "2026-07-01").await,
        Some(d("1950"))
    );
    let values = |points: Vec<(chrono::NaiveDate, Decimal, Decimal, String)>| {
        points.into_iter().map(|p| (p.0, p.1)).collect::<Vec<_>>()
    };
    assert_eq!(
        values(history(&app, LOANS).await),
        values(rebuilt.0.clone())
    );

    // A third import changes nothing.
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(values(history(&app, LOANS).await), values(rebuilt.0));
    assert_eq!(
        values(history(&app, "premiere_brique_wallet").await),
        values(rebuilt.1)
    );
}

#[tokio::test]
async fn a_point_a_sync_read_that_misses_the_rebuilt_day_stops_the_rebuild() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // Read by a sync on 1 July itself, at a value the loans never had that day.
    rewrite_point(&app, LOANS, "2026-07-01", "5000", "2026-07-01T10:00:00Z").await;
    let id = account(&app, LOANS).await.unwrap().0;
    picsou::db::query("DELETE FROM balance_snapshot WHERE account_id = $1 AND date = $2")
        .bind(id)
        .bind(date("2026-08-01"))
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    assert_eq!(balance_on(&app, LOANS, "2026-07-01").await, Some(d("5000")));
    assert_eq!(balance_on(&app, LOANS, "2026-08-01").await, None);
}

/// The import of 1 November: Beta, 300 back of its 500, still running for LPB, so its 200 left
/// still counts; Gamma not subscribed yet.
fn before_beta_is_lost() -> Value {
    let mut body = before_gamma();
    body["loans"][1]["valueEur"] = n("200");
    body["loans"][1]["repaid"] = json!(false);
    body["loansTotalEur"] = n("800");
    body
}

/// Syncs [`before_beta_is_lost`] on 1 November, runs `between`, then syncs the year on
/// 10 December, when LPB calls Beta finished: its 200 is lost on its last payment, 1 September.
async fn a_loss_stated_after_a_sync<F: AsyncFnOnce(&TestApp)>(between: F) -> TestApp {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-11-01T10:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", before_beta_is_lost()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(balance_on(&app, LOANS, "2026-11-01").await, Some(d("800")));
    between(&app).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let client = app.login_admin().await;
    sidecar.reset().await;
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    app
}

#[tokio::test]
async fn a_point_a_sync_read_before_a_loss_lpb_states_later_is_rewritten_lower() {
    let app = a_loss_stated_after_a_sync(async |_: &TestApp| {}).await;

    // Read live on 1 November with Beta's 200 still owed: the loss explains it, it gives way.
    assert_eq!(balance_on(&app, LOANS, "2026-11-01").await, Some(d("600")));
    for day in ["2026-09-01", "2026-11-02", "2026-12-04"] {
        assert_eq!(balance_on(&app, LOANS, day).await, Some(d("600")), "{day}");
    }
    let loans = history(&app, LOANS).await;
    assert!(every_day(&loans, "2026-12-10"), "{loans:?}");
}

#[tokio::test]
async fn a_point_typed_by_hand_is_never_rewritten_by_a_loss_lpb_states_later() {
    let app = a_loss_stated_after_a_sync(async |app: &TestApp| {
        let id = account(app, LOANS).await.unwrap().0;
        picsou::db::query(
            "UPDATE balance_snapshot SET source = 'MANUAL' WHERE account_id = $1 AND date = $2",
        )
        .bind(id)
        .bind(date("2026-11-01"))
        .execute(&app.state.db)
        .await
        .unwrap();
    })
    .await;

    // The member's own value stays, and the rebuild stops rather than contradict it.
    let on_november = history(&app, LOANS)
        .await
        .into_iter()
        .find(|p| p.0 == date("2026-11-01").unwrap())
        .map(|p| (p.1, p.3));
    assert_eq!(on_november, Some((d("800"), "MANUAL".to_owned())));
    assert_eq!(balance_on(&app, LOANS, "2026-11-02").await, None);
}

#[tokio::test]
async fn the_history_carried_over_from_the_accounts_per_loan_gives_way_to_the_rebuilt_curve() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    app.clock.set("2026-12-10T11:00:00Z".parse().unwrap());
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    // Two accounts per loan an earlier import wrote, each with the balances its syncs read.
    let now = app.state.clock.now();
    for (external_id, points) in [
        (
            "premiere_brique_loan_L1",
            [("2026-02-01", "1000"), ("2026-07-01", "777")],
        ),
        (
            "premiere_brique_loan_L2",
            [("2026-02-01", "450"), ("2026-07-01", "500")],
        ),
    ] {
        let mut draft = NewAccount::new(member_id, "Ancien", AccountType::Crowdfunding);
        draft.provider = Some("La Première Brique".to_owned());
        draft.external_account_id = Some(external_id.to_owned());
        draft.is_manual = false;
        let id = accounts::insert(&app.state.db, &draft, now)
            .await
            .unwrap()
            .id;
        for (day, balance) in points {
            picsou::db::query(
                "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, \
                 created_at, source) VALUES ($1, $2, $3, $3, $4, 'DERIVED')",
            )
            .bind(id)
            .bind(date(day))
            .bind(d(balance))
            .bind(now)
            .execute(&app.state.db)
            .await
            .unwrap();
        }
    }
    answer(&sidecar, "/portfolio", a_year_of_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    // The copies (1 450 then 1 277) are replaced by the closing values, one point a day.
    for (day, value) in [
        ("2026-01-05", "1000"),
        ("2026-02-01", "1500"),
        ("2026-03-05", "1700"),
        ("2026-07-01", "1100"),
        ("2026-12-09", "900"),
        ("2026-12-10", "900"),
    ] {
        assert_eq!(balance_on(&app, LOANS, day).await, Some(d(value)), "{day}");
    }
    let loans = history(&app, LOANS).await;
    let first = date("2026-01-05").unwrap();
    assert_eq!(loans.first().map(|p| p.0), Some(first));
    assert_eq!(
        loans.len() as i64,
        (date("2026-12-10").unwrap() - first).num_days() + 1
    );

    // The next day, the point the migration's sync read live on the 10th fits: nothing is
    // refused, and the 11th is added.
    app.clock.set("2026-12-11T11:00:00Z".parse().unwrap());
    let client = app.login_admin().await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");
    assert_eq!(balance_on(&app, LOANS, "2026-12-10").await, Some(d("900")));
    assert_eq!(history(&app, LOANS).await.len(), loans.len() + 1);
}

#[tokio::test]
async fn a_repayment_month_with_a_part_left_out_says_so_on_both_engines() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    let mut body = two_loans();
    // Beta's paid instalment: its interest, bonus and penalty left out.
    for line in body["instalments"].as_array_mut().unwrap() {
        if line["project"] == "Projet Beta" && line["paid"] == true {
            line["interestEur"] = Value::Null;
            line["bonusEur"] = Value::Null;
            line["penaltyEur"] = Value::Null;
        }
    }
    answer(&sidecar, "/portfolio", body).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let months: Value = client
        .get(&format!("/api/accounts/{id}/loans/repayments"))
        .send()
        .await
        .json();
    let october = months
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["month"] == "2025-10")
        .unwrap();
    assert_eq!(october["gainPartial"], true, "{months}");
    assert_eq!(october["capitalPartial"], false, "{months}");
    // Nothing known, never an unknown gain added as 0 in silence; its capital still counts.
    assert_eq!(october["gainEur"].as_f64(), Some(0.0), "{months}");
    assert_eq!(october["capitalEur"].as_f64(), Some(500.0), "{months}");
}

#[tokio::test]
async fn the_repayments_add_up_by_month_of_payment_for_the_owner_only() {
    let sidecar = MockServer::start().await;
    let app = app_with_sidecar(URL, &sidecar).await;
    let (client, member_id) = admin(&app).await;
    store_session(&app, BANK, member_id, "state-1").await;
    answer(&sidecar, "/portfolio", two_loans()).await;
    assert_eq!(sync(&app, &client).await["syncStatus"], "SUCCESS");

    let id = account(&app, LOANS).await.unwrap().0;
    let path = format!("/api/accounts/{id}/loans/repayments");
    let months: Value = client.get(&path).send().await.json();
    // Beta paid in October (60 of interest, a penalty of 3), Alpha in November (50 and a bonus of
    // 5); the scheduled instalments are not repayments.
    let figures: Vec<(&str, Option<f64>, Option<f64>)> = months
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["month"].as_str().unwrap(),
                m["capitalEur"].as_f64(),
                m["gainEur"].as_f64(),
            )
        })
        .collect();
    assert_eq!(
        figures,
        [
            ("2025-10", Some(500.0), Some(63.0)),
            ("2025-11", Some(400.0), Some(55.0)),
        ],
        "{months}"
    );
    // Every part known: no month says it is partial.
    assert!(
        months
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["capitalPartial"] == false && m["gainPartial"] == false),
        "{months}"
    );
    let (other, _) = super::support::member(&app, "other-member").await;
    assert_eq!(other.get(&path).send().await.status, 404);
}

#[tokio::test]
async fn an_account_the_member_keeps_by_hand_is_left_alone_while_still_listed() {
    let sidecar = MockServer::start().await;
    answer(&sidecar, "/portfolio", snapshot(vec![], "20", Some(vec![]))).await;
    check_kept_by_hand(BANK, URL, BASE, &sidecar, "premiere_brique_wallet").await;
}
