//! Integration tests of the budget module (track T3), over HTTP.

use std::sync::Arc;

use chrono::NaiveDate;
use picsou::budget::ai_job::{
    AiCategorizer, CategorizationInput, CategorizationResult, CategoryOption, CategorySuggestion,
    Example,
};
use picsou::budget::logos::DuckDuckGo;
use picsou::ledger::accounts::{self, NewAccount};
use picsou::ledger::model::{Account, AccountType, NewTransaction};
use picsou::ledger::transactions;
use picsou::testing::{Client, TestApp, epoch};
use rust_decimal::Decimal;
use serde_json::{Value, json};

fn d(v: &str) -> Decimal {
    v.parse().unwrap()
}

fn day(v: &str) -> NaiveDate {
    v.parse().unwrap()
}

struct Ctx {
    app: TestApp,
    member: i64,
    client: Client,
}

async fn ctx() -> Ctx {
    let app = TestApp::with_admin().await;
    let (_, member) = app.create_member("alice", "password-1234").await;
    let client = app.login("alice", "password-1234").await;
    Ctx {
        app,
        member,
        client,
    }
}

impl Ctx {
    async fn account(&self, name: &str, account_type: AccountType) -> Account {
        let mut draft = NewAccount::new(self.member, name, account_type);
        draft.current_balance = d("1000");
        accounts::insert(&self.app.state.db, &draft, epoch())
            .await
            .unwrap()
    }

    async fn tx(
        &self,
        account: &Account,
        date: &str,
        amount: &str,
        label: &str,
        category: Option<i64>,
    ) -> i64 {
        let mut row = NewTransaction::new(account.id, day(date), label, d(amount));
        row.counterparty = Some(label.to_owned());
        row.category_id = category;
        transactions::insert(&self.app.state.db, &row, epoch())
            .await
            .unwrap()
            .id
    }

    async fn category(&self, name: &str, kind: &str, parent: Option<i64>) -> i64 {
        let r = self
            .client
            .post("/api/categories")
            .json(&json!({"name": name, "kind": kind, "parentId": parent}))
            .send()
            .await;
        assert_eq!(r.status, 201, "{}", r.text());
        r.json()["id"].as_i64().unwrap()
    }

    async fn get(&self, path: &str) -> Value {
        let r = self.client.get(path).send().await;
        assert_eq!(r.status, 200, "{path}: {}", r.text());
        r.json()
    }
}

fn num(v: &Value) -> String {
    v.to_string()
}

#[tokio::test]
async fn categories_are_seeded_on_first_read_and_follow_the_one_level_tree() {
    let c = ctx().await;
    let all = c.get("/api/categories").await;
    assert_eq!(all.as_array().unwrap().len(), 20);
    assert_eq!(all[0]["name"], "Courses");

    let leisure = c.category("Sorties", "EXPENSE", None).await;
    assert_eq!(c.get("/api/categories").await[20]["sortOrder"], 20);
    let cinema = c.category("Cinéma", "EXPENSE", Some(leisure)).await;
    let r = c
        .client
        .post("/api/categories")
        .json(&json!({"name": "Prime", "kind": "INCOME", "parentId": leisure}))
        .send()
        .await;
    assert_eq!(
        (r.status.as_u16(), r.json()["detail"].clone()),
        (400, json!("A sub-category must share its parent's kind"))
    );
    let r = c
        .client
        .post("/api/categories")
        .json(&json!({"name": "x", "kind": "EXPENSE", "parentId": cinema}))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "Categories support a single level of nesting"
    );
    let r = c
        .client
        .put(&format!("/api/categories/{cinema}"))
        .json(&json!({"name": "x", "kind": "EXPENSE", "parentId": cinema}))
        .send()
        .await;
    assert_eq!(r.json()["detail"], "A category cannot be its own parent");
    let r = c
        .client
        .put(&format!("/api/categories/{leisure}"))
        .json(&json!({"name": "x", "kind": "INCOME"}))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "A category with sub-categories cannot change kind"
    );
    let r = c
        .client
        .post("/api/categories")
        .json(&json!({"name": "x", "kind": "EXPENSE", "parentId": 999999}))
        .send()
        .await;
    assert_eq!(
        (r.status.as_u16(), r.json()["detail"].clone()),
        (404, json!("Category not found"))
    );
    let r = c
        .client
        .post("/api/categories")
        .json(&json!({"name": " "}))
        .send()
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["errors"],
        json!({"name": "must not be blank", "kind": "must not be null"})
    );

    let r = c
        .client
        .delete(&format!("/api/categories/{leisure}"))
        .send()
        .await;
    assert_eq!(r.status, 204);
    let all = c.get("/api/categories").await;
    let archived: Vec<_> = all
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["archived"] == true)
        .map(|x| x["id"].as_i64().unwrap())
        .collect();
    assert_eq!(archived, vec![leisure, cinema]);
    let r = c
        .client
        .post(&format!("/api/categories/{leisure}/unarchive"))
        .send()
        .await;
    assert_eq!(r.json()["archived"], false);
    assert!(
        c.get("/api/categories")
            .await
            .as_array()
            .unwrap()
            .iter()
            .all(|x| x["archived"] == false)
    );
}

#[tokio::test]
async fn categories_are_member_scoped() {
    let c = ctx().await;
    let mine = c.category("Mine", "EXPENSE", None).await;
    c.app.create_member("bob", "password-1234").await;
    let bob = c.app.login("bob", "password-1234").await;
    let r = bob
        .put(&format!("/api/categories/{mine}"))
        .json(&json!({"name": "x", "kind": "EXPENSE"}))
        .send()
        .await;
    assert_eq!(r.status, 404);
    let r = bob
        .post("/api/budgets")
        .json(&json!({"categoryId": mine, "monthlyLimit": 10}))
        .send()
        .await;
    assert_eq!(r.status, 404);
}

#[tokio::test]
async fn settings_are_created_on_first_read_and_validated() {
    let c = ctx().await;
    let s = c.get("/api/budget/settings").await;
    assert_eq!(
        s,
        json!({"cycleStartDay": 1, "logoFetchEnabled": false, "aiAvailable": false,
        "aiMode": "AUTO_HIGH_CONFIDENCE", "aiConfidenceThreshold": 75,
        "currentCycleStart": "2026-01-01", "currentCycleEnd": "2026-01-31"})
    );
    let rows: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM budget_settings WHERE member_id = $1")
            .bind(c.member)
            .fetch_one(&c.app.state.db)
            .await
            .unwrap();
    assert_eq!(rows, 1);
    let r = c
        .client
        .put("/api/budget/settings")
        .json(&json!({"cycleStartDay": 25, "aiMode": "SUGGEST", "aiConfidenceThreshold": 80}))
        .send()
        .await;
    assert_eq!(r.json()["currentCycleStart"], "2025-12-25");
    assert_eq!(r.json()["currentCycleEnd"], "2026-01-24");
    let r = c
        .client
        .put("/api/budget/settings")
        .json(&json!({"cycleStartDay": 29, "aiConfidenceThreshold": 101}))
        .send()
        .await;
    assert_eq!(r.status, 422);
    assert_eq!(
        r.json()["errors"],
        json!({"cycleStartDay": "must be less than or equal to 28",
        "aiMode": "must not be null", "aiConfidenceThreshold": "must be less than or equal to 100"})
    );
    let r = c
        .client
        .put("/api/budget/settings")
        .json(&json!({"aiMode": "SUGGEST"}))
        .header("Accept-Language", "fr")
        .send()
        .await;
    assert_eq!(
        r.json()["errors"]["cycleStartDay"],
        "doit être supérieur ou égal à 1"
    );
}

#[tokio::test]
async fn envelopes_score_the_current_cycle_with_refunds_rollups_and_java_scales() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let snacks = c.category("Snacks", "EXPENSE", Some(food)).await;

    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": food, "monthlyLimit": 400.0}))
        .send()
        .await;
    assert_eq!(r.status, 201);
    let created = r.json();
    assert_eq!(
        (
            num(&created["spent"]),
            num(&created["percent"]),
            num(&created["remaining"])
        ),
        ("0".into(), "0.0000".into(), "400.0".into())
    );
    assert_eq!(created["rollup"], true);
    let id = created["id"].as_i64().unwrap();

    c.tx(&checking, "2026-01-05", "-123.45", "Shop", Some(food))
        .await;
    c.tx(&checking, "2026-01-06", "-100", "Chips", Some(snacks))
        .await;
    c.tx(&checking, "2026-01-07", "20", "Refund", Some(food))
        .await;
    c.tx(&checking, "2025-12-31", "-999", "Last month", Some(food))
        .await;
    let hidden = c.account("Copy", AccountType::Checking).await;
    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(hidden.id)
        .execute(&c.app.state.db)
        .await
        .unwrap();
    c.tx(&hidden, "2026-01-05", "-500", "Dup", Some(food)).await;

    let b = &c.get("/api/budgets").await[0];
    assert_eq!(num(&b["spent"]), "203.45000000");
    assert_eq!(num(&b["monthlyLimit"]), "400.00");
    assert_eq!(num(&b["remaining"]), "196.55000000");
    assert_eq!(num(&b["percent"]), "50.8600");
    assert_eq!(b["overBudget"], false);

    let r = c
        .client
        .put(&format!("/api/budgets/{id}"))
        .json(&json!({"categoryId": food, "monthlyLimit": 150.5}))
        .send()
        .await;
    assert_eq!(num(&r.json()["monthlyLimit"]), "150.5");
    assert_eq!(r.json()["overBudget"], true);

    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": snacks, "monthlyLimit": 10}))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "This category's parent already has a budget"
    );
    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": food, "monthlyLimit": 10}))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "A budget already exists for this category"
    );
    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": food, "monthlyLimit": -1}))
        .send()
        .await;
    assert_eq!(
        r.json()["errors"],
        json!({"monthlyLimit": "must be greater than or equal to 0"})
    );

    assert_eq!(
        c.client
            .delete(&format!("/api/budgets/{id}"))
            .send()
            .await
            .status,
        204
    );
    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": snacks, "monthlyLimit": 10}))
        .send()
        .await;
    assert_eq!(r.status, 201);
    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": food, "monthlyLimit": 10}))
        .send()
        .await;
    assert_eq!(
        r.json()["detail"],
        "A sub-category of this category already has a budget"
    );
    assert_eq!(
        c.client.delete("/api/budgets/424242").send().await.json()["detail"],
        "Budget not found"
    );
}

#[tokio::test]
async fn budget_totals_only_include_the_members_visible_non_neutral_rows() {
    let c = ctx().await;
    let visible = c.account("Visible", AccountType::Checking).await;
    let hidden = c.account("Hidden", AccountType::Checking).await;
    let deleted = c.account("Deleted", AccountType::Savings).await;
    let (_, other) = c.app.create_member("second", "password-1234").await;
    let foreign = accounts::insert(
        &c.app.state.db,
        &NewAccount::new(other, "Other", AccountType::Checking),
        epoch(),
    )
    .await
    .unwrap();
    for account in [&hidden, &deleted, &foreign] {
        c.tx(account, "2026-01-03", "-99", "Excluded", None).await;
    }
    let db = &c.app.state.db;
    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(hidden.id)
        .execute(db)
        .await
        .unwrap();
    picsou::db::query("UPDATE account SET deleted_at = $1 WHERE id = $2")
        .bind(epoch())
        .bind(deleted.id)
        .execute(db)
        .await
        .unwrap();
    let mut neutral = NewTransaction::new(visible.id, day("2026-01-03"), "Copy", d("-50"));
    neutral.budget_neutral = true;
    transactions::insert(db, &neutral, epoch()).await.unwrap();
    c.tx(&visible, "2026-01-03", "-12.34", "Purchase", None)
        .await;

    for path in ["/api/cashflow", "/api/cashflow/flow"] {
        assert_eq!(num(&c.get(path).await["expense"]), "12.34000000", "{path}");
    }
    let spending = c.get("/api/spending/by-category").await;
    assert_eq!(num(&spending["totalExpense"]), "12.34000000");
    assert_eq!(spending["categories"][0]["count"], 1);
    assert_eq!(
        num(&c.get("/api/allocation").await["totalStock"]),
        "1000.00000000"
    );
}

#[tokio::test]
async fn cashflow_splits_by_sign_excludes_transfers_and_buckets_per_cycle() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let transfer = c.category("Move", "TRANSFER", None).await;
    c.tx(&checking, "2026-01-02", "2000", "Salary", None).await;
    c.tx(&checking, "2026-01-03", "-500", "Rent", None).await;
    c.tx(
        &checking,
        "2026-01-04",
        "-300",
        "To savings",
        Some(transfer),
    )
    .await;
    c.tx(&checking, "2025-12-10", "-50", "December", None).await;

    let cf = c.get("/api/cashflow").await;
    assert_eq!(
        (cf["from"].clone(), cf["to"].clone()),
        (json!("2026-01-01"), json!("2026-01-31"))
    );
    assert_eq!(
        (num(&cf["income"]), num(&cf["expense"]), num(&cf["net"])),
        (
            "2000.00000000".into(),
            "500.00000000".into(),
            "1500.00000000".into()
        )
    );
    assert_eq!(cf["series"].as_array().unwrap().len(), 1);
    assert_eq!(cf["series"][0]["label"], "2026-01");

    let past = c.get("/api/cashflow?period=CYCLE&anchor=2025-12-20").await;
    assert_eq!(past["from"], "2025-12-01");
    assert_eq!(num(&past["expense"]), "50.00000000");
    let ytd = c.get("/api/cashflow?period=YTD&anchor=2025-12-31").await;
    assert_eq!(
        (ytd["from"].clone(), ytd["to"].clone()),
        (json!("2025-01-01"), json!("2025-12-31"))
    );
    assert_eq!(ytd["series"].as_array().unwrap().len(), 12);

    let r = c.client.get("/api/cashflow?period=MONTH").send().await;
    assert_eq!(
        (r.status.as_u16(), r.json()["detail"].clone()),
        (400, json!("Failed to convert 'period' with value: 'MONTH'"))
    );
    let r = c.client.get("/api/cashflow?anchor=nope").send().await;
    assert_eq!(
        r.json()["detail"],
        "Failed to convert 'anchor' with value: 'nope'"
    );
}

#[tokio::test]
async fn flow_balances_the_hub_with_savings_and_unspent() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let livret = c.account("Livret A", AccountType::LivretA).await;
    let transfer = c.category("Move", "TRANSFER", None).await;
    let salary = c.category("Pay", "INCOME", None).await;
    c.tx(&checking, "2026-01-02", "2000", "Salary", Some(salary))
        .await;
    c.tx(&checking, "2026-01-03", "-500", "Rent", None).await;
    c.tx(&checking, "2026-01-04", "-300", "To livret", Some(transfer))
        .await;
    c.tx(
        &livret,
        "2026-01-04",
        "300",
        "From checking",
        Some(transfer),
    )
    .await;

    let f = c.get("/api/cashflow/flow").await;
    let types: Vec<_> = f["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        types,
        vec!["INCOME", "HUB", "EXPENSE", "SAVINGS", "UNSPENT"]
    );
    assert_eq!(f["nodes"][3]["key"], format!("acct:{}", livret.id));
    assert_eq!(f["nodes"][3]["assetClass"], "SAVINGS");
    assert_eq!(f["nodes"][2]["key"], "__expense_uncat__");
    assert!(f["nodes"][1].get("label").is_none());
    assert_eq!(num(&f["saved"]), "300.00000000");
    assert_eq!(num(&f["transferredOut"]), "0");
    let unspent = f["links"].as_array().unwrap().last().unwrap();
    assert_eq!(num(&unspent["value"]), "1200.00000000");

    let empty = c.get("/api/cashflow/flow?anchor=2024-06-01").await;
    assert_eq!(empty["nodes"], json!([]));
    assert_eq!(num(&empty["income"]), "0");
}

