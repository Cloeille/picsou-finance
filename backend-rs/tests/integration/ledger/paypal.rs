//! A PayPal purchase on both the PayPal account and the bank's PayPal Europe debit (#1160).

use std::str::FromStr;

use chrono::{Days, NaiveDate, TimeZone, Utc};
use picsou::db::Db;
use picsou::ledger::model::{AccountType, NewTransaction};
use picsou::ledger::paypal::leave_paypal_copies_out_of_budget;
use picsou::ledger::transfers::{LOOKBACK_DAYS, NoDividendClassifier, after_import};
use picsou::ledger::{accounts, transactions};
use picsou::testing::{ADMIN_PASSWORD, ADMIN_USERNAME, TestApp, epoch};
use rust_decimal::Decimal;
use serde_json::json;

const DEBIT: &str = "PRLV SEPA PayPal Europe S.a.r.l. et Cie 1000000000001/PAYPAL";
const REFUND: &str = "VIR SEPA PAYPAL (EUROPE) S.A R.L. ET CIE";

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 14).unwrap()
}

fn recent(today: NaiveDate) -> NaiveDate {
    today - Days::new(LOOKBACK_DAYS)
}

struct Fixture {
    app: TestApp,
    member: i64,
    paypal: i64,
    bank: i64,
}

impl Fixture {
    async fn new() -> Self {
        let app = TestApp::with_admin().await;
        let member = picsou::auth::users::find_by_username(&app.state.db, ADMIN_USERNAME)
            .await
            .unwrap()
            .unwrap()
            .member_id;
        let paypal = Self::account(&app.state.db, member, Some("PayPal")).await;
        let bank = Self::account(&app.state.db, member, Some("Synthetic Bank")).await;
        Self {
            app,
            member,
            paypal,
            bank,
        }
    }

    fn db(&self) -> &Db {
        &self.app.state.db
    }

    async fn account(db: &Db, member: i64, provider: Option<&str>) -> i64 {
        let mut new = accounts::NewAccount::new(member, "Account", AccountType::Checking);
        new.provider = provider.map(str::to_owned);
        accounts::insert(db, &new, epoch()).await.unwrap().id
    }

    async fn row(&self, account: i64, date: &str, label: &str, amount: &str, manual: bool) -> i64 {
        let mut row = NewTransaction::new(
            account,
            NaiveDate::from_str(date).unwrap(),
            label,
            Decimal::from_str(amount).unwrap(),
        );
        row.is_manual = manual;
        transactions::insert(self.db(), &row, epoch())
            .await
            .unwrap()
            .id
    }

    async fn tx(&self, account: i64, date: &str, label: &str, amount: &str) -> i64 {
        self.row(account, date, label, amount, false).await
    }

    async fn categorise_by_hand(&self, id: i64) {
        picsou::db::query("UPDATE \"transaction\" SET category_manual = true WHERE id = $1")
            .bind(id)
            .execute(self.db())
            .await
            .unwrap();
    }

    async fn neutral(&self, id: i64) -> bool {
        transactions::find_by_id_and_member(self.db(), id, self.member)
            .await
            .unwrap()
            .unwrap()
            .budget_neutral
    }

    async fn run(&self) -> usize {
        leave_paypal_copies_out_of_budget(
            &mut self.db().pool_handle(),
            self.member,
            recent(today()),
            today(),
            |_| true,
        )
        .await
        .unwrap()
        .changed
    }
}

#[tokio::test]
async fn after_import_leaves_the_bank_debit_of_a_paypal_purchase_out_of_the_budget() {
    let f = Fixture::new().await;
    let purchase = f
        .tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-11-06", DEBIT, "-12.5").await;

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;

    assert!(f.neutral(debit).await);
    assert!(!f.neutral(purchase).await);
    assert_eq!(f.run().await, 0);
}

#[tokio::test]
async fn a_refunded_purchase_leaves_the_budget_on_both_sides() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-11-01", "Example Merchant Ltd", "-50")
        .await;
    let debit = f.tx(f.bank, "2026-11-03", DEBIT, "-50").await;
    f.tx(f.paypal, "2026-11-05", "Example Merchant Ltd", "50")
        .await;
    let credit = f.tx(f.bank, "2026-11-06", REFUND, "50").await;

    assert_eq!(f.run().await, 2);
    assert!(f.neutral(debit).await);
    assert!(f.neutral(credit).await);
}

