//! Integration tests of the sync module, one file per connector.

mod enable_banking;
mod exchanges;
mod finary;
mod ibkr;
mod louve;
mod member_sync;
mod simplefin;

async fn rule(app: &picsou::testing::TestApp, member: i64, kind: &str, pattern: &str) -> i64 {
    let category = picsou::ledger::categorize::categories_by_slug(
        &app.state.db,
        member,
        app.state.clock.now(),
    )
    .await
    .unwrap()["courses"]
        .id;
    picsou::db::query(
        "INSERT INTO categorization_rule (member_id, match_type, pattern, category_id, priority) \
         VALUES ($1, $4, $2, $3, 0)",
    )
    .bind(member)
    .bind(pattern)
    .bind(category)
    .bind(kind)
    .execute(&app.state.db)
    .await
    .unwrap();
    category
}
mod wallets;
mod wise;
mod yomoni;