#[tokio::test]
async fn flow_balances_multi_livret_withdrawal_and_deposit_with_negative_net() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let ldds = c.account("LDDS", AccountType::Ldds).await;
    let lep = c.account("LEP", AccountType::Lep).await;
    let transfer = c.category("Move", "TRANSFER", None).await;
    let salary = c.category("Pay", "INCOME", None).await;
    let housing = c.category("Housing", "EXPENSE", None).await;

    c.tx(&checking, "2026-01-02", "2400", "Salary", Some(salary))
        .await;
    c.tx(&checking, "2026-01-05", "-2550.25", "Rent", Some(housing))
        .await;
    c.tx(&ldds, "2026-01-10", "-1500", "To checking", Some(transfer))
        .await;
    c.tx(&checking, "2026-01-10", "1500", "LDDS", Some(transfer))
        .await;
    c.tx(&checking, "2026-01-12", "-800", "To LEP", Some(transfer))
        .await;
    c.tx(&lep, "2026-01-12", "800", "Checking", Some(transfer))
        .await;

    let f = c.get("/api/cashflow/flow").await;
    let types: Vec<_> = f["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["type"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        types,
        vec![
            "INCOME",
            "WITHDRAWAL",
            "HUB",
            "EXPENSE",
            "SAVINGS",
            "UNSPENT"
        ]
    );
    assert_eq!(f["nodes"][1]["key"], format!("acct:{}", ldds.id));
    assert_eq!(f["nodes"][1]["assetClass"], "SAVINGS");
    assert_eq!(f["nodes"][4]["key"], format!("acct:{}", lep.id));
    assert_eq!(f["nodes"][4]["assetClass"], "SAVINGS");

    assert_eq!(d(&num(&f["income"])), d("2400"));
    assert_eq!(d(&num(&f["expense"])), d("2550.25"));
    assert_eq!(d(&num(&f["net"])), d("-150.25"));
    assert_eq!(d(&num(&f["withdrawn"])), d("1500"));
    assert_eq!(d(&num(&f["saved"])), d("800"));
    assert_eq!(d(&num(&f["transferredIn"])), d("0"));
    assert_eq!(d(&num(&f["transferredOut"])), d("0"));

    let links = f["links"].as_array().unwrap();
    let into_hub: Decimal = links
        .iter()
        .filter(|l| l["target"].as_u64() == Some(2))
        .map(|l| d(&num(&l["value"])))
        .sum();
    let out_of_hub: Decimal = links
        .iter()
        .filter(|l| l["source"].as_u64() == Some(2))
        .map(|l| d(&num(&l["value"])))
        .sum();
    assert_eq!(into_hub, d("3900"));
    assert_eq!(out_of_hub, d("3900"));
    let unspent = links.last().unwrap();
    assert_eq!(d(&num(&unspent["value"])), d("549.75"));
}

#[tokio::test]
async fn flow_caps_expense_nodes_and_rolls_the_tail_into_more() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for i in 1..=10 {
        let cat = c.category(&format!("C{i}"), "EXPENSE", None).await;
        c.tx(
            &checking,
            "2026-01-05",
            &format!("-{}", i * 10),
            "x",
            Some(cat),
        )
        .await;
    }
    let f = c.get("/api/cashflow/flow").await;
    let expense: Vec<_> = f["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["type"] == "EXPENSE")
        .collect();
    assert_eq!(expense.len(), 8);
    assert_eq!(expense[7]["key"], "__expense_more__");
    let more = f["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["target"].as_u64() == Some(1 + 1 + 7))
        .unwrap();
    assert_eq!(num(&more["value"]), "60.00000000");
}

#[tokio::test]
async fn spending_ranks_leaves_with_parents_and_drills_a_subtree() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let snacks = c.category("Snacks", "EXPENSE", Some(food)).await;
    let drinks = c.category("Drinks", "EXPENSE", Some(food)).await;
    c.tx(&checking, "2026-01-05", "-30", "a", Some(food)).await;
    c.tx(&checking, "2026-01-06", "-60", "b", Some(snacks))
        .await;
    c.tx(&checking, "2026-01-07", "-10", "c", None).await;
    c.tx(&checking, "2026-01-08", "50", "income", None).await;

    let s = c.get("/api/spending/by-category").await;
    assert_eq!(num(&s["totalExpense"]), "100.00000000");
    let cats = s["categories"].as_array().unwrap();
    assert_eq!(cats.len(), 3);
    assert_eq!(cats[0]["categoryId"], snacks);
    assert_eq!(cats[0]["parentId"], food);
    assert_eq!(num(&cats[0]["share"]), "0.6000");
    assert!(cats[1].get("parentId").is_none());
    assert!(cats[2].get("categoryId").is_none());

    let detail = c.get(&format!("/api/spending/category/{food}")).await;
    assert_eq!(num(&detail["total"]), "-90.00000000");
    assert_eq!(detail["count"], 2);
    assert_eq!(detail["transactions"][0]["categoryName"], "Snacks");
    let children = detail["children"].as_array().unwrap();
    assert_eq!(children[0]["categoryId"], snacks);
    assert_eq!(
        (num(&children[1]["total"]), children[1]["count"].clone()),
        ("0".into(), json!(0))
    );
    assert_eq!(children[1]["categoryId"], drinks);
    assert_eq!(
        c.client
            .get("/api/spending/category/999999")
            .send()
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn allocation_caps_pockets_at_the_parent_balance_and_skips_excluded_parents() {
    let c = ctx().await;
    let wallet = c.account("Wallet", AccountType::Checking).await;
    let other = c.account("Other", AccountType::Other).await;
    // The two savings pockets exceed the wallet's balance. The third belongs to a class
    // outside the allocation and cannot add stock of its own.
    for (name, parent) in [("A", wallet.id), ("B", wallet.id), ("C", other.id)] {
        let mut pocket = NewAccount::new(c.member, name, AccountType::Savings);
        pocket.current_balance = d("700");
        pocket.parent_account_id = Some(parent);
        accounts::insert(&c.app.state.db, &pocket, epoch())
            .await
            .unwrap();
    }

    let allocation = c.get("/api/allocation").await;
    assert_eq!(d(&num(&allocation["totalStock"])), d("1000"));
    let stock = &allocation["stock"];
    assert_eq!(stock[1]["assetClass"], "SAVINGS");
    assert_eq!(d(&num(&stock[1]["amount"])), d("1000"));
}

#[tokio::test]
async fn allocation_groups_stock_by_class_and_counts_incoming_transfers() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let livret = c.account("Livret", AccountType::LivretA).await;
    c.account("House", AccountType::RealEstate).await;
    let transfer = c.category("Move", "TRANSFER", None).await;
    c.tx(&checking, "2026-01-04", "-300", "out", Some(transfer))
        .await;
    c.tx(&livret, "2026-01-04", "300", "in", Some(transfer))
        .await;
    c.tx(&livret, "2026-01-05", "200", "in", Some(transfer))
        .await;
    let a = c.get("/api/allocation").await;
    let classes: Vec<_> = a["stock"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["assetClass"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(classes, vec!["CURRENT", "SAVINGS"]);
    assert_eq!(num(&a["stock"][0]["percent"]), "50.00");
    assert_eq!(a["contributions"].as_array().unwrap().len(), 1);
    assert_eq!(num(&a["totalContributions"]), "500.00000000");
    assert_eq!(a["contributions"][0]["accountId"], livret.id);
}

#[tokio::test]
async fn a_learned_rule_is_found_again_whatever_the_case_of_its_accents() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let upper = c
        .tx(&checking, "2026-01-02", "-12.00", "ÉPICERIE DU COIN", None)
        .await;
    let lower = c
        .tx(&checking, "2026-01-03", "-8.00", "épicerie du coin", None)
        .await;

    for id in [upper, lower] {
        let r = c
            .client
            .put(&format!("/api/transactions/{id}/category"))
            .json(&json!({"categoryId": food, "createRule": true}))
            .send()
            .await;
        assert_eq!(r.status, 204);
    }

    let rules = c.get("/api/categorization-rules").await;
    assert_eq!(rules.as_array().unwrap().len(), 1, "{rules}");
}

#[tokio::test]
async fn manual_categorization_learns_a_rule_and_never_overrides_a_manual_choice() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let subs = c.category("Subs", "EXPENSE", None).await;
    let other = c.category("Other", "EXPENSE", None).await;
    let first = c
        .tx(&checking, "2026-01-02", "-9.99", "NETFLIX", None)
        .await;
    let second = c
        .tx(&checking, "2026-01-03", "-9.99", "NETFLIX", None)
        .await;
    let manual = c
        .tx(&checking, "2026-01-04", "-9.99", "NETFLIX", None)
        .await;
    let r = c
        .client
        .put(&format!("/api/transactions/{manual}/category"))
        .json(&json!({"categoryId": other}))
        .send()
        .await;
    assert_eq!(r.status, 204);

    let r = c
        .client
        .put(&format!("/api/transactions/{first}/category"))
        .json(&json!({"categoryId": subs, "createRule": true}))
        .send()
        .await;
    assert_eq!(r.status, 204);
    let rules = c.get("/api/categorization-rules").await;
    assert_eq!(rules[0]["source"], "AUTO");
    assert_eq!(rules[0]["matchType"], "COUNTERPARTY");
    let tx_cat = |id: i64| {
        let db = c.app.state.db.clone();
        async move {
            picsou::db::query_scalar::<Option<i64>>(
                "SELECT category_id FROM \"transaction\" WHERE id = $1",
            )
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(tx_cat(second).await, Some(subs));
    assert_eq!(tx_cat(manual).await, Some(other));
    assert!(
        c.get("/api/transactions/uncategorized")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );

    let r = c
        .client
        .put("/api/transactions/999999/category")
        .json(&json!({"categoryId": subs}))
        .send()
        .await;
    assert_eq!(r.json()["detail"], "Transaction not found");
    let r = c
        .client
        .put(&format!("/api/transactions/{first}/category"))
        .json(&json!({}))
        .send()
        .await;
    assert_eq!(
        r.json()["errors"],
        json!({"categoryId": "must not be null"})
    );
}

#[tokio::test]
async fn a_null_category_puts_the_operation_back_among_the_ones_to_categorize() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let id = c
        .tx(&checking, "2026-01-02", "-12.00", "EPICERIE", None)
        .await;
    let put = |body: Value| {
        let client = &c.client;
        async move {
            client
                .put(&format!("/api/transactions/{id}/category"))
                .json(&body)
                .send()
                .await
        }
    };
    let inbox_ids = || async {
        c.get("/api/transactions/uncategorized")
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_i64().unwrap())
            .collect::<Vec<_>>()
    };

    assert_eq!(put(json!({"categoryId": food})).await.status, 204);
    assert!(inbox_ids().await.is_empty());

    assert_eq!(put(json!({"categoryId": null})).await.status, 204);
    assert_eq!(inbox_ids().await, vec![id]);
    let (category, manual) = picsou::db::query_as::<(Option<i64>, bool)>(
        "SELECT category_id, category_manual FROM \"transaction\" WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(
        (category, manual),
        (None, false),
        "the rules may file it again"
    );

    // A rule needs a category; leaving the field out is still refused.
    let r = put(json!({"categoryId": null, "createRule": true})).await;
    assert_eq!(
        r.json()["errors"],
        json!({"categoryId": "must not be null"})
    );
    let r = put(json!({"createRule": false})).await;
    assert_eq!(
        r.json()["errors"],
        json!({"categoryId": "must not be null"})
    );
    assert!(
        c.get("/api/categorization-rules")
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Another member cannot clear it.
    assert_eq!(put(json!({"categoryId": food})).await.status, 204);
    c.app.create_member("bob", "password-1234").await;
    let bob = c.app.login("bob", "password-1234").await;
    let r = bob
        .put(&format!("/api/transactions/{id}/category"))
        .json(&json!({"categoryId": null}))
        .send()
        .await;
    assert_eq!(r.json()["detail"], "Transaction not found");
    assert!(inbox_ids().await.is_empty());
}

#[tokio::test]
async fn rules_crud_preview_and_recategorize() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    c.tx(&checking, "2026-01-02", "-12", "CARREFOUR CITY 12", None)
        .await;
    c.tx(&checking, "2026-01-03", "-5", "Bakery", None).await;

    let p = c
        .client
        .post("/api/categorization-rules/preview")
        .json(&json!({"matchType": "KEYWORD", "pattern": "  carrefour "}))
        .send()
        .await
        .json();
    assert_eq!(p["matchCount"], 1);
    assert_eq!(p["transactions"][0]["date"], "2026-01-02");

    let r = c.client.post("/api/categorization-rules").json(&json!({"matchType": "KEYWORDS_ALL", "pattern": " city carrefour ", "categoryId": food})).send().await;
    assert_eq!(r.status, 201);
    let rule = r.json();
    assert_eq!(
        (
            rule["pattern"].clone(),
            rule["priority"].clone(),
            rule["source"].clone()
        ),
        (json!("city carrefour"), json!(0), json!("USER"))
    );
    let id = rule["id"].as_i64().unwrap();
    let r = c
        .client
        .post("/api/categorization-rules/recategorize")
        .send()
        .await
        .json();
    assert_eq!(r, json!({"categorized": 1}));
    assert_eq!(
        c.get("/api/transactions/uncategorized")
            .await
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let r = c.client.put(&format!("/api/categorization-rules/{id}")).json(&json!({"matchType": "KEYWORD", "pattern": "bakery", "categoryId": food, "priority": 5})).send().await;
    assert_eq!(r.json()["priority"], 5);
    assert_eq!(
        c.client
            .delete(&format!("/api/categorization-rules/{id}"))
            .send()
            .await
            .status,
        204
    );
    let r = c
        .client
        .delete(&format!("/api/categorization-rules/{id}"))
        .send()
        .await;
    assert_eq!(r.json()["detail"], "Categorization rule not found");
    let r = c
        .client
        .post("/api/categorization-rules")
        .json(&json!({"pattern": ""}))
        .send()
        .await;
    assert_eq!(r.status, 422);
}

/// The member files a row, creates the rule and ticks a similar one, while a run that has just
/// filed that one elsewhere is not committed yet.
#[tokio::test]
async fn a_ticked_row_takes_the_members_category_over_a_run_in_progress() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let other = c.category("Other", "EXPENSE", None).await;
    let filed = c
        .tx(&checking, "2026-01-10", "-12", "SYNTHETIC SHOP", None)
        .await;
    let ticked = c
        .tx(&checking, "2026-01-05", "-50", "SYNTHETIC STORE", None)
        .await;

    let mut run = c.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE \"transaction\" SET category_id = $2 WHERE id = $1")
        .bind(ticked)
        .bind(other)
        .execute(&mut run)
        .await
        .unwrap();
    let path = format!("/api/transactions/{filed}/category");
    let body = json!({
        "categoryId": food,
        "createRule": true,
        "rulePattern": "synthetic",
        "ruleMatchType": "KEYWORD",
        "applyToTransactionIds": [ticked]
    });
    let (response, ()) = tokio::join!(c.client.put(&path).json(&body).send(), async {
        c.app.wait_for_blocked(1).await;
        run.commit().await.unwrap();
    });
    assert_eq!(response.status, 204, "{}", response.text());

    let rows = c
        .get(&format!("/api/accounts/{}/transactions", checking.id))
        .await;
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == ticked)
        .unwrap();
    assert_eq!(row["categoryId"], food, "the member ticked this row");
}