#[tokio::test]
async fn a_refund_whose_purchase_is_older_than_the_window_still_leaves_the_budget() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-08-01", "Example Host S.A.", "-12.84")
        .await;
    f.tx(f.paypal, "2026-08-20", "Example Host S.A.", "12.84")
        .await;
    let credit = f.tx(f.bank, "2026-08-20", REFUND, "12.84").await;

    assert_eq!(f.run().await, 1);
    assert!(f.neutral(credit).await);
}

#[tokio::test]
async fn a_purchase_refunded_the_same_day_leaves_the_budget_on_both_sides() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-30")
        .await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "30")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-30").await;
    let credit = f.tx(f.bank, "2026-11-05", REFUND, "30").await;

    assert_eq!(f.run().await, 2);
    assert!(f.neutral(debit).await);
    assert!(f.neutral(credit).await);
}

#[tokio::test]
async fn a_refund_four_months_after_its_purchase_leaves_the_budget() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-07-01", "Example Merchant Ltd", "-80")
        .await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "80")
        .await;
    let credit = f.tx(f.bank, "2026-11-03", REFUND, "80").await;

    assert_eq!(f.run().await, 1);
    assert!(f.neutral(credit).await);
}

#[tokio::test]
async fn a_bank_row_without_a_single_paypal_match_keeps_counting() {
    let f = Fixture::new().await;
    // No PayPal row: a PayPal account not linked here.
    let unmatched = f.tx(f.bank, "2026-11-03", DEBIT, "-9.35").await;
    // Six days after, and one day before, the PayPal row.
    f.tx(f.paypal, "2026-10-01", "Shop A", "-20").await;
    let late = f.tx(f.bank, "2026-10-07", DEBIT, "-20").await;
    f.tx(f.paypal, "2026-10-11", "Shop B", "-30").await;
    let early = f.tx(f.bank, "2026-10-10", DEBIT, "-30").await;
    // Two PayPal rows for one debit.
    f.tx(f.paypal, "2026-10-20", "Shop C", "-15").await;
    f.tx(f.paypal, "2026-10-21", "Shop D", "-15").await;
    let ambiguous = f.tx(f.bank, "2026-10-22", DEBIT, "-15").await;
    // A card payment PayPal only processed, and a row the member typed.
    f.tx(f.paypal, "2026-11-04", "Shop E", "-40").await;
    let card = f.tx(f.bank, "2026-11-05", "PAYPAL *SHOPE", "-40").await;
    f.tx(f.paypal, "2026-11-07", "Shop F", "-8").await;
    let manual = f.row(f.bank, "2026-11-08", DEBIT, "-8", true).await;
    // Money received on PayPal, then withdrawn to the bank: a transfer, not a copy.
    f.tx(f.paypal, "2026-09-01", "Example Friend", "50").await;
    f.tx(f.paypal, "2026-09-05", "Withdrawal", "-50").await;
    let withdrawal = f.tx(f.bank, "2026-09-06", REFUND, "50").await;
    // A debit categorised by hand still makes the other one ambiguous.
    f.tx(f.paypal, "2026-09-10", "Shop G", "-70").await;
    let hand = f.tx(f.bank, "2026-09-11", DEBIT, "-70").await;
    f.categorise_by_hand(hand).await;
    let rival = f.tx(f.bank, "2026-09-12", DEBIT, "-70").await;
    // A row the member typed for the same purchase is a rival too.
    f.tx(f.paypal, "2026-09-20", "Shop H", "-9").await;
    f.row(f.bank, "2026-09-21", DEBIT, "-9", true).await;
    let typed_rival = f.tx(f.bank, "2026-09-22", DEBIT, "-9").await;
    // Money that repays a purchase, withdrawn at once: a withdrawal, not a refund.
    f.tx(f.paypal, "2026-09-25", "Shop J", "-55").await;
    f.tx(f.paypal, "2026-10-05", "Example Friend", "55").await;
    f.tx(f.paypal, "2026-10-05", "Withdrawal", "-55").await;
    let repaid = f.tx(f.bank, "2026-10-06", REFUND, "55").await;
    // Money received and withdrawn the same day, with no purchase before.
    f.tx(f.paypal, "2026-10-15", "Example Buyer", "65").await;
    f.tx(f.paypal, "2026-10-15", "Withdrawal", "-65").await;
    let same_day = f.tx(f.bank, "2026-10-16", REFUND, "65").await;
    // The same, with a bank debit of that amount that is no copy: typed by hand, or a later
    // purchase's.
    f.tx(f.paypal, "2026-10-25", "Example Buyer", "75").await;
    f.tx(f.paypal, "2026-10-25", "Withdrawal", "-75").await;
    let typed_debit = f.tx(f.bank, "2026-10-26", REFUND, "75").await;
    f.row(f.bank, "2026-10-27", DEBIT, "-75", true).await;
    f.tx(f.paypal, "2026-10-01", "Example Buyer", "85").await;
    f.tx(f.paypal, "2026-10-01", "Withdrawal", "-85").await;
    let shared_debit = f.tx(f.bank, "2026-10-02", REFUND, "85").await;
    f.tx(f.paypal, "2026-10-05", "Shop K", "-85").await;
    f.tx(f.bank, "2026-10-06", DEBIT, "-85").await;
    // A credit 186 days after a purchase of the same amount is no refund.
    f.tx(f.paypal, "2026-05-10", "Shop I", "-60").await;
    f.tx(f.paypal, "2026-11-12", "Example Friend", "60").await;
    let late_credit = f.tx(f.bank, "2026-11-13", REFUND, "60").await;

    assert_eq!(f.run().await, 0);
    for (case, id) in [
        ("unmatched", unmatched),
        ("late", late),
        ("early", early),
        ("ambiguous", ambiguous),
        ("card", card),
        ("manual", manual),
        ("withdrawal", withdrawal),
        ("rival of a hand-categorised row", rival),
        ("rival of a typed row", typed_rival),
        ("credit past the refund delay", late_credit),
        ("repayment withdrawn", repaid),
        ("received and withdrawn the same day", same_day),
        ("same day, beside a typed debit", typed_debit),
        ("same day, beside a later purchase's debit", shared_debit),
    ] {
        assert!(!f.neutral(id).await, "{case}");
    }
}

#[tokio::test]
async fn categorising_the_bank_debit_by_hand_puts_it_back_in_the_budget() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-12.50").await;
    assert_eq!(f.run().await, 1);

    f.categorise_by_hand(debit).await;

    assert_eq!(f.run().await, 1);
    assert!(!f.neutral(debit).await);
}

#[tokio::test]
async fn the_debit_counts_again_once_its_paypal_account_is_hidden() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-12.50").await;
    assert_eq!(f.run().await, 1);

    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(f.paypal)
        .execute(f.db())
        .await
        .unwrap();

    assert_eq!(f.run().await, 1);
    assert!(!f.neutral(debit).await);
}

#[tokio::test]
async fn after_import_reaches_the_copies_of_a_longer_import() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-03-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-03-05", DEBIT, "-12.50").await;
    let later = epoch() + Days::new(1);

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        later,
        today(),
        later,
    )
    .await;
    assert!(!f.neutral(debit).await, "stored by an earlier import");

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        later,
    )
    .await;
    assert!(f.neutral(debit).await);
}

/// Pairing takes an old purchase with a credit, when an import brings one of the two: the bank debit
/// of that purchase counts again, whether an earlier sync or this import left it out.
#[tokio::test]
async fn a_long_import_gives_back_the_old_debit_of_a_purchase_pairing_took() {
    for left_out_before in [true, false] {
        let f = Fixture::new().await;
        let started = epoch() + Days::new(1);
        let (purchase_stored, credit_stored) = if left_out_before {
            (epoch(), started)
        } else {
            (started, epoch())
        };
        let debit = f.tx(f.bank, "2026-03-03", DEBIT, "-50").await;
        let mut ids = Vec::new();
        for (account, date, label, amount, stored) in [
            (
                f.paypal,
                "2026-03-02",
                "Example Merchant Ltd",
                -50,
                purchase_stored,
            ),
            (f.bank, "2026-03-04", "Example Transfer", 50, credit_stored),
        ] {
            let date = NaiveDate::from_str(date).unwrap();
            let row = NewTransaction::new(account, date, label, Decimal::from(amount));
            let row = transactions::insert(f.db(), &row, stored).await.unwrap();
            ids.push(row.id);
        }
        if left_out_before {
            picsou::db::query("UPDATE \"transaction\" SET budget_neutral = true WHERE id = $1")
                .bind(debit)
                .execute(f.db())
                .await
                .unwrap();
        }

        after_import(
            f.db(),
            &NoDividendClassifier,
            f.member,
            started,
            today(),
            started,
        )
        .await;

        let purchase = transactions::find_by_id_and_member(f.db(), ids[0], f.member)
            .await
            .unwrap()
            .unwrap();
        assert!(purchase.category_id.is_some(), "taken as a transfer leg");
        assert!(!f.neutral(debit).await, "{left_out_before}");
    }
}