/// The member runs the rules again from the "to categorize" page, and files a row by hand while
/// they run.
#[tokio::test]
async fn a_row_filed_by_hand_while_the_rules_run_keeps_the_members_category() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let gifts = c.category("Gifts", "EXPENSE", None).await;
    let rule = c
        .client
        .post("/api/categorization-rules")
        .json(&json!({"matchType": "KEYWORD", "pattern": "synthetic", "categoryId": food}))
        .send()
        .await;
    assert_eq!(rule.status, 201, "{}", rule.text());
    // The rules go through the newest row first.
    let newest = c
        .tx(&checking, "2026-01-10", "-12", "SYNTHETIC SHOP", None)
        .await;
    let present = c
        .tx(&checking, "2026-01-05", "-50", "SYNTHETIC STORE", None)
        .await;

    // Another write holds the newest row for a moment: the rules have read every row by then.
    let mut busy = c.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE \"transaction\" SET description = description WHERE id = $1")
        .bind(newest)
        .execute(&mut busy)
        .await
        .unwrap();
    let sqlite = c.app.state.db.is_sqlite();
    let filed = tokio::sync::Notify::new();
    let (run, by_hand, ()) = tokio::join!(
        c.client
            .post("/api/categorization-rules/recategorize")
            .send(),
        async {
            c.app.wait_for_blocked(1).await;
            let response = c
                .client
                .put(&format!("/api/transactions/{present}/category"))
                .json(&json!({"categoryId": gifts}))
                .send()
                .await;
            filed.notify_one();
            response
        },
        async {
            if sqlite {
                // One writer: the member's request waits for this one too.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            } else {
                filed.notified().await;
            }
            busy.commit().await.unwrap();
        },
    );
    assert_eq!(run.status, 200, "{}", run.text());
    assert_eq!(by_hand.status, 204, "{}", by_hand.text());

    let rows = c
        .get(&format!("/api/accounts/{}/transactions", checking.id))
        .await;
    let row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == present)
        .unwrap();
    assert_eq!(row["categoryId"], gifts, "the member said it was a gift");
}

#[tokio::test]
async fn search_skips_hidden_accounts_unless_asked_and_requires_the_range() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let hidden = c.account("Hidden", AccountType::Checking).await;
    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(hidden.id)
        .execute(&c.app.state.db)
        .await
        .unwrap();
    c.tx(&checking, "2026-01-02", "-1", "a", None).await;
    c.tx(&hidden, "2026-01-03", "-2", "b", None).await;
    let all = c
        .get("/api/transactions?from=2026-01-01&to=2026-01-31")
        .await;
    assert_eq!(all.as_array().unwrap().len(), 1);
    let one = c
        .get(&format!(
            "/api/transactions?from=2026-01-01&to=2026-01-31&accountId={}",
            hidden.id
        ))
        .await;
    assert_eq!(one[0]["accountName"], "Hidden");
    let r = c.client.get("/api/transactions?to=2026-01-31").send().await;
    assert_eq!(
        (r.status.as_u16(), r.json()["detail"].clone()),
        (400, json!("Required parameter 'from' is not present."))
    );
}

/// #838: a hidden account (often a second connector's copy of a bank account) counts nowhere in
/// the budget, so its rows stay out of the review queue, the rule preview and the rule pass.
#[tokio::test]
async fn categorization_queue_leaves_hidden_accounts_out() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let hidden = c.account("Copy", AccountType::Checking).await;
    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(hidden.id)
        .execute(&c.app.state.db)
        .await
        .unwrap();
    let visible_row = c
        .tx(&checking, "2026-01-02", "-12", "CARREFOUR CITY", None)
        .await;
    let hidden_row = c
        .tx(&hidden, "2026-01-02", "-12", "CARREFOUR CITY", None)
        .await;
    let food = c.category("Food", "EXPENSE", None).await;

    let queue = c.get("/api/transactions/uncategorized").await;
    let ids: Vec<i64> = queue
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![visible_row]);

    let p = c
        .client
        .post("/api/categorization-rules/preview")
        .json(&json!({"matchType": "KEYWORD", "pattern": "carrefour"}))
        .send()
        .await
        .json();
    assert_eq!(p["matchCount"], 1);
    assert_eq!(p["transactions"][0]["id"], visible_row);

    let r = c
        .client
        .post("/api/categorization-rules")
        .json(&json!({"matchType": "KEYWORD", "pattern": "carrefour", "categoryId": food}))
        .send()
        .await;
    assert_eq!(r.status, 201);
    let r = c
        .client
        .post("/api/categorization-rules/recategorize")
        .send()
        .await
        .json();
    assert_eq!(r, json!({"categorized": 1}));
    let hidden_category: Option<i64> =
        picsou::db::query_scalar("SELECT category_id FROM \"transaction\" WHERE id = $1")
            .bind(hidden_row)
            .fetch_one(&c.app.state.db)
            .await
            .unwrap();
    assert_eq!(hidden_category, None);
}

#[tokio::test]
async fn recategorize_recomputes_stale_masked_card_merchant_labels() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;

    let mut bakery = NewTransaction::new(
        checking.id,
        day("2026-01-05"),
        "  CB BOULANGERIE X   FACT 300926\n123456******7",
        d("-6.50"),
    );
    bakery.merchant_label = Some("7".to_owned());
    let bakery_id = transactions::insert(&c.app.state.db, &bakery, epoch())
        .await
        .unwrap()
        .id;

    let mut market = NewTransaction::new(
        checking.id,
        day("2026-01-06"),
        "  CB CARREFOUR MARKET   FACT 300926\n123456******7",
        d("-42.00"),
    );
    market.merchant_label = Some("7".to_owned());
    let market_id = transactions::insert(&c.app.state.db, &market, epoch())
        .await
        .unwrap()
        .id;

    let r = c
        .client
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    for (id, label, has_brand) in [
        (bakery_id, "Boulangerie X Fact", false),
        (market_id, "Carrefour Market Fact", true),
    ] {
        let (stored_label, brand): (Option<String>, Option<i64>) = picsou::db::query_as(
            "SELECT merchant_label, merchant_brand_id FROM \"transaction\" WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&c.app.state.db)
        .await
        .unwrap();
        assert_eq!(stored_label.as_deref(), Some(label));
        assert_eq!(brand.is_some(), has_brand, "{label}");
    }
}

#[tokio::test]
async fn recurring_series_lifecycle_calendar_and_activity() {
    let c = ctx().await;
    let r = c.client.post("/api/recurring").json(&json!({"label": " Gym ", "expectedAmount": -29.999, "cadence": "MONTHLY", "nextDueDate": "2026-01-20"})).send().await;
    assert_eq!(r.status, 201);
    let s = r.json();
    assert_eq!(
        (
            s["label"].clone(),
            s["status"].clone(),
            s["runtimeStatus"].clone()
        ),
        (json!("Gym"), json!("CONFIRMED"), json!("SCHEDULED"))
    );
    assert_eq!(num(&s["expectedAmount"]), "-29.999");
    let id = s["id"].as_i64().unwrap();
    let list = c.get("/api/recurring").await;
    assert_eq!(num(&list[0]["expectedAmount"]), "-30.00");
    assert_eq!(list[0]["runtimeStatus"], "DUE_SOON");

    let cal = c.get("/api/recurring/calendar?horizonDays=60").await;
    let dues: Vec<_> = cal
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["dueDate"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(dues, vec!["2026-01-20", "2026-02-20"]);

    let card = c.account("Amex", AccountType::CreditCard).await;
    picsou::db::query("UPDATE account SET payment_due_date = '2026-01-25', payment_due_amount = 120.5 WHERE id = $1").bind(card.id).execute(&c.app.state.db).await.unwrap();
    let cal = c.get("/api/recurring/calendar").await;
    assert_eq!(cal[1]["seriesId"], -card.id);
    assert_eq!(cal[1]["creditCardPayment"], true);
    assert_eq!(num(&cal[1]["expectedAmount"]), "-120.50000000");

    let r = c
        .client
        .post(&format!("/api/recurring/{id}/ignore"))
        .send()
        .await;
    assert_eq!(r.json()["status"], "IGNORED");
    assert_eq!(c.get("/api/recurring?status=CONFIRMED").await, json!([]));
    assert_eq!(
        c.client
            .get("/api/recurring?status=NOPE")
            .send()
            .await
            .status,
        400
    );
    assert_eq!(
        c.client
            .delete(&format!("/api/recurring/{id}"))
            .send()
            .await
            .status,
        204
    );
    let r = c
        .client
        .post(&format!("/api/recurring/{id}/confirm"))
        .send()
        .await;
    assert_eq!(r.json()["detail"], "Recurring series not found");
    let r = c
        .client
        .post("/api/recurring")
        .json(&json!({"label": ""}))
        .send()
        .await;
    assert_eq!(
        r.json()["errors"],
        json!({"label": "must not be blank", "expectedAmount": "must not be null", "cadence": "must not be null"})
    );
}

#[tokio::test]
async fn detection_auto_confirms_a_fixed_monthly_series_and_never_resurrects_an_ignored_one() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
        c.tx(&checking, date, "-15.99", "SPOTIFY", None).await;
    }
    for (date, amount) in [
        ("2025-10-10", "-80"),
        ("2025-11-10", "-100"),
        ("2025-12-10", "-110"),
        ("2026-01-10", "-95"),
    ] {
        c.tx(&checking, date, amount, "EDF", None).await;
    }
    c.tx(&checking, "2026-01-02", "-3", "Once", None).await;
    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 2}));
    let list = c.get("/api/recurring").await;
    let spotify = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == "SPOTIFY")
        .unwrap();
    assert_eq!(
        (
            spotify["status"].clone(),
            spotify["autoConfirmed"].clone(),
            spotify["cadence"].clone()
        ),
        (json!("CONFIRMED"), json!(true), json!("MONTHLY"))
    );
    assert_eq!(spotify["nextDueDate"], "2026-02-05");
    assert_eq!(num(&spotify["confidence"]), "0.904");
    let edf = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["label"] == "EDF")
        .unwrap();
    assert_eq!(
        (edf["status"].clone(), edf["variable"].clone()),
        (json!("SUGGESTED"), json!(true))
    );

    let feed = c.get("/api/recurring/activity").await;
    assert_eq!(feed[0]["type"], "AUTO_CONFIRMED");
    let id = spotify["id"].as_i64().unwrap();
    let undone = c
        .client
        .post(&format!("/api/recurring/{id}/undo"))
        .send()
        .await
        .json();
    assert_eq!(
        (undone["status"].clone(), undone["autoConfirmed"].clone()),
        (json!("IGNORED"), json!(false))
    );
    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 1}));
    let linked: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM \"transaction\" WHERE recurring_series_id = $1",
    )
    .bind(id)
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(linked, 4);
}

#[tokio::test]
async fn detection_falls_back_to_description_without_merchant_label_or_counterparty() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;

    for (date, description) in [
        ("2025-09-05", "PRLV SEPA NAVIGO 05/09/2025 1001"),
        ("2025-10-05", "PRLV SEPA NAVIGO 05/10/2025 1002"),
        ("2025-11-05", "PRLV SEPA NAVIGO 05/11/2025 1003"),
        ("2025-12-05", "PRLV SEPA NAVIGO 05/12/2025 1004"),
    ] {
        let row = NewTransaction::new(checking.id, day(date), description, d("-86.40"));
        transactions::insert(&c.app.state.db, &row, epoch())
            .await
            .unwrap();
    }

    for (date, description) in [
        ("2025-10-12", "CB 12/10/2025 123456******7"),
        ("2025-11-12", "CB 12/11/2025 123456******7"),
        ("2025-12-12", "CB 12/12/2025 123456******7"),
    ] {
        let row = NewTransaction::new(checking.id, day(date), description, d("-12.00"));
        transactions::insert(&c.app.state.db, &row, epoch())
            .await
            .unwrap();
    }

    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 1}));

    let list = c.get("/api/recurring").await;
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let navigo = &rows[0];
    assert_eq!(navigo["label"], "Navigo");
    assert!(navigo.get("counterparty").is_none());
    assert_eq!(
        (
            navigo["status"].clone(),
            navigo["autoConfirmed"].clone(),
            navigo["cadence"].clone()
        ),
        (json!("CONFIRMED"), json!(true), json!("MONTHLY"))
    );
    assert_eq!(navigo["lastSeenDate"], "2025-12-05");
    assert_eq!(navigo["nextDueDate"], "2026-01-05");
    let id = navigo["id"].as_i64().unwrap();

    let linked: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM \"transaction\" WHERE recurring_series_id = $1",
    )
    .bind(id)
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(linked, 4);

    let mut enriched = NewTransaction::new(
        checking.id,
        day("2026-01-05"),
        "NAVIGO PASS JANVIER",
        d("-86.40"),
    );
    enriched.merchant_label = Some("Navigo".to_owned());
    transactions::insert(&c.app.state.db, &enriched, epoch())
        .await
        .unwrap();

    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 1}));
    let list = c.get("/api/recurring").await;
    let rows = list.as_array().unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["id"], id);
    assert_eq!(rows[0]["lastSeenDate"], "2026-01-05");
    assert_eq!(rows[0]["nextDueDate"], "2026-02-05");
    let linked: i64 = picsou::db::query_scalar(
        "SELECT COUNT(*) FROM \"transaction\" WHERE recurring_series_id = $1",
    )
    .bind(id)
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(linked, 5);

    let undone = c
        .client
        .post(&format!("/api/recurring/{id}/undo"))
        .send()
        .await
        .json();
    assert_eq!(
        (undone["status"].clone(), undone["autoConfirmed"].clone()),
        (json!("IGNORED"), json!(false))
    );
    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 0}));

    c.app.create_member("bob", "password-1234").await;
    let bob = c.app.login("bob", "password-1234").await;
    assert_eq!(bob.get("/api/recurring").send().await.json(), json!([]));
}

impl Ctx {
    /// Payments the bank describes without naming the payee apart, enriched as an import does.
    async fn described(&self, account: &Account, amount: &str, rows: &[(&str, &str)]) {
        for (date, description) in rows {
            let mut row = NewTransaction::new(account.id, day(date), *description, d(amount));
            row.merchant_label = Some(picsou::ledger::merchants::normalize(
                None,
                Some(description),
            ));
            transactions::insert(&self.app.state.db, &row, epoch())
                .await
                .unwrap();
        }
    }