/// Pairing would take the old purchase, and no later sync would give its debit back.
#[tokio::test]
async fn a_failed_paypal_pass_leaves_an_old_purchase_to_its_copy() {
    for first_fails in [true, false] {
        let f = Fixture::new().await;
        let started = epoch() + Days::new(1);
        let purchase = f
            .tx(f.paypal, "2026-03-02", "Example Merchant Ltd", "-50")
            .await;
        let debit = f.tx(f.bank, "2026-03-03", DEBIT, "-50").await;
        picsou::db::query("UPDATE \"transaction\" SET budget_neutral = true WHERE id = $1")
            .bind(debit)
            .execute(f.db())
            .await
            .unwrap();
        let date = NaiveDate::from_str("2026-03-04").unwrap();
        let credit = NewTransaction::new(f.bank, date, "Example Transfer", Decimal::from(50));
        transactions::insert(f.db(), &credit, started)
            .await
            .unwrap();
        // The first pass has this one to write.
        f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
            .await;
        let recent = f.tx(f.bank, "2026-11-04", DEBIT, "-12.50").await;
        let failing = if first_fails {
            format!(
                "NEW.budget_neutral AND EXISTS \
             (SELECT 1 FROM \"transaction\" WHERE id = {purchase} AND category_id IS NULL)"
            )
        } else {
            "OLD.budget_neutral AND NOT NEW.budget_neutral".to_owned()
        };
        fail_updates_when(f.db(), &failing).await;

        after_import(
            f.db(),
            &NoDividendClassifier,
            f.member,
            started,
            today(),
            started,
        )
        .await;

        let purchase = transactions::find_by_id_and_member(f.db(), purchase, f.member)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(purchase.category_id, None, "still the one counted");
        assert!(f.neutral(debit).await);
        assert_eq!(f.neutral(recent).await, !first_fails);
    }
}

/// Makes the updates of a transaction that meet the condition fail.
async fn fail_updates_when(db: &Db, condition: &str) {
    match db {
        Db::Postgres(pool) => {
            sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                "CREATE FUNCTION fail_updates() RETURNS trigger AS $$ BEGIN \
                 IF {condition} THEN RAISE EXCEPTION 'injected failure'; END IF; RETURN NEW; END; \
                 $$ LANGUAGE plpgsql; \
                 CREATE TRIGGER fail_updates BEFORE UPDATE ON \"transaction\" \
                 FOR EACH ROW EXECUTE FUNCTION fail_updates();"
            )))
            .execute(pool)
            .await
            .unwrap();
        }
        Db::Sqlite(sqlite) => {
            let sql = format!(
                "CREATE TRIGGER fail_updates BEFORE UPDATE ON \"transaction\" \
                 BEGIN SELECT RAISE(ABORT, 'injected failure') WHERE {condition}; END;"
            );
            sqlite
                .with_conn(move |conn| {
                    conn.execute_batch(&sql)?;
                    Ok(())
                })
                .unwrap();
        }
    }
}