    /// Runs the detection, then reads each series as (id, label, status), oldest first.
    async fn detected(&self) -> Vec<(i64, String, String)> {
        let r = self.client.post("/api/recurring/detect").send().await;
        assert_eq!(r.status, 200, "{}", r.text());
        let mut series: Vec<_> = self
            .get("/api/recurring")
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let text = |field: &str| s[field].as_str().unwrap().to_owned();
                (s["id"].as_i64().unwrap(), text("label"), text("status"))
            })
            .collect();
        series.sort();
        series
    }

    /// How many payments with this text are linked to the series.
    async fn linked(&self, series: i64, text: &str) -> i64 {
        picsou::db::query_scalar(
            "SELECT COUNT(*) FROM \"transaction\" WHERE recurring_series_id = $1 AND description LIKE $2",
        )
        .bind(series)
        .bind(format!("%{text}%"))
        .fetch_one(&self.app.state.db)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn detection_sees_through_a_reference_that_changes_every_month() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    c.described(
        &checking,
        "2000",
        &[
            ("2025-10-27", "VIR SEPA ACME PAYROLL OFFICE REMUNERATION DU 10/2025. SERVICE : 123 GESTION : 456-789 1A0000000 PAYES 2025-10-27-00000001 Réf ABCD98Y600000001XYZ"),
            ("2025-11-27", "VIR SEPA ACME PAYROLL OFFICE REMUNERATION DU 11/2025. SERVICE : 123 GESTION : 456-789 1A0000000 PAYES 2025-11-27-00000002 Réf ABCD98Y600000002XYZ"),
            ("2025-12-27", "VIR SEPA ACME PAYROLL OFFICE REMUNERATION DU 12/2025. SERVICE : 123 GESTION : 456-789 1A0000000 PAYES 2025-12-27-00000003 Réf ABCD98Y600000003XYZ"),
        ],
    )
    .await;
    c.described(
        &checking,
        "-30",
        &[
            ("2025-10-05", "PRLV SEPA EXAMPLE TELECOM 04xxxxx000 FR26100000000001 RUM ABCD0O4GOM000"),
            ("2025-11-05", "PRLV SEPA EXAMPLE TELECOM EXAMPLE TELE 04xxxxx000 FR26110000000002 RUM ABCD0O4GOM000"),
            ("2025-12-05", "PRLV SEPA EXAMPLE TELECOM 04xxxxx000 FR26120000000003 RUM ABCD0O4GOM000"),
        ],
    )
    .await;
    c.described(
        &checking,
        "-10",
        &[
            ("2025-10-08", "PRLV SEPA EXAMPLE MOBILE SA Votre abonnement mobile: 06XXXXX000 (fac ture: 5318000001) 4926245FBM001SDT RUM EPCB000000000000000"),
            ("2025-11-08", "PRLV SEPA EXAMPLE MOBILE SA Votre abonnement mobile: 06XXXXX000 (fac ture: 5318000002) 4926245FBM002SDT RUM EPCB000000000000000"),
            ("2025-12-08", "PRLV SEPA EXAMPLE MOBILE SA Votre abonnement mobile: 06XXXXX000 (fac ture: 5318000003) 4926245FBM003SDT RUM EPCB000000000000000"),
        ],
    )
    .await;
    c.described(
        &checking,
        "-50",
        &[
            ("2025-10-12", "VIR SEPA shared account example bank Echeance pret assurance Réf : SCT406180000000000000000001"),
            ("2025-11-12", "VIR SEPA shared account example bank Echeance pret assurance Réf : SCT406180000000000000000002"),
            ("2025-12-12", "VIR SEPA shared account example bank Echeance pret assurance Réf : SCT406180000000000000000003"),
        ],
    )
    .await;

    let mut labels: Vec<String> = c.detected().await.into_iter().map(|s| s.1).collect();
    labels.sort();
    assert_eq!(
        labels,
        [
            "Acme Payroll Office Remuneration Du",
            "Example Mobile Sa Votre Abonnement Mobile",
            "Example Telecom",
            "Shared Account Example Bank Echeance Pret Assurance",
        ]
    );
}

/// Two contracts with one payee share its name, and only their references tell them apart.
#[tokio::test]
async fn contracts_with_one_payee_stay_apart_and_never_share_a_series() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for (day, contract) in [("05", "A100"), ("20", "B200")] {
        let text = format!("PRLV SEPA EXAMPLE ENERGY RUM {contract}");
        let dates = ["2025-10", "2025-11", "2025-12"].map(|month| format!("{month}-{day}"));
        let rows = dates.each_ref().map(|date| (date.as_str(), text.as_str()));
        c.described(&checking, "-40", &rows).await;
    }
    let series = c.detected().await;
    let labels: Vec<&str> = series.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(
        labels,
        ["Example Energy Rum A100", "Example Energy Rum B200"]
    );

    // Both contracts point at one series that bears neither name: one continues it, not both.
    let (kept, dropped) = (series[0].0, series[1].0);
    for sql in [
        "UPDATE \"transaction\" SET recurring_series_id = $1",
        "UPDATE recurring_series SET label = 'Energy' WHERE id = $1",
    ] {
        picsou::db::query(sql)
            .bind(kept)
            .execute(&c.app.state.db)
            .await
            .unwrap();
    }
    let r = c.client.delete(&format!("/api/recurring/{dropped}"));
    assert_eq!(r.send().await.status, 204);
    let series = c.detected().await;
    let labels: Vec<&str> = series.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(labels, ["Energy", "Example Energy Rum B200"]);
    assert_eq!(series[0].0, kept);
}

/// One contract ends and another starts with the same payee, and money goes both ways with a friend:
/// neither is one series.
#[tokio::test]
async fn successive_contracts_and_two_way_transfers_are_not_joined() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let streaming = "PRLV SEPA EXAMPLE PAY 10234567 STREAMING";
    let music = "PRLV SEPA EXAMPLE PAY 10234567 MUSIC";
    let first = ["2025-08-05", "2025-09-05", "2025-10-05"].map(|date| (date, streaming));
    let second = ["2025-11-05", "2025-12-05", "2026-01-05"].map(|date| (date, music));
    c.described(&checking, "-12.99", &first).await;
    c.described(&checking, "-11.99", &second).await;
    for (date, amount, reference) in [
        ("2025-12-01", "500", "AB123"),
        ("2025-12-15", "-500", "AB124"),
        ("2025-12-29", "500", "AB125"),
    ] {
        let text = format!("VIR SEPA JANE EXAMPLE Réf {reference}");
        c.described(&checking, amount, &[(date, text.as_str())])
            .await;
    }
    // One reference carries both directions.
    for (date, amount, reference) in [
        ("2025-10-10", "-500", "A100"),
        ("2025-11-10", "500", "A100"),
        ("2025-12-10", "500", "B200"),
    ] {
        let text = format!("VIR SEPA SAM EXAMPLE RUM {reference}");
        c.described(&checking, amount, &[(date, text.as_str())])
            .await;
    }
    let labels: Vec<String> = c.detected().await.into_iter().map(|s| s.1).collect();
    assert_eq!(labels, ["Example Pay Streaming", "Example Pay Music"]);
}

/// A contract that ends still has a payment or two in the window while the next one goes on.
#[tokio::test]
async fn an_ignored_contract_stays_ignored_while_the_previous_one_leaves_the_window() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let streaming = "PRLV SEPA EXAMPLE PAY 10234567 STREAMING";
    let music = "PRLV SEPA EXAMPLE PAY 10234567 MUSIC";
    let first = ["2025-08-05", "2025-09-05", "2025-10-05"].map(|date| (date, streaming));
    c.described(&checking, "-12.99", &first).await;
    c.described(&checking, "-11.99", &[("2025-11-05", music)])
        .await;
    assert_eq!(c.detected().await.len(), 1);
    let rest = ["2025-12-05", "2026-01-05"].map(|date| (date, music));
    c.described(&checking, "-11.99", &rest).await;
    let series = c.detected().await;
    let (streaming_series, music_series) = (series[0].0, series[1].0);
    let r = c
        .client
        .post(&format!("/api/recurring/{music_series}/ignore"));
    assert_eq!(r.send().await.status, 200);
    let before = c.detected().await;

    picsou::db::query("DELETE FROM \"transaction\" WHERE date = '2025-08-05'")
        .execute(&c.app.state.db)
        .await
        .unwrap();
    assert_eq!(c.detected().await, before);
    assert_eq!(c.linked(streaming_series, "STREAMING").await, 2);
    assert_eq!(c.linked(music_series, "MUSIC").await, 3);
    let confirmed = &c.get("/api/recurring?status=CONFIRMED").await[0];
    assert_eq!(confirmed["lastSeenDate"], "2025-10-05");
}

/// Both directions have one name, and only one series can bear it: the one already there, else the
/// one regular alone, else the income.
#[tokio::test]
async fn monthly_transfers_both_ways_with_one_person_keep_one_direction() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let monthly = async |name: &str, amount: &str, dates: [&str; 3]| {
        for date in dates {
            let text = format!("VIR SEPA {name} Réf AB{}", date.replace('-', ""));
            c.described(&checking, amount, &[(date, text.as_str())])
                .await;
        }
    };
    let (tenth, first) = (
        ["2025-10-10", "2025-11-10", "2025-12-10"],
        ["2025-11-01", "2025-12-01", "2026-01-01"],
    );
    monthly("JANE EXAMPLE", "-200", tenth).await;
    monthly("KIM EXAMPLE", "-200", tenth).await;
    assert_eq!(c.detected().await.len(), 2);
    // This income has no reference, so it is regular alone.
    let income = first.map(|date| (date, "VIR SEPA KIM EXAMPLE"));
    c.described(&checking, "500", &income).await;
    // Both are new: the one regular alone comes before the income.
    let expense = tenth.map(|date| (date, "VIR SEPA LEE EXAMPLE"));
    c.described(&checking, "-200", &expense).await;
    monthly("LEE EXAMPLE", "500", first).await;
    monthly("JANE EXAMPLE", "500", first).await;
    monthly("JOHN SAMPLE", "-200", tenth).await;
    monthly("JOHN SAMPLE", "500", first).await;
    let labels: Vec<String> = c.detected().await.into_iter().map(|s| s.1).collect();
    assert_eq!(
        labels,
        ["Jane Example", "Kim Example", "Lee Example", "John Sample"]
    );
    let mut amounts: Vec<(String, String)> = c
        .get("/api/recurring")
        .await
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["label"].to_string(), num(&s["expectedAmount"])))
        .collect();
    amounts.sort();
    assert_eq!(
        amounts.iter().map(|a| a.1.as_str()).collect::<Vec<_>>(),
        ["-200.00", "500.00", "-200.00", "-200.00"]
    );
}

/// The label a group gets may change: the series the member renamed or ignored must stay the one.
#[tokio::test]
async fn a_renamed_or_ignored_series_is_continued_when_the_reference_starts_to_change() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let monthly = async |payee: &str, amount: &str, months: &[(&str, &str)]| {
        for (date, reference) in months {
            let text = format!("PRLV SEPA {payee} RUM {reference}");
            c.described(&checking, amount, &[(*date, text.as_str())])
                .await;
        }
    };
    let same = [
        ("2025-08-05", "A100"),
        ("2025-09-05", "A100"),
        ("2025-10-05", "A100"),
    ];
    monthly("EXAMPLE GYM", "-30", &same).await;
    monthly("EXAMPLE PRESS", "-9", &same).await;
    let before = c.detected().await;
    let labels: Vec<&str> = before.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(labels, ["Example Gym Rum A100", "Example Press Rum A100"]);
    let (gym, press) = (before[0].0, before[1].0);
    let renamed = json!({"label": "Sport", "expectedAmount": -30, "cadence": "MONTHLY", "nextDueDate": "2025-11-05"});
    let r = c.client.put(&format!("/api/recurring/{gym}"));
    assert_eq!(r.json(&renamed).send().await.status, 200);
    let r = c.client.post(&format!("/api/recurring/{press}/ignore"));
    assert_eq!(r.send().await.status, 200);
    // Ignored long ago, it was linked only to payments that are now too old to be read.
    picsou::db::query(
        "UPDATE \"transaction\" SET recurring_series_id = NULL WHERE recurring_series_id = $1",
    )
    .bind(press)
    .execute(&c.app.state.db)
    .await
    .unwrap();

    let changing = [("2025-11-05", "B200"), ("2025-12-05", "C300")];
    monthly("EXAMPLE GYM", "-30", &changing).await;
    monthly("EXAMPLE PRESS", "-9", &changing).await;
    let expected = [
        (gym, "Sport".to_owned(), "CONFIRMED".to_owned()),
        (
            press,
            "Example Press Rum A100".to_owned(),
            "IGNORED".to_owned(),
        ),
    ];
    assert_eq!(c.detected().await, expected);
    let sport = c.get("/api/recurring?status=CONFIRMED").await;
    assert_eq!(sport[0]["lastSeenDate"], "2025-12-05");

    // It keeps the new ones, to be known by them later.
    assert_eq!(c.linked(press, "EXAMPLE PRESS").await, 5);

    // Another payee bears the name the member gave: the series stays with its own payments.
    let other = [
        ("2025-10-20", "D100"),
        ("2025-11-20", "E200"),
        ("2025-12-20", "F300"),
    ];
    monthly("SPORT", "-80", &other).await;
    assert_eq!(c.detected().await, expected);
    assert_eq!(c.linked(gym, "EXAMPLE GYM").await, 5);
    assert_eq!(c.linked(gym, "SEPA SPORT").await, 0);
}

/// The member named a payment made through a wallet after the shop, then pays the shop directly.
#[tokio::test]
async fn a_series_that_ended_leaves_its_label_to_the_payee_who_bears_it() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let wallet =
        ["2025-07-05", "2025-08-05", "2025-09-05"].map(|date| (date, "PRLV SEPA EXAMPLE WALLET"));
    c.described(&checking, "-10", &wallet).await;
    let id = c.detected().await[0].0;
    let renamed = json!({"label": "Example Music", "expectedAmount": -10, "cadence": "MONTHLY", "nextDueDate": "2025-10-05"});
    let r = c.client.put(&format!("/api/recurring/{id}")).json(&renamed);
    assert_eq!(r.send().await.status, 200);

    let direct =
        ["2025-10-20", "2025-11-20", "2025-12-20"].map(|date| (date, "PRLV SEPA EXAMPLE MUSIC"));
    c.described(&checking, "-10", &direct).await;
    let series = c.detected().await;
    let labels: Vec<&str> = series.iter().map(|s| s.1.as_str()).collect();
    assert_eq!(labels, ["Example Music", "Example Wallet"]);
    assert_eq!(c.linked(id, "EXAMPLE MUSIC").await, 3);
    assert_eq!(c.detected().await, series, "a second run changes nothing");
}

impl Ctx {
    /// Payments whose reference changes every time, and from one account to the other.
    async fn changing(&self, account: &Account, amount: &str, payee: &str, dates: &[&str]) {
        for (i, date) in dates.iter().enumerate() {
            let text = format!("VIR SEPA {payee} Réf AB{}00{i}", account.id);
            self.described(account, amount, &[(date, text.as_str())])
                .await;
        }
    }

    async fn typed(
        &self,
        label: &str,
        counterparty: Option<&str>,
        amount: i64,
        due: impl Into<Option<&str>>,
    ) {
        let due = due.into();
        let typed = json!({"label": label, "counterparty": counterparty, "expectedAmount": amount, "cadence": "MONTHLY", "nextDueDate": due});
        let r = self.client.post("/api/recurring").json(&typed).send().await;
        assert_eq!(r.status, 201, "{}", r.text());
    }

    /// What the next 30 days count, by label.
    async fn dues(&self) -> Vec<(String, String)> {
        let calendar = self.get("/api/recurring/calendar?horizonDays=30").await;
        let mut dues: Vec<_> = calendar
            .as_array()
            .unwrap()
            .iter()
            .map(|o| {
                let label = o["label"].as_str().unwrap().to_owned();
                (label, num(&o["expectedAmount"]))
            })
            .collect();
        dues.sort();
        dues
    }
}

fn due(label: &str, amount: &str) -> (String, String) {
    (label.to_owned(), amount.to_owned())
}

/// A first import is detected before its transfers are categorised, so the other leg is enough; an
/// account outside Picsou has none, so the category is.
#[tokio::test]
async fn a_transfer_between_own_accounts_is_not_joined_into_an_income() {
    let dates = ["2025-11-02", "2025-12-02", "2026-01-02"];
    for (sent, received) in [(Some(false), false), (Some(true), false), (None, true)] {
        let c = ctx().await;
        let checking = c.account("Checking", AccountType::Checking).await;
        let savings = c.account("Savings", AccountType::Savings).await;
        let own = c.category("Own accounts", "TRANSFER", None).await;
        if sent.is_some() {
            c.changing(&checking, "-300", "JANE EXAMPLE", &dates).await;
        }
        c.changing(&savings, "300", "JANE EXAMPLE", &dates).await;
        for (account, filed) in [(&checking, sent == Some(true)), (&savings, received)] {
            if filed {
                picsou::db::query(
                    "UPDATE \"transaction\" SET category_id = $1 WHERE account_id = $2",
                )
                .bind(own)
                .bind(account.id)
                .execute(&c.app.state.db)
                .await
                .unwrap();
            }
        }
        assert_eq!(c.detected().await, [], "{sent:?} {received}");
    }
}

/// The account the money used to leave is gone, so only the last transfers show their other leg.
#[tokio::test]
async fn a_transfer_older_than_the_other_account_is_not_an_income() {
    let c = ctx().await;
    let checking = c.account("New bank", AccountType::Checking).await;
    let savings = c.account("Savings", AccountType::Savings).await;
    let dates = [
        "2025-08-02",
        "2025-09-02",
        "2025-10-02",
        "2025-11-02",
        "2025-12-02",
        "2026-01-02",
    ];
    c.changing(&savings, "300", "JANE EXAMPLE", &dates).await;
    c.changing(&checking, "-300", "JANE EXAMPLE", &dates[4..])
        .await;
    assert_eq!(c.detected().await, []);
}

/// Neither the loan's side of a repayment nor a transfer of the same amount makes a bill a transfer.
#[tokio::test]
async fn a_bill_is_not_a_transfer_because_of_an_equal_amount_elsewhere() {
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    let loan = c.account("Loan", AccountType::Loan).await;
    let savings = c.account("Savings", AccountType::Savings).await;
    let own = c.category("Own accounts", "TRANSFER", None).await;
    let dates = ["2025-11-02", "2025-12-02", "2026-01-02"];
    c.changing(&checking, "-900", "EXAMPLE LENDER", &dates)
        .await;
    c.changing(&checking, "-50", "EXAMPLE POWER", &dates).await;
    for (i, date) in dates.into_iter().enumerate() {
        c.tx(&loan, date, "900", &format!("Repayment {i}"), None)
            .await;
        c.tx(&savings, date, "50", &format!("Saved {i}"), Some(own))
            .await;
    }
    let labels: Vec<String> = c.detected().await.into_iter().map(|s| s.1).collect();
    assert!(labels.contains(&"Example Lender".to_owned()), "{labels:?}");
    assert!(labels.contains(&"Example Power".to_owned()), "{labels:?}");
}

/// The typed series counts until the member chooses; one that differs, or ended, holds nothing back.
#[tokio::test]
async fn a_payment_that_looks_like_a_typed_series_is_only_suggested() {
    for (counterparty, amount, next, status) in [
        (None, 2000, Some("2025-11-28"), "SUGGESTED"),
        (None, 2000, None, "SUGGESTED"),
        (Some("Acmé"), 2000, Some("2026-01-27"), "SUGGESTED"),
        (
            Some("Other Employer"),
            2000,
            Some("2026-01-27"),
            "CONFIRMED",
        ),
        (None, 300, Some("2026-01-27"), "CONFIRMED"),
        (None, -2000, Some("2026-01-27"), "CONFIRMED"),
        (None, 2000, Some("2026-01-10"), "CONFIRMED"),
        (None, 2000, Some("2024-06-27"), "CONFIRMED"),
    ] {
        let c = ctx().await;
        let checking = c.account("Checking", AccountType::Checking).await;
        c.typed("Salaire", counterparty, amount, next).await;
        let dates = ["2025-10-27", "2025-11-27", "2025-12-27"];
        c.changing(&checking, "2010", "ACME PAYROLL", &dates).await;
        for _ in 0..2 {
            let series = c.detected().await;
            let found: Vec<_> = series
                .iter()
                .map(|s| (s.1.as_str(), s.2.as_str()))
                .collect();
            assert_eq!(
                found,
                [("Salaire", "CONFIRMED"), ("Acme Payroll", status)],
                "{counterparty:?} {amount} {next:?}"
            );
        }
        let counted = c.dues().await.iter().any(|d| d.0 == "Acme Payroll");
        assert_eq!(counted, status == "CONFIRMED");
    }
}

#[tokio::test]
async fn series_typed_by_hand_keep_their_amounts_and_hold_back_one_payment_each() {
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    c.typed("Internet", None, -30, "2026-02-05").await;
    c.typed("Mobile", None, -29, "2026-02-05").await;
    let dates = ["2025-11-05", "2025-12-05", "2026-01-05"];
    c.changing(&checking, "-29", "EXAMPLE MOBILE", &dates).await;
    c.changing(&checking, "-30", "EXAMPLE FIBRE", &dates).await;
    c.detected().await;
    let typed = [due("Internet", "-30.00"), due("Mobile", "-29.00")];
    assert_eq!(c.dues().await, typed);

    c.changing(&checking, "-30", "EXAMPLE GYM", &dates).await;
    c.detected().await;
    let dues = c.dues().await;
    assert_eq!(dues[0], due("Example Gym", "-30.00"));
    assert_eq!(dues[1..], typed);

    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    c.typed("Music", None, -11, "2026-02-05").await;
    c.typed("Streaming", Some("EXAMPLE VIDEO"), -11, "2026-02-05")
        .await;
    c.changing(&checking, "-11", "EXAMPLE VIDEO", &dates).await;
    c.changing(&checking, "-11", "EXAMPLE MUSIC", &dates).await;
    c.detected().await;
    let typed = [due("Music", "-11.00"), due("Streaming", "-11.00")];
    assert_eq!(c.dues().await, typed);
}

/// A salary paid a few days early before a holiday is still the one the member typed, whether they
/// typed its usual day before or the last one after.
#[tokio::test]
async fn one_early_payment_does_not_count_a_typed_salary_twice() {
    let usual = ["2025-09-27", "2025-10-27", "2025-11-27"];
    for typed_first in [true, false] {
        let c = ctx().await;
        let checking = c.account("Checking", AccountType::Checking).await;
        if typed_first {
            c.typed("Salaire", None, 2000, "2026-01-27").await;
        }
        c.changing(&checking, "2000", "ACME PAYROLL", &usual).await;
        if typed_first {
            c.detected().await;
        }
        c.described(
            &checking,
            "2000",
            &[("2025-12-23", "VIR SEPA ACME PAYROLL Réf CD004")],
        )
        .await;
        if !typed_first {
            c.typed("Salaire", None, 2000, "2026-01-23").await;
        }
        c.detected().await;
        assert_eq!(c.dues().await, [due("Salaire", "2000.00")], "{typed_first}");
    }
}

/// "Internet" is the fibre, typed because its reference changes: it was never detected. The member may
/// have ignored the suggestion for that reason. The gym is another bill, even closer in price.
#[tokio::test]
async fn a_typed_series_holds_back_the_payment_it_was_typed_for() {
    let dates = ["2025-11-05", "2025-12-05", "2026-01-05"];
    for (fibre, detected_first, ignored) in [
        ("-30", false, false),
        ("-29.99", true, false),
        ("-29.99", true, true),
    ] {
        let c = ctx().await;
        let checking = c.account("Checking", AccountType::Checking).await;
        c.typed("Internet", None, -30, "2026-02-05").await;
        c.changing(&checking, fibre, "EXAMPLE FIBRE", &dates).await;
        if detected_first {
            let (id, label, status) = c.detected().await.pop().unwrap();
            assert_eq!((&*label, &*status), ("Example Fibre", "SUGGESTED"));
            if ignored {
                let r = c.client.post(&format!("/api/recurring/{id}/ignore"));
                assert_eq!(r.send().await.status, 200);
            }
        }
        for date in dates {
            c.tx(&checking, date, "-30", "EXAMPLE GYM", None).await;
        }
        c.detected().await;
        let both = [due("EXAMPLE GYM", "-30.00"), due("Internet", "-30.00")];
        assert_eq!(c.dues().await, both, "{fibre} {detected_first} {ignored}");
    }
}

/// The video was ignored before "Music" was typed, so "Music" was never about it.
#[tokio::test]
async fn a_payment_ignored_before_a_series_was_typed_does_not_take_it() {
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    let dates = ["2025-11-05", "2025-12-05", "2026-01-05"];
    for date in dates {
        c.tx(&checking, date, "-10", "EXAMPLE VIDEO", None).await;
    }
    let (id, ..) = c.detected().await.pop().unwrap();
    let r = c.client.post(&format!("/api/recurring/{id}/ignore"));
    assert_eq!(r.send().await.status, 200);

    c.typed("Music", None, -10, "2026-02-05").await;
    c.changing(&checking, "-10", "EXAMPLE TUNES", &dates).await;
    c.detected().await;
    assert_eq!(c.dues().await, [due("Music", "-10.00")]);
}

/// Paid to someone until 2024, received from them since.
#[tokio::test]
async fn a_series_that_ended_leaves_its_label_to_the_other_direction() {
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    for date in ["2024-08-15", "2024-09-15", "2024-10-15"] {
        c.tx(&checking, date, "-50", "JANE EXAMPLE", None).await;
    }
    let found = picsou::budget::detection::detect(&c.app.state, c.member, day("2024-11-01")).await;
    assert_eq!(found.unwrap(), 1);
    for date in ["2025-11-10", "2025-12-10", "2026-01-10"] {
        c.tx(&checking, date, "50", "JANE EXAMPLE", None).await;
    }
    c.detected().await;
    assert_eq!(c.dues().await, [due("JANE EXAMPLE", "50.00")]);
}

/// Three equal payments confirm themselves, whatever the first one was under an older reference.
#[tokio::test]
async fn a_smaller_first_payment_does_not_delay_a_fixed_contract() {
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    let first = "PRLV SEPA EXAMPLE POWER RUM A100";
    c.described(&checking, "-24", &[("2025-10-05", first)])
        .await;
    let text = "PRLV SEPA EXAMPLE POWER RUM B200";
    let rows = ["2025-11-05", "2025-12-05", "2026-01-05"].map(|date| (date, text));
    c.described(&checking, "-30", &rows).await;
    c.detected().await;
    let expected = [due("Example Power Rum B200", "-30.00")];
    assert_eq!(c.dues().await, expected);
}

/// The form opens on "expense": the same name and a near amount say it is a salary, another amount
/// does not.
#[tokio::test]
async fn a_typed_sign_is_put_right_only_by_payments_of_a_near_amount() {
    for (received, expected) in [
        ("2000", "2000.00"),
        ("2150", "2150.00"),
        ("500", "-2000.00"),
    ] {
        let c = ctx().await;
        let checking = c.account("Checking", AccountType::Checking).await;
        c.typed("Acme Payroll", None, -2000, "2026-01-27").await;
        let dates = ["2025-10-27", "2025-11-27", "2025-12-27"];
        c.changing(&checking, received, "ACME PAYROLL", &dates)
            .await;
        c.detected().await;
        assert_eq!(c.dues().await, [due("Acme Payroll", expected)]);
    }

    // The due date of a typed series never moves, so an old one has not ended for all that.
    let c = ctx().await;
    let checking = c.account("Checking", AccountType::Checking).await;
    c.typed("Jane Example", None, -200, "2025-10-05").await;
    let dates = ["2025-11-05", "2025-12-05", "2026-01-05"];
    c.changing(&checking, "500", "JANE EXAMPLE", &dates).await;
    c.detected().await;
    let series = c.get("/api/recurring").await;
    assert_eq!(num(&series[0]["expectedAmount"]), "-200.00", "{series}");
}

/// Two connections to one bank import the same salary under two labels; one copy leaves the budget.
#[tokio::test]
async fn a_series_seen_only_in_an_uncounted_copy_leaves_the_recurring_totals() {
    let c = ctx().await;
    let copy = c.account("Copy", AccountType::Checking).await;
    let kept = c.account("Kept", AccountType::Checking).await;
    for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
        c.tx(&copy, date, "3000", "ACME", None).await;
        c.tx(&copy, date, "-30", "GYM", None).await;
        c.tx(&kept, date, "3000", "ACME SALARY", None).await;
    }
    let manual = c
        .client
        .post("/api/recurring")
        .json(&json!({"label": "Rent", "expectedAmount": -700, "cadence": "MONTHLY", "nextDueDate": "2026-02-01"}))
        .send()
        .await;
    assert_eq!(manual.status, 201, "{}", manual.text());
    let rent = manual.json()["id"].as_i64().unwrap();
    let r = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(r, json!({"detected": 3}));

    let labels = async |path: &str| -> Vec<String> {
        let mut labels: Vec<String> = c
            .get(path)
            .await
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["label"].as_str().unwrap().to_owned())
            .collect();
        labels.sort();
        labels
    };
    let set = async |sql: &str| {
        picsou::db::query(sql)
            .bind(copy.id)
            .execute(&c.app.state.db)
            .await
            .unwrap();
    };

    for (out, back) in [
        (
            "UPDATE account SET hidden = true WHERE id = $1",
            "UPDATE account SET hidden = false WHERE id = $1",
        ),
        (
            "UPDATE account SET deleted_at = '2026-01-10 00:00:00' WHERE id = $1",
            "UPDATE account SET deleted_at = NULL WHERE id = $1",
        ),
        (
            "UPDATE \"transaction\" SET budget_neutral = true WHERE account_id = $1",
            "UPDATE \"transaction\" SET budget_neutral = false WHERE account_id = $1",
        ),
    ] {
        set(out).await;
        for path in ["/api/recurring", "/api/recurring/calendar?horizonDays=30"] {
            assert_eq!(
                labels(path).await,
                ["ACME SALARY", "Rent"],
                "{path} after {out}"
            );
        }
        assert_eq!(labels("/api/recurring/activity").await, ["ACME SALARY"]);
        set(back).await;
        assert_eq!(
            labels("/api/recurring").await,
            ["ACME", "ACME SALARY", "GYM", "Rent"],
            "{back}"
        );
    }

    // The label of a series left out is free again, even ignored, for a new series and for a renamed one.
    set(
        "UPDATE recurring_series SET status = 'IGNORED' WHERE id IN \
         (SELECT recurring_series_id FROM \"transaction\" WHERE account_id = $1)",
    )
    .await;
    set("UPDATE account SET hidden = true WHERE id = $1").await;
    let typed = |label: &str| json!({"label": label, "expectedAmount": 10, "cadence": "MONTHLY", "nextDueDate": "2026-02-01"});
    let added = c.client.post("/api/recurring").json(&typed("Acme"));
    assert_eq!(added.send().await.status, 201);
    let renamed = c
        .client
        .put(&format!("/api/recurring/{rent}"))
        .json(&typed("Gym"));
    assert_eq!(renamed.send().await.status, 200);
    assert_eq!(
        labels("/api/recurring").await,
        ["ACME SALARY", "Acme", "Gym"]
    );
}

impl Ctx {
    async fn detect(&self) -> Value {
        let r = self.client.post("/api/recurring/detect").send().await;
        assert_eq!(r.status, 200, "{}", r.text());
        r.json()
    }

    async fn assert_recurring(&self, expected: &[&str]) {
        for path in ["/api/recurring", "/api/recurring/calendar?horizonDays=30"] {
            let list = self.get(path).await;
            let mut labels: Vec<&str> = list
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["label"].as_str().unwrap())
                .collect();
            labels.sort_unstable();
            assert_eq!(labels, expected, "{path}");
        }
    }

    async fn hide(&self, account: &Account) {
        let path = format!("/api/accounts/{}/visibility", account.id);
        let r = self.client.put(&path).json(&json!({"hidden": true}));
        assert_eq!(r.send().await.status, 200);
    }

    /// Two connections import the same payments under the same labels; returns the older copy.
    async fn same_label_copies(&self) -> Account {
        let dates = ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"];
        let old = self.account("Old link", AccountType::Checking).await;
        let new = self.account("New link", AccountType::Checking).await;
        for copy in [&old, &new] {
            for date in dates {
                self.tx(copy, date, "3000", "ACME", None).await;
                self.tx(copy, date, "-30", "GYM", None).await;
            }
            if copy.id == old.id {
                assert_eq!(self.detect().await, json!({"detected": 2}));
            }
        }
        old
    }
}