#[tokio::test]
async fn another_members_paypal_account_takes_nothing_out_of_this_members_budget() {
    let f = Fixture::new().await;
    let other = f.app.create_managed_member("Other").await;
    let paypal = Fixture::account(f.db(), other, Some("PayPal")).await;
    f.tx(paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-12.50").await;

    assert_eq!(f.run().await, 0);
    leave_paypal_copies_out_of_budget(
        &mut f.db().pool_handle(),
        other,
        recent(today()),
        today(),
        |_| true,
    )
    .await
    .unwrap();
    assert!(!f.neutral(debit).await);
}

/// The bank's refund credit syncs before the PayPal refund: transfer pairing has meanwhile paired
/// it with the PayPal purchase. Once paired, a PayPal row takes no part, so the purchase is not
/// taken out of the budget a second time through its bank debit.
#[tokio::test]
async fn a_paypal_row_paired_as_a_transfer_takes_no_part() {
    let f = Fixture::new().await;
    let purchase = f
        .tx(f.paypal, "2026-11-01", "Example Merchant Ltd", "-50")
        .await;
    let debit = f.tx(f.bank, "2026-11-03", DEBIT, "-50").await;
    let credit = f.tx(f.bank, "2026-11-04", REFUND, "50").await;
    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;
    assert!(!f.neutral(debit).await, "after the first sync");
    f.tx(f.paypal, "2026-11-03", "Example Merchant Ltd", "50")
        .await;

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;

    let purchase = transactions::find_by_id_and_member(f.db(), purchase, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(
        purchase.category_id.is_some(),
        "the purchase is a transfer leg"
    );
    assert!(!f.neutral(debit).await);
    assert!(!f.neutral(credit).await);
}

#[tokio::test]
async fn a_purchase_on_another_paypal_account_makes_no_refund() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-10-01", "Example Merchant Ltd", "-50")
        .await;
    let other = Fixture::account(f.db(), f.member, Some("PayPal")).await;
    f.tx(other, "2026-11-01", "Example Friend", "50").await;
    let withdrawal = f.tx(other, "2026-11-05", "Withdrawal", "-50").await;
    let credit = f.tx(f.bank, "2026-11-06", REFUND, "50").await;

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;

    assert!(!f.neutral(credit).await);
    let withdrawal = transactions::find_by_id_and_member(f.db(), withdrawal, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(withdrawal.category_id.is_some(), "paired as a transfer");
}

#[tokio::test]
async fn a_bank_row_paired_as_a_transfer_is_no_copy() {
    let f = Fixture::new().await;
    // Money put on PayPal from the bank, paired as a transfer before the purchase synced.
    f.tx(f.paypal, "2026-11-02", "Top-up", "50").await;
    let top_up = f.tx(f.bank, "2026-11-02", DEBIT, "-50").await;
    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;
    f.tx(f.paypal, "2026-11-01", "Example Merchant Ltd", "-50")
        .await;

    after_import(
        f.db(),
        &NoDividendClassifier,
        f.member,
        epoch(),
        today(),
        epoch(),
    )
    .await;

    assert!(!f.neutral(top_up).await);
}

#[tokio::test]
async fn recategorizing_gives_back_the_bank_debit_of_a_purchase_pairing_took() {
    let f = Fixture::new().await;
    // A June purchase whose bank debit left the budget at a June sync.
    let purchase = f
        .tx(f.paypal, "2026-06-01", "Example Merchant Ltd", "-40")
        .await;
    let debit = f.tx(f.bank, "2026-06-03", DEBIT, "-40").await;
    let june = NaiveDate::from_ymd_opt(2026, 6, 10).unwrap();
    assert_eq!(
        leave_paypal_copies_out_of_budget(
            &mut f.db().pool_handle(),
            f.member,
            recent(june),
            june,
            |_| true
        )
        .await
        .unwrap()
        .changed,
        1
    );
    // In November, a credit that pairing over the whole history takes with the purchase.
    f.tx(f.bank, "2026-06-02", "Example Transfer", "40").await;
    f.app
        .clock
        .set(Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, 0).unwrap());

    let r = f
        .app
        .login(ADMIN_USERNAME, ADMIN_PASSWORD)
        .await
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    let purchase = transactions::find_by_id_and_member(f.db(), purchase, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(purchase.category_id.is_some(), "paired as a transfer");
    assert!(!f.neutral(debit).await);
}

#[tokio::test]
async fn a_recategorization_that_cannot_give_a_debit_back_leaves_its_purchase_alone() {
    let f = Fixture::new().await;
    let purchase = f
        .tx(f.paypal, "2025-03-01", "Example Merchant Ltd", "-40")
        .await;
    let debit = f.tx(f.bank, "2025-03-02", DEBIT, "-40").await;
    f.tx(f.bank, "2025-03-03", "Example Transfer", "40").await;
    fail_updates_when(f.db(), "OLD.budget_neutral AND NOT NEW.budget_neutral").await;
    f.app
        .clock
        .set(Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, 0).unwrap());

    let r = f
        .app
        .login(ADMIN_USERNAME, ADMIN_PASSWORD)
        .await
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    let purchase = transactions::find_by_id_and_member(f.db(), purchase, f.member)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(purchase.category_id, None, "still the one counted");
    assert!(f.neutral(debit).await);
}

#[tokio::test]
async fn recategorizing_pairs_no_old_bank_copy() {
    let f = Fixture::new().await;
    let savings = Fixture::account(f.db(), f.member, Some("Synthetic Bank")).await;
    // Older than any sync window: never processed.
    f.tx(f.paypal, "2025-03-01", "Example Merchant Ltd", "-40")
        .await;
    let debit = f.tx(f.bank, "2025-03-05", DEBIT, "-40").await;
    let credit = f.tx(savings, "2025-03-07", "Example Transfer", "40").await;
    f.app
        .clock
        .set(Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, 0).unwrap());

    let r = f
        .app
        .login(ADMIN_USERNAME, ADMIN_PASSWORD)
        .await
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    assert!(f.neutral(debit).await);
    let credit = transactions::find_by_id_and_member(f.db(), credit, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(credit.category_id.is_none(), "not paired with the copy");
}

#[tokio::test]
async fn recategorizing_categorizes_a_bank_debit_the_pass_gives_back() {
    let f = Fixture::new().await;
    f.tx(f.paypal, "2026-11-02", "Example Merchant Ltd", "-12.50")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-12.50").await;
    assert_eq!(f.run().await, 1);
    picsou::db::query("UPDATE account SET hidden = true WHERE id = $1")
        .bind(f.paypal)
        .execute(f.db())
        .await
        .unwrap();
    f.app
        .clock
        .set(Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, 0).unwrap());
    let client = f.app.login(ADMIN_USERNAME, ADMIN_PASSWORD).await;
    let r = client
        .post("/api/categories")
        .json(&json!({"name": "Shopping", "kind": "EXPENSE", "parentId": null}))
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    let shopping = r.json()["id"].as_i64().unwrap();
    let r = client
        .post("/api/categorization-rules")
        .json(&json!({"matchType": "KEYWORD", "pattern": "paypal europe", "categoryId": shopping}))
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());

    let r = client
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    let debit = transactions::find_by_id_and_member(f.db(), debit, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(!debit.budget_neutral);
    assert_eq!(debit.category_id, Some(shopping));
}