#[tokio::test]
async fn hiding_or_deleting_the_older_copy_keeps_what_the_visible_copy_still_pays() {
    for detected_since in [true, false] {
        for deleted in [true, false] {
            let c = ctx().await;
            let old = c.same_label_copies().await;
            if detected_since {
                assert_eq!(c.detect().await, json!({"detected": 0}));
            }
            if deleted {
                let r = c.client.delete(&format!("/api/accounts/{}", old.id));
                assert_eq!(r.send().await.status, 204);
            } else {
                c.hide(&old).await;
            }
            c.assert_recurring(&["ACME", "GYM"]).await;
        }
    }
}

/// While both copies are visible no series can be found; the one left forms it on its own.
#[tokio::test]
async fn hiding_or_deleting_a_copy_before_any_detection_finds_the_series_of_the_other() {
    for deleted in [true, false] {
        let c = ctx().await;
        let old = c.account("Old link", AccountType::Checking).await;
        let new = c.account("New link", AccountType::Checking).await;
        for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
            for copy in [&old, &new] {
                c.tx(copy, date, "-30", "GYM", None).await;
            }
        }
        assert_eq!(c.detect().await, json!({"detected": 0}));
        if deleted {
            let r = c.client.delete(&format!("/api/accounts/{}", old.id));
            assert_eq!(r.send().await.status, 204);
        } else {
            c.hide(&old).await;
        }
        c.assert_recurring(&["GYM"]).await;
    }
}

/// The newer copy holds too few payments to form the series again on its own.
#[tokio::test]
async fn a_quarterly_payment_survives_hiding_the_older_copy() {
    for detected_since in [true, false] {
        let c = ctx().await;
        let old = c.account("Old link", AccountType::Checking).await;
        for date in ["2025-04-20", "2025-07-20", "2025-10-20"] {
            c.tx(&old, date, "-90", "WATER", None).await;
        }
        assert_eq!(c.detect().await, json!({"detected": 1}));
        let new = c.account("New link", AccountType::Checking).await;
        c.tx(&new, "2025-10-22", "-90", "WATER", None).await;
        // Other payments under that name are no copies: another amount, another day.
        let other = c.account("Other", AccountType::Checking).await;
        c.tx(&other, "2025-10-20", "-15", "WATER", None).await;
        c.tx(&other, "2025-11-20", "-90", "WATER", None).await;
        if detected_since {
            assert_eq!(c.detect().await, json!({"detected": 0}));
        }
        c.hide(&old).await;
        c.assert_recurring(&["WATER"]).await;
        c.hide(&new).await;
        c.assert_recurring(&[]).await;
    }
}

/// Each payment has its own reference, so its copy is found by the payee.
#[tokio::test]
async fn a_payment_whose_reference_changes_survives_hiding_or_deleting_the_older_copy() {
    for deleted in [false, true] {
        let c = ctx().await;
        let old = c.account("Old link", AccountType::Checking).await;
        let dates = ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"];
        c.changing(&old, "3000", "ACME", &dates).await;
        assert_eq!(c.detect().await, json!({"detected": 1}));
        let new = c.account("New link", AccountType::Checking).await;
        c.changing(&new, "3000", "ACME", &["2025-12-06", "2026-01-05"])
            .await;
        // Same amount and day, but another payee.
        c.changing(&new, "3000", "OTHER", &["2026-01-05"]).await;
        if deleted {
            let r = c.client.delete(&format!("/api/accounts/{}", old.id));
            assert_eq!(r.send().await.status, 204);
        } else {
            c.hide(&old).await;
        }
        c.assert_recurring(&["Acme"]).await;
        let series = c.get("/api/recurring").await[0]["id"].as_i64().unwrap();
        assert_eq!(c.linked(series, "ACME").await, 6);
        assert_eq!(c.linked(series, "OTHER").await, 0);
    }
}

/// Two contracts with one payee, at the same price and on the same day: the reference tells whose
/// copy is whose, and a third one is nobody's.
#[tokio::test]
async fn copies_of_two_contracts_with_one_payee_keep_to_their_own_series() {
    let c = ctx().await;
    let old = c.account("Old link", AccountType::Checking).await;
    let new = c.account("New link", AccountType::Checking).await;
    let lines = [
        "PRLV SEPA TELECOM RUM AB1001",
        "PRLV SEPA TELECOM RUM AB2002",
    ];
    for line in lines {
        let rows = ["2025-10-05", "2025-11-05", "2025-12-05"].map(|date| (date, line));
        c.described(&old, "-20", &rows).await;
    }
    assert_eq!(c.detect().await, json!({"detected": 2}));
    for line in lines {
        c.described(&new, "-20", &[("2025-12-05", line)]).await;
    }
    c.described(
        &new,
        "-20",
        &[("2025-12-05", "PRLV SEPA TELECOM RUM AB3003")],
    )
    .await;
    c.hide(&old).await;
    let series = c.get("/api/recurring").await;
    let ids: Vec<i64> = series
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids.len(), 2);
    for id in ids {
        let first = c.linked(id, "AB1001").await;
        let second = c.linked(id, "AB2002").await;
        assert_eq!(c.linked(id, "AB3003").await, 0);
        assert_eq!((first.min(second), first.max(second)), (0, 4));
    }
}

#[tokio::test]
async fn recurring_label_matching_is_unicode_case_insensitive() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;

    // Create a confirmed series with an uppercase accented initial.
    let created = c
        .client
        .post("/api/recurring")
        .json(&json!({"label": "Élodie", "expectedAmount": -25.00, "cadence": "MONTHLY", "nextDueDate": "2026-02-05"}))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    let series_id = created.json()["id"].as_i64().unwrap();

    // Direct lookup with lowercase accented equivalent must find the exact same row on both PG and SQLite.
    let by_label = picsou::budget::recurring::lock_by_label(&c.app.state.db, c.member)
        .await
        .unwrap();
    let found = by_label.get(&picsou::budget::recurring::label_key("élodie"));
    assert_eq!(found.map(|s| s.id), Some(series_id));

    // Detection on transactions with lowercase accented label updates the existing series instead of duplicating it.
    for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
        c.tx(&checking, date, "-25.00", "élodie", None).await;
    }
    let detected = c.client.post("/api/recurring/detect").send().await.json();
    assert_eq!(detected, json!({"detected": 1}));

    let list = c.get("/api/recurring").await;
    let rows = list.as_array().unwrap();
    assert_eq!(
        rows.len(),
        1,
        "expected existing accented series to be reused, got: {rows:?}"
    );
    assert_eq!(rows[0]["id"], series_id);
}

#[tokio::test]
async fn ai_job_needs_no_member_switch_and_abstains_until_a_provider_is_plugged() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let tx = c
        .tx(&checking, "2026-01-02", "-12", "Mystery shop", None)
        .await;
    let idle = c.get("/api/transactions/categorize-ai/status").await;
    assert_eq!(
        idle,
        json!({"running": false, "total": 0, "processed": 0, "applied": 0, "suggested": 0, "done": false})
    );
    let r = c
        .client
        .post("/api/transactions/categorize-ai")
        .send()
        .await;
    // No switch to turn on: the request is the opt-in. Without a provider every call abstains.
    assert_eq!(r.status, 202);
    assert_eq!(r.json()["total"], 1);
    let mut first = Value::Null;
    for _ in 0..100 {
        first = c.get("/api/transactions/categorize-ai/status").await;
        if first["done"] == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        (
            first["done"].clone(),
            first["applied"].clone(),
            first["suggested"].clone()
        ),
        (json!(true), json!(0), json!(0))
    );
    assert_eq!(c.get("/api/budget/settings").await["aiAvailable"], false);

    struct Fixed;
    #[async_trait::async_trait]
    impl AiCategorizer for Fixed {
        async fn max_concurrency(&self) -> usize {
            2
        }
        async fn provider(&self) -> (String, Option<String>) {
            ("test".into(), Some("m".into()))
        }
        async fn categorize(
            &self,
            _: &CategorizationInput,
            _: &[CategoryOption],
            _: &[Example],
        ) -> CategorizationResult {
            CategorizationResult {
                suggestion: Some(CategorySuggestion {
                    category_slug: "courses".into(),
                    confidence: d("0.5"),
                }),
                ..CategorizationResult::empty("OK")
            }
        }
    }
    c.app.state.budget.ai.set(Arc::new(Fixed));
    assert_eq!(c.get("/api/budget/settings").await["aiAvailable"], true);
    c.client.put("/api/budget/settings").json(&json!({"cycleStartDay": 1, "aiMode": "AUTO_HIGH_CONFIDENCE", "aiConfidenceThreshold": 80})).send().await;
    let r = c
        .client
        .post("/api/transactions/categorize-ai")
        .send()
        .await
        .json();
    assert_eq!(
        (r["running"].clone(), r["total"].clone()),
        (json!(true), json!(1))
    );
    let mut status = Value::Null;
    for _ in 0..100 {
        status = c.get("/api/transactions/categorize-ai/status").await;
        if status["done"] == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(
        (
            status["processed"].clone(),
            status["suggested"].clone(),
            status["applied"].clone()
        ),
        (json!(1), json!(1), json!(0))
    );
    let confidence: Option<i32> =
        picsou::db::query_scalar("SELECT ai_confidence FROM \"transaction\" WHERE id = $1")
            .bind(tx)
            .fetch_one(&c.app.state.db)
            .await
            .unwrap();
    assert_eq!(confidence, Some(50));
    let logs: i64 =
        picsou::db::query_scalar("SELECT COUNT(*) FROM ai_call_log WHERE provider = 'test'")
            .fetch_one(&c.app.state.db)
            .await
            .unwrap();
    assert_eq!(logs, 1);
}

#[tokio::test]
async fn logo_proxy_is_opt_in_cached_and_falls_back_to_404() {
    let c = ctx().await;
    let brand: (i64, String) = picsou::db::query_as("SELECT id, logo_domain FROM merchant_brand WHERE logo_domain IS NOT NULL ORDER BY id LIMIT 1")
        .fetch_one(&c.app.state.db).await.unwrap();
    let r = c
        .client
        .get(&format!("/api/merchants/{}/logo", brand.0))
        .send()
        .await;
    assert_eq!((r.status.as_u16(), r.body.len()), (404, 0));

    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::path(format!("/ip3/{}.ico", brand.1)))
        .respond_with(
            wiremock::ResponseTemplate::new(200).set_body_raw(vec![1u8, 2, 3], "image/x-icon"),
        )
        .expect(1)
        .mount(&server)
        .await;
    c.app
        .state
        .budget
        .logos
        .set(Arc::new(DuckDuckGo::new(&server.uri())));
    c.client
        .put("/api/budget/settings")
        .json(&json!({"cycleStartDay": 1, "logoFetchEnabled": true, "aiMode": "SUGGEST"}))
        .send()
        .await;
    for _ in 0..2 {
        let r = c
            .client
            .get(&format!("/api/merchants/{}/logo", brand.0))
            .send()
            .await;
        assert_eq!(r.status, 200);
        assert_eq!(r.header("content-type"), Some("image/x-icon"));
        assert_eq!(r.header("cache-control"), Some("max-age=86400, private"));
        assert_eq!(r.body, vec![1u8, 2, 3]);
    }
    assert_eq!(
        c.client
            .get("/api/merchants/999999/logo")
            .send()
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn refs_handles_soft_deleted_account_without_panicking() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    c.tx(&checking, "2026-01-05", "-15", "Coffee", None).await;
    let rows = picsou::budget::repo::member_between(
        &c.app.state.db,
        c.member,
        day("2026-01-01"),
        day("2026-01-31"),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    picsou::db::query("UPDATE account SET deleted_at = $2 WHERE id = $1")
        .bind(checking.id)
        .bind(c.app.state.clock.now())
        .execute(&c.app.state.db)
        .await
        .unwrap();
    let refs = picsou::budget::repo::Refs::load(&c.app.state.db, &rows)
        .await
        .unwrap();
    assert!(refs.account(&rows[0]).is_none());
    assert!(refs.response(&rows[0]).is_none());
}

#[tokio::test]
async fn logo_fetch_aborts_streaming_body_past_size_cap() {
    use picsou::budget::logos::LogoSource;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut req = [0u8; 2048];
        let _ = socket.read(&mut req).await;
        let _ = socket
            .write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: image/png\r\n\r\n",
            )
            .await;
        let payload = vec![0xABu8; 64 * 1024];
        let header = format!("{:x}\r\n", payload.len());
        // Send 1152 KiB (> 1 MiB cap) and hold the stream open without a terminating 0 chunk.
        for _ in 0..18 {
            if socket.write_all(header.as_bytes()).await.is_err()
                || socket.write_all(&payload).await.is_err()
                || socket.write_all(b"\r\n").await.is_err()
            {
                return;
            }
        }
        let _ = socket.flush().await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });

    let ddg = DuckDuckGo::new(&format!("http://{addr}"));
    let result = tokio::time::timeout(Duration::from_secs(2), ddg.fetch("example.com"))
        .await
        .expect("logo fetch must abort once the 1 MiB cap is exceeded instead of waiting for EOF");
    assert!(result.is_none());
    server.abort();
}

#[tokio::test]
async fn ai_job_does_not_copy_failed_leader_error_to_same_chunk_duplicates() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let tx1 = c
        .tx(&checking, "2026-01-02", "-8.50", "Boulangerie Martin", None)
        .await;
    let tx2 = c
        .tx(
            &checking,
            "2026-01-03",
            "-11.00",
            "Boulangerie Martin",
            None,
        )
        .await;

    struct FailFirst {
        calls: AtomicUsize,
    }
    #[async_trait::async_trait]
    impl AiCategorizer for FailFirst {
        async fn max_concurrency(&self) -> usize {
            4
        }
        async fn provider(&self) -> (String, Option<String>) {
            ("flaky".into(), Some("m".into()))
        }
        async fn categorize(
            &self,
            _: &CategorizationInput,
            _: &[CategoryOption],
            _: &[Example],
        ) -> CategorizationResult {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                CategorizationResult {
                    error: Some("temporary provider error".into()),
                    ..CategorizationResult::empty("ERROR")
                }
            } else {
                CategorizationResult {
                    suggestion: Some(CategorySuggestion {
                        category_slug: "courses".into(),
                        confidence: d("0.95"),
                    }),
                    ..CategorizationResult::empty("OK")
                }
            }
        }
    }

    c.app.state.budget.ai.set(Arc::new(FailFirst {
        calls: AtomicUsize::new(0),
    }));
    c.client
        .put("/api/budget/settings")
        .json(&json!({
            "cycleStartDay": 1,
            "aiCategorizationEnabled": true,
            "aiMode": "AUTO_HIGH_CONFIDENCE",
            "aiConfidenceThreshold": 80
        }))
        .send()
        .await;

    let started = c
        .client
        .post("/api/transactions/categorize-ai")
        .send()
        .await
        .json();
    assert_eq!(started["total"], 2);

    let mut status = Value::Null;
    for _ in 0..100 {
        status = c.get("/api/transactions/categorize-ai/status").await;
        if status["done"] == true {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(status["processed"], 2);
    assert_eq!(
        status["applied"], 1,
        "same-chunk duplicate must not inherit the leader's ERROR: {status}"
    );

    let logs: Vec<(i64, String, Option<String>, bool)> = picsou::db::query_as(
        "SELECT transaction_id, status, error, applied FROM ai_call_log \
         WHERE provider = 'flaky' ORDER BY id",
    )
    .fetch_all(&c.app.state.db)
    .await
    .unwrap();
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert_eq!(logs[0].0, tx2);
    assert_eq!(logs[0].1, "ERROR");
    assert_eq!(logs[1].0, tx1);
    assert_eq!(logs[1].1, "OK");
    assert!(logs[1].2.is_none());
    assert!(logs[1].3);
}

#[tokio::test]
async fn envelopes_list_batches_multiple_rollups_leaves_and_empty_budgets() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let snacks = c.category("Snacks", "EXPENSE", Some(food)).await;
    let transport = c.category("Transport", "EXPENSE", None).await;
    let unused = c.category("Unused", "EXPENSE", None).await;

    for (cat, limit) in [(food, 400.0), (transport, 100.0), (unused, 50.0)] {
        let r = c
            .client
            .post("/api/budgets")
            .json(&json!({"categoryId": cat, "monthlyLimit": limit}))
            .send()
            .await;
        assert_eq!(r.status, 201);
    }

    c.tx(&checking, "2026-01-05", "-120.50", "Market", Some(food))
        .await;
    c.tx(&checking, "2026-01-06", "-30.00", "Chips", Some(snacks))
        .await;
    c.tx(&checking, "2026-01-07", "-25.00", "Metro", Some(transport))
        .await;

    let list = c.get("/api/budgets").await;
    let arr = list.as_array().unwrap();
    assert_eq!(arr.len(), 3);
    assert_eq!(
        (
            arr[0]["categoryId"].as_i64(),
            arr[0]["rollup"].as_bool(),
            num(&arr[0]["spent"])
        ),
        (Some(food), Some(true), "150.50000000".into())
    );
    assert_eq!(
        (
            arr[1]["categoryId"].as_i64(),
            arr[1]["rollup"].as_bool(),
            num(&arr[1]["spent"])
        ),
        (Some(transport), Some(false), "25.00000000".into())
    );
    assert_eq!(
        (
            arr[2]["categoryId"].as_i64(),
            arr[2]["rollup"].as_bool(),
            num(&arr[2]["spent"])
        ),
        (Some(unused), Some(false), "0".into())
    );
}

#[tokio::test]
async fn envelopes_and_cashflow_convert_foreign_currency_transactions_to_euros() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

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
    let (_, member) = app.create_member("alice", "password-1234").await;
    let client = app.login("alice", "password-1234").await;
    let c = Ctx {
        app,
        member,
        client,
    };

    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let r = c
        .client
        .post("/api/budgets")
        .json(&json!({"categoryId": food, "monthlyLimit": 400.0}))
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());

    c.tx(&checking, "2026-01-05", "-100", "Shop", Some(food))
        .await;
    let mut usd = NewTransaction::new(checking.id, day("2026-01-06"), "Diner", d("-100"));
    usd.counterparty = Some("Diner".to_owned());
    usd.category_id = Some(food);
    usd.native_currency = "USD".to_owned();
    transactions::insert(&c.app.state.db, &usd, epoch())
        .await
        .unwrap();

    // 100 EUR + 100 USD at 0.90 = 190 EUR, not 200.
    let b = &c.get("/api/budgets").await[0];
    assert_eq!(d(&num(&b["spent"])), d("190"));

    // Two USD 0.04 charges each round to EUR 0.04. A combined conversion would lose a cent.
    usd.amount = d("-0.04");
    for _ in 0..2 {
        transactions::insert(&c.app.state.db, &usd, epoch())
            .await
            .unwrap();
    }
    for path in ["/api/cashflow", "/api/cashflow/flow"] {
        assert_eq!(
            d(&num(&c.get(path).await["expense"])),
            d("190.08"),
            "{path}"
        );
    }
    let spending = c.get("/api/spending/by-category").await;
    assert_eq!(d(&num(&spending["totalExpense"])), d("190.08"));
}

#[tokio::test]
async fn concurrent_first_reads_seed_the_default_categories_once() {
    let app = TestApp::with_admin().await;
    let (_, member) = app.create_member("alice", "password-1234").await;
    let db = &app.state.db;
    let (a, b) = tokio::join!(
        picsou::ledger::categorize::ensure_seeded(db, member, epoch()),
        picsou::ledger::categorize::ensure_seeded(db, member, epoch()),
    );
    a.unwrap();
    b.unwrap();
    let (rows, slugs): (i64, i64) = picsou::db::query_as(
        "SELECT COUNT(*), COUNT(DISTINCT slug) FROM category WHERE member_id = $1",
    )
    .bind(member)
    .fetch_one(db)
    .await
    .unwrap();
    assert!(rows > 0);
    assert_eq!(rows, slugs, "each default category exists once");
    // A seeded member is answered without opening a write transaction.
    picsou::ledger::categorize::ensure_seeded(db, member, epoch())
        .await
        .unwrap();
}

#[tokio::test]
async fn forward_fill_reads_only_the_asked_accounts() {
    let c = ctx().await;
    let a = c.account("A", AccountType::Checking).await;
    let b = c.account("B", AccountType::Checking).await;
    for (id, bal) in [(a.id, "10"), (b.id, "20")] {
        picsou::db::query(
            "INSERT INTO balance_snapshot (account_id, date, balance, invested_amount, created_at, source) \
             VALUES ($1, $2, $3, $3, now(), 'DERIVED')",
        )
        .bind(id)
        .bind(day("2026-01-02"))
        .bind(d(bal))
        .execute(&c.app.state.db)
        .await
        .unwrap();
    }
    let from = day("2026-01-01");
    let only_a = picsou::ledger::snapshots::forward_fill_data(&c.app.state.db, from, Some(&[a.id]))
        .await
        .unwrap();
    assert_eq!(only_a.len(), 1);
    assert_eq!(only_a[0].account_id, a.id);
    let none = picsou::ledger::snapshots::forward_fill_data(&c.app.state.db, from, Some(&[]))
        .await
        .unwrap();
    assert!(none.is_empty());
    let all = picsou::ledger::snapshots::forward_fill_data(&c.app.state.db, from, None)
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
}

#[tokio::test]
async fn trade_republic_trades_flow_as_investments_and_stay_out_of_spending() {
    let c = ctx().await;
    let upload_csv = |path: String, csv: String| {
        let client = c.client.clone();
        async move {
            let body = format!(
                "--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"export.csv\"\r\nContent-Type: text/csv\r\n\r\n{csv}\r\n--XyZ--\r\n"
            );
            let r = client
                .post(&path)
                .body("multipart/form-data; boundary=XyZ", body)
                .send()
                .await;
            assert_eq!(r.status, 200, "{path}: {}", r.text());
            r.json()
        }
    };

    let accounts = upload_csv(
        "/api/tr/import".to_owned(),
        "TR Cash,CHECKING,1000\nTR PEA,PEA,500\nTR Titres,COMPTE_TITRES,500".to_owned(),
    )
    .await;
    let tr_cash = accounts[0]["id"].as_i64().unwrap();
    let tr_pea = accounts[1]["id"].as_i64().unwrap();
    let tr_cto = accounts[2]["id"].as_i64().unwrap();

    let header = "datetime,date,account_type,category,type,asset_class,name,symbol,shares,price,amount,fee,tax,currency,original_amount,original_currency,fx_rate,description,transaction_id";
    let csv = [
        header,
        "2026-01-02T10:00:00Z,2026-01-02,DEFAULT,CASH,DEPOSIT,,,,,,2000.00,0,0,EUR,,,,Salary,tr-sal",
        "2026-01-03T10:00:00Z,2026-01-03,DEFAULT,CASH,CARD_PAYMENT,,,,,,-200.00,0,0,EUR,,,,Groceries,tr-card",
        "2026-01-05T10:00:00Z,2026-01-05,PEA,TRADING,BUY,ETF,World ETF,CW8,3,100,-300.00,0,0,EUR,,,,,tr-buy",
        "2026-01-06T10:00:00Z,2026-01-06,DEFAULT,TRADING,SELL,STOCK,Acme Corp,ACM,1,100,100.00,0,0,EUR,,,,,tr-sell",
    ]
    .join("\n");
    let imported = upload_csv(
        format!("/api/tr/accounts/{tr_cash}/transactions/import-csv"),
        csv,
    )
    .await;
    assert_eq!(
        imported,
        json!({ "inserted": 6, "skipped": 0, "nonEur": 0 })
    );

    // Cashflow excludes both the BUY cash leg and the SELL cash leg.
    let cf = c.get("/api/cashflow").await;
    assert_eq!(d(&num(&cf["income"])), d("2000"));
    assert_eq!(d(&num(&cf["expense"])), d("200"));
    assert_eq!(d(&num(&cf["net"])), d("1800"));

    // Spending breakdown counts only real expenses, never securities purchases.
    let spending = c.get("/api/spending/by-category").await;
    assert_eq!(d(&num(&spending["totalExpense"])), d("200"));
    assert_eq!(spending["categories"].as_array().unwrap().len(), 1);

    // Sankey flow maps BUY -> SAVINGS on TR PEA, SELL -> WITHDRAWAL on TR Titres, and cancels transfers.
    let flow = c.get("/api/cashflow/flow").await;
    assert_eq!(d(&num(&flow["income"])), d("2000"));
    assert_eq!(d(&num(&flow["expense"])), d("200"));
    assert_eq!(d(&num(&flow["net"])), d("1800"));
    assert_eq!(d(&num(&flow["saved"])), d("300"));
    assert_eq!(d(&num(&flow["withdrawn"])), d("100"));
    assert_eq!(d(&num(&flow["transferredOut"])), d("0"));
    assert_eq!(d(&num(&flow["transferredIn"])), d("0"));

    let nodes = flow["nodes"].as_array().unwrap();
    let pea_node = nodes
        .iter()
        .find(|n| n["key"] == format!("acct:{tr_pea}"))
        .expect("TR PEA savings node");
    assert_eq!(pea_node["type"], "SAVINGS");
    assert_eq!(pea_node["assetClass"], "INVESTMENT");
    let cto_node = nodes
        .iter()
        .find(|n| n["key"] == format!("acct:{tr_cto}"))
        .expect("TR Titres withdrawal node");
    assert_eq!(cto_node["type"], "WITHDRAWAL");
    assert_eq!(cto_node["assetClass"], "INVESTMENT");
    assert!(
        !nodes
            .iter()
            .any(|n| n["type"] == "TRANSFER_OUT" || n["type"] == "TRANSFER_IN"),
        "paired TR trade legs must cancel out in external transfers: {nodes:?}"
    );
    let unspent_link = flow["links"].as_array().unwrap().last().unwrap();
    assert_eq!(d(&num(&unspent_link["value"])), d("1600"));

    // Allocation still records the positive investment contribution on TR PEA.
    let alloc = c.get("/api/allocation").await;
    assert_eq!(d(&num(&alloc["totalContributions"])), d("300"));
    let contribs = alloc["contributions"].as_array().unwrap();
    assert_eq!(contribs.len(), 1);
    assert_eq!(contribs[0]["accountId"], tr_pea);
    assert_eq!(contribs[0]["assetClass"], "INVESTMENT");
    assert_eq!(d(&num(&contribs[0]["amount"])), d("300"));

    // Safety net: if a member manually reclassifies a `_cash` leg as EXPENSE, its mirrored `_inv`
    // leg is consumed so the Sankey neither double-counts it as SAVINGS nor invents TRANSFER_OUT.
    let manual_csv = [
        header,
        "2026-01-10T10:00:00Z,2026-01-10,PEA,TRADING,BUY,ETF,World ETF,CW8,1,150,-150.00,0,0,EUR,,,,,tr-manual",
    ]
    .join("\n");
    let imported_manual = upload_csv(
        format!("/api/tr/accounts/{tr_cash}/transactions/import-csv"),
        manual_csv,
    )
    .await;
    assert_eq!(
        imported_manual,
        json!({ "inserted": 2, "skipped": 0, "nonEur": 0 })
    );
    let custom_expense = c.category("Custom Expense", "EXPENSE", None).await;
    let manual_cash_id: i64 = picsou::db::query_scalar(
        "SELECT id FROM \"transaction\" WHERE external_id = 'tr-manual_cash'",
    )
    .fetch_one(&c.app.state.db)
    .await
    .unwrap();
    let reclass = c
        .client
        .put(&format!("/api/transactions/{manual_cash_id}/category"))
        .json(&json!({ "categoryId": custom_expense }))
        .send()
        .await;
    assert_eq!(reclass.status, 204, "{}", reclass.text());

    let flow_after = c.get("/api/cashflow/flow").await;
    assert_eq!(d(&num(&flow_after["expense"])), d("350"));
    assert_eq!(d(&num(&flow_after["saved"])), d("300"));
    assert_eq!(d(&num(&flow_after["withdrawn"])), d("100"));
    assert_eq!(d(&num(&flow_after["transferredOut"])), d("0"));
    assert_eq!(d(&num(&flow_after["transferredIn"])), d("0"));
    let unspent_after = flow_after["links"].as_array().unwrap().last().unwrap();
    assert_eq!(d(&num(&unspent_after["value"])), d("1450"));
}

/// Alice, with a dollar worth 0.90 EUR. The server answers as long as it is kept.
async fn with_a_dollar_rate() -> (wiremock::MockServer, Ctx) {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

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
    let (_, member) = app.create_member("alice", "password-1234").await;
    let client = app.login("alice", "password-1234").await;
    let c = Ctx {
        app,
        member,
        client,
    };
    (yahoo, c)
}

/// The total is in euros, the row in the currency it names.
#[tokio::test]
async fn a_dollar_purchase_on_the_category_page_keeps_its_amount_and_currency_together() {
    let (_yahoo, c) = with_a_dollar_rate().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let food = c.category("Food", "EXPENSE", None).await;
    let mut diner = NewTransaction::new(checking.id, day("2026-01-06"), "Diner", d("-100"));
    diner.category_id = Some(food);
    diner.native_currency = "USD".to_owned();
    transactions::insert(&c.app.state.db, &diner, epoch())
        .await
        .unwrap();

    let detail = c.get(&format!("/api/spending/category/{food}")).await;
    assert_eq!(d(&num(&detail["total"])), d("-90"), "{detail}");
    let row = &detail["transactions"][0];
    assert_eq!(d(&num(&row["amount"])), d("-100"));
    assert_eq!(row["nativeCurrency"], "USD");
}

/// The calendar adds everything up in euros: a card that will debit 100 dollars weighs 90.
#[tokio::test]
async fn a_dollar_cards_payment_due_weighs_its_euros_in_the_calendar() {
    let (_yahoo, c) = with_a_dollar_rate().await;
    let card = c.account("Dollar card", AccountType::CreditCard).await;
    picsou::db::query(
        "UPDATE account SET currency = 'USD', payment_due_date = '2026-01-25', \
         payment_due_amount = 100 WHERE id = $1",
    )
    .bind(card.id)
    .execute(&c.app.state.db)
    .await
    .unwrap();
    let calendar = c.get("/api/recurring/calendar").await;
    assert_eq!(calendar[0]["seriesId"], -card.id, "{calendar}");
    assert_eq!(d(&num(&calendar[0]["expectedAmount"])), d("-90"));
}

/// Alice pays 2,000 yen a month, 12 EUR at 0.006. No provider gives a rate for the yen yet.
async fn with_a_yen_subscription() -> (wiremock::MockServer, Ctx) {
    let yahoo = wiremock::MockServer::start().await;
    let app = TestApp::builder()
        .with_admin()
        .env("YAHOO_FINANCE_BASE_URL", yahoo.uri())
        .spawn()
        .await;
    let (_, member) = app.create_member("alice", "password-1234").await;
    let client = app.login("alice", "password-1234").await;
    let c = Ctx {
        app,
        member,
        client,
    };
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-10-05", "2025-11-05", "2025-12-05", "2026-01-05"] {
        let mut row = NewTransaction::new(checking.id, day(date), "EXAMPLE STREAMING", d("-2000"));
        row.counterparty = Some("EXAMPLE STREAMING".to_owned());
        row.native_currency = "JPY".to_owned();
        transactions::insert(&c.app.state.db, &row, epoch())
            .await
            .unwrap();
    }
    (yahoo, c)
}