#[tokio::test]
async fn a_rule_that_makes_a_paypal_row_a_transfer_gives_its_bank_row_back_before_pairing() {
    let f = Fixture::new().await;
    let savings = Fixture::account(f.db(), f.member, Some("Synthetic Bank")).await;
    f.tx(f.paypal, "2026-11-02", "Example Wallet Move", "-40")
        .await;
    let debit = f.tx(f.bank, "2026-11-04", DEBIT, "-40").await;
    assert_eq!(f.run().await, 1);
    // A credit the PayPal row and its bank row both pair with: a rival once the debit counts.
    let credit = f.tx(savings, "2026-11-05", "Example Transfer", "40").await;
    f.app
        .clock
        .set(Utc.with_ymd_and_hms(2026, 11, 14, 10, 0, 0).unwrap());
    let client = f.app.login(ADMIN_USERNAME, ADMIN_PASSWORD).await;
    // Seeds the default categories, the internal transfer one pairing assigns among them.
    assert_eq!(client.get("/api/categories").send().await.status, 200);
    let r = client
        .post("/api/categories")
        .json(&json!({"name": "Move", "kind": "TRANSFER", "parentId": null}))
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());
    let r = client
        .post("/api/categorization-rules")
        .json(&json!({"matchType": "KEYWORD", "pattern": "wallet move", "categoryId": r.json()["id"]}))
        .send()
        .await;
    assert_eq!(r.status, 201, "{}", r.text());

    let r = client
        .post("/api/categorization-rules/recategorize")
        .send()
        .await;
    assert_eq!(r.status, 200);

    assert!(!f.neutral(debit).await);
    let credit = transactions::find_by_id_and_member(f.db(), credit, f.member)
        .await
        .unwrap()
        .unwrap();
    assert!(credit.category_id.is_none(), "two candidates: not paired");
}