/// A series is kept in euros: one stored without a rate would stay at 2,000 EUR a month.
#[tokio::test]
async fn a_subscription_without_a_rate_is_not_stored_as_euros() {
    let (_yahoo, c) = with_a_yen_subscription().await;
    c.detected().await;
    assert_eq!(c.get("/api/recurring").await, json!([]));
}

#[tokio::test]
async fn a_rate_that_comes_back_is_no_price_change() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    let (yahoo, c) = with_a_yen_subscription().await;
    c.detected().await;

    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/JPYEUR=X"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "chart": {"result": [{
                "meta": {"currency": "EUR", "regularMarketPrice": 0.006},
                "timestamp": [1768471200],
                "indicators": {"quote": [{"close": [0.006]}]}
            }], "error": null}
        })))
        .mount(&yahoo)
        .await;
    // Past the minute a missing rate is remembered.
    c.app.clock.advance(std::time::Duration::from_secs(120));
    c.detected().await;

    let all = c.get("/api/recurring").await;
    assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
    let series = &all[0];
    assert_eq!(d(&num(&series["expectedAmount"])), d("-12"), "{series}");
    assert_eq!(
        (
            series["previousAmount"].clone(),
            series["priceChangedAt"].clone()
        ),
        (Value::Null, Value::Null),
        "the payee never changed its price: {series}"
    );
}

#[tokio::test]
async fn the_rule_preview_names_the_currency_of_a_foreign_row() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let mut row = NewTransaction::new(checking.id, day("2026-01-06"), "EXAMPLE DINER", d("-2000"));
    row.native_currency = "JPY".to_owned();
    transactions::insert(&c.app.state.db, &row, epoch())
        .await
        .unwrap();
    let preview = c
        .client
        .post("/api/categorization-rules/preview")
        .json(&json!({"matchType": "KEYWORD", "pattern": "diner"}))
        .send()
        .await
        .json();
    let row = &preview["transactions"][0];
    assert_eq!(d(&num(&row["amount"])), d("-2000"), "{preview}");
    assert_eq!(row["nativeCurrency"], "JPY", "{preview}");
}

/// The payee bills in euros up to December, then 2,000 yen on 5 January, seen while the yen had
/// a rate. The rate is missing at the next run: the January payment is still paid.
#[tokio::test]
async fn a_missing_rate_does_not_make_a_paid_series_due_again() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-10-05", "2025-11-05", "2025-12-05"] {
        c.tx(&checking, date, "-12", "EXAMPLE STREAMING", None)
            .await;
    }
    let id = c.detected().await[0].0;
    let mut row = NewTransaction::new(
        checking.id,
        day("2026-01-05"),
        "EXAMPLE STREAMING",
        d("-2000"),
    );
    row.counterparty = Some("EXAMPLE STREAMING".to_owned());
    row.native_currency = "JPY".to_owned();
    let paid = transactions::insert(&c.app.state.db, &row, epoch())
        .await
        .unwrap()
        .id;
    // What the run that had a rate left.
    picsou::db::query("UPDATE \"transaction\" SET recurring_series_id = $1 WHERE id = $2")
        .bind(id)
        .bind(paid)
        .execute(&c.app.state.db)
        .await
        .unwrap();
    picsou::db::query(
        "UPDATE recurring_series SET last_seen_date = '2026-01-05', next_due_date = '2026-02-05' \
         WHERE id = $1",
    )
    .bind(id)
    .execute(&c.app.state.db)
    .await
    .unwrap();

    c.detected().await;
    let all = c.get("/api/recurring").await;
    assert_eq!(all[0]["nextDueDate"], "2026-02-05", "{all}");
}

impl Ctx {
    /// The one series of the member: its amount, its due date and the price it left, if any.
    async fn only_series(&self) -> (Decimal, Value, Value) {
        let all = self.get("/api/recurring").await;
        assert_eq!(all.as_array().unwrap().len(), 1, "{all}");
        let series = &all[0];
        (
            d(&num(&series["expectedAmount"])),
            series["nextDueDate"].clone(),
            series["previousAmount"].clone(),
        )
    }
}

/// The bank takes back the rent of December: the next one is due again on 5 December. A payment in
/// yens to someone else, which has no rate, has nothing to do with it.
#[tokio::test]
async fn a_payment_without_a_rate_does_not_freeze_the_series_of_another_payee() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let mut last = 0;
    for date in [
        "2025-08-05",
        "2025-09-05",
        "2025-10-05",
        "2025-11-05",
        "2025-12-05",
    ] {
        last = c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
    }
    let mut foreign =
        NewTransaction::new(checking.id, day("2025-12-20"), "EXAMPLE SHOP", d("-3000"));
    foreign.native_currency = "JPY".to_owned();
    transactions::insert(&c.app.state.db, &foreign, epoch())
        .await
        .unwrap();
    c.detected().await;
    assert_eq!(c.only_series().await.1, json!("2026-01-05"));

    picsou::db::query("DELETE FROM \"transaction\" WHERE id = $1")
        .bind(last)
        .execute(&c.app.state.db)
        .await
        .unwrap();
    c.detected().await;

    assert_eq!(c.only_series().await.1, json!("2025-12-05"));
}

/// Alice's rent, 900 a month, then the amount she typed for the next one.
async fn with_a_rent_edited_to(expected: i64) -> (Ctx, Account) {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-08-05", "2025-09-05", "2025-10-05", "2025-11-05"] {
        c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
    }
    let id = c.detected().await[0].0;
    c.edit_rent(id, "EXAMPLE RENT", expected, "2025-12-10")
        .await;
    (c, checking)
}

impl Ctx {
    async fn edit_rent(&self, id: i64, label: &str, expected: i64, due: &str) {
        let edited = self
            .client
            .put(&format!("/api/recurring/{id}"))
            .json(&json!({
                "label": label,
                "counterparty": "EXAMPLE RENT",
                "expectedAmount": expected,
                "cadence": "MONTHLY",
                "nextDueDate": due,
            }))
            .send()
            .await;
        assert_eq!(edited.status, 200, "{}", edited.text());
    }
}

/// Every sync runs the detection, whether or not it brought a payment.
#[tokio::test]
async fn an_edited_series_keeps_its_figures_until_a_payment_says_otherwise() {
    let (c, checking) = with_a_rent_edited_to(-950).await;
    c.detected().await;
    assert_eq!(
        c.only_series().await,
        (d("-950"), json!("2025-12-10"), Value::Null)
    );

    // The new price is paid once: the usual amount is still the old one.
    c.tx(&checking, "2025-12-10", "-950", "EXAMPLE RENT", None)
        .await;
    c.detected().await;
    assert_eq!(
        c.only_series().await,
        (d("-950"), json!("2026-01-10"), Value::Null)
    );
}

/// The payee never asked for what the member typed, so no price step is told either way.
#[tokio::test]
async fn a_typed_price_stands_only_when_it_is_paid() {
    // 930 is a rise below what counts as a price step.
    for (typed, paid, expected) in [
        (-930, &["-930"][..], "-930"),
        (-930, &["-930", "-930"], "-930"),
        (-950, &["-900"], "-900"),
        (-930, &["-900"], "-900"),
    ] {
        let (c, checking) = with_a_rent_edited_to(typed).await;
        for (date, amount) in ["2025-12-10", "2026-01-10"].into_iter().zip(paid) {
            c.tx(&checking, date, amount, "EXAMPLE RENT", None).await;
            c.detected().await;
        }
        let (amount, _, step) = c.only_series().await;
        assert_eq!(
            (amount, step),
            (d(expected), Value::Null),
            "{typed} typed, {paid:?} paid"
        );
    }
}

/// A name is no figure: the series goes on following its payments, a corrected one included.
#[tokio::test]
async fn a_renamed_series_still_follows_its_payments() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-09-05", "2025-10-05", "2025-11-05", "2025-12-05"] {
        c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
    }
    let id = c.detected().await[0].0;
    c.edit_rent(id, "Loyer", -900, "2026-01-05").await;
    picsou::db::query("UPDATE \"transaction\" SET amount = -880 WHERE account_id = $1")
        .bind(checking.id)
        .execute(&c.app.state.db)
        .await
        .unwrap();

    c.detected().await;
    assert_eq!(
        c.only_series().await,
        (d("-880"), json!("2026-01-05"), Value::Null)
    );
}

/// The detection reads every series, then writes each one back whole.
#[tokio::test]
async fn a_series_ignored_while_the_detection_runs_stays_ignored() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    // The detection goes through the payees in the order of their first payment.
    for date in ["2025-10-05", "2025-11-05", "2025-12-05"] {
        c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
    }
    for date in ["2025-10-08", "2025-11-08", "2025-12-08"] {
        c.tx(&checking, date, "-30", "EXAMPLE GYM", None).await;
    }
    let series = c.detected().await;
    let gym = series.iter().find(|s| s.1 == "EXAMPLE GYM").unwrap().0;
    let rent = c
        .tx(&checking, "2026-01-05", "-900", "EXAMPLE RENT", None)
        .await;

    // The detection links the new rent to its series, and waits for whoever holds that row: it has
    // read every series by then.
    let mut busy = c.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE \"transaction\" SET description = description WHERE id = $1")
        .bind(rent)
        .execute(&mut busy)
        .await
        .unwrap();
    let (run, ignored, ()) = tokio::join!(
        c.client.post("/api/recurring/detect").send(),
        async {
            c.app.wait_for_blocked(1).await;
            c.client
                .post(&format!("/api/recurring/{gym}/ignore"))
                .send()
                .await
        },
        async {
            // Long enough for the member's request to be done, or to wait for the detection.
            c.app.wait_for_blocked(1).await;
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            busy.commit().await.unwrap();
        },
    );
    assert_eq!(run.status, 200, "{}", run.text());
    assert_eq!(ignored.status, 200, "{}", ignored.text());
    let after = c.detected().await;
    let gym = after.iter().find(|s| s.0 == gym).unwrap();
    assert_eq!(gym.2, "IGNORED");
}

/// The other way round: the member's action must not write back figures read before the detection.
#[tokio::test]
async fn ignoring_a_series_keeps_what_a_detection_is_writing() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for date in ["2025-10-05", "2025-11-05", "2025-12-05"] {
        c.tx(&checking, date, "-30", "EXAMPLE GYM", None).await;
    }
    let id = c.detected().await[0].0;

    let mut detection = c.app.state.db.begin().await.unwrap();
    picsou::db::query("UPDATE recurring_series SET expected_amount = -35 WHERE id = $1")
        .bind(id)
        .execute(&mut detection)
        .await
        .unwrap();
    let path = format!("/api/recurring/{id}/ignore");
    let (ignored, ()) = tokio::join!(c.client.post(&path).send(), async {
        c.app.wait_for_blocked(1).await;
        detection.commit().await.unwrap();
    });
    assert_eq!(ignored.status, 200, "{}", ignored.text());
    assert_eq!(c.only_series().await.0, d("-35"));
}

/// 900 three times, then 1,000: the usual amount is still 900. The member corrects the due date and
/// leaves the amount alone. The second 1,000 is a price rise the payee asked for, told from 900.
#[tokio::test]
async fn a_price_rise_is_told_after_an_edit_of_the_due_date_alone() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    for (date, amount) in [
        ("2025-08-05", "-900"),
        ("2025-09-05", "-900"),
        ("2025-10-05", "-900"),
        ("2025-11-05", "-1000"),
    ] {
        c.tx(&checking, date, amount, "EXAMPLE RENT", None).await;
    }
    let id = c.detected().await[0].0;
    assert_eq!(c.only_series().await.0, d("-900"));
    c.edit_rent(id, "EXAMPLE RENT", -900, "2025-12-10").await;

    c.tx(&checking, "2025-12-05", "-1000", "EXAMPLE RENT", None)
        .await;
    c.detected().await;

    let (amount, due, step) = c.only_series().await;
    assert_eq!((amount, due), (d("-950"), json!("2026-01-05")));
    assert_eq!(num(&step).parse::<Decimal>().ok(), Some(d("-900")));
}

/// The member adds the rent by hand at 1,000, from memory. The payments are of 900: nobody changed
/// a price.
#[tokio::test]
async fn an_amount_typed_with_a_new_series_makes_no_price_step() {
    let c = ctx().await;
    let checking = c.account("Courant", AccountType::Checking).await;
    let created = c
        .client
        .post("/api/recurring")
        .json(&json!({
            "label": "EXAMPLE RENT",
            "counterparty": "EXAMPLE RENT",
            "expectedAmount": -1000,
            "cadence": "MONTHLY",
            "nextDueDate": "2026-01-05",
        }))
        .send()
        .await;
    assert_eq!(created.status, 201, "{}", created.text());
    for date in ["2025-09-05", "2025-10-05", "2025-11-05", "2025-12-05"] {
        c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
    }

    c.detected().await;

    let (amount, _, step) = c.only_series().await;
    assert_eq!((amount, step), (d("-900"), Value::Null));
}

/// Two connections to one bank, the second a day late. The member edits the series, then drops the
/// first connection: no payment came, so what they typed stays.
#[tokio::test]
async fn an_edited_series_keeps_its_figures_when_the_older_copy_leaves() {
    for deleted in [false, true] {
        let (c, old) = with_a_rent_edited_to(-950).await;
        let new = c.account("New link", AccountType::Checking).await;
        for date in ["2025-08-06", "2025-09-06", "2025-10-06", "2025-11-06"] {
            c.tx(&new, date, "-900", "EXAMPLE RENT", None).await;
        }
        c.detected().await;

        if deleted {
            let r = c.client.delete(&format!("/api/accounts/{}", old.id));
            assert_eq!(r.send().await.status, 204);
        } else {
            c.hide(&old).await;
        }

        assert_eq!(
            c.only_series().await,
            (d("-950"), json!("2025-12-10"), Value::Null),
            "deleted: {deleted}"
        );
    }
}

/// The bank books the last payment a day later than it first said. It is the payment the member had
/// in front of them when they typed the next amount.
#[tokio::test]
async fn an_edited_series_keeps_its_figures_when_its_last_payment_is_redated() {
    let (c, _) = with_a_rent_edited_to(-950).await;
    picsou::db::query("UPDATE \"transaction\" SET date = '2025-11-06' WHERE date = '2025-11-05'")
        .execute(&c.app.state.db)
        .await
        .unwrap();

    c.detected().await;

    assert_eq!(
        c.only_series().await,
        (d("-950"), json!("2025-12-10"), Value::Null)
    );
}

/// The member types 950 for December, then ignores the rent. It is paid 900 in December and January.
/// Followed again, the series tells what was paid and the next due date, not the typed ones, which two
/// payments have passed since.
#[tokio::test]
async fn a_series_followed_again_catches_up_with_its_payments() {
    let (c, checking) = with_a_rent_edited_to(-950).await;
    let id = c.detected().await[0].0;
    let answer = async |action: &str| {
        let r = c
            .client
            .post(&format!("/api/recurring/{id}/{action}"))
            .send()
            .await;
        assert_eq!(r.status, 200, "{}", r.text());
    };
    answer("ignore").await;
    for date in ["2025-12-10", "2026-01-10"] {
        c.tx(&checking, date, "-900", "EXAMPLE RENT", None).await;
        c.detected().await;
    }

    answer("confirm").await;
    c.detected().await;

    let (amount, due, _) = c.only_series().await;
    assert_eq!((amount, due), (d("-900"), json!("2026-02-10")));
}
