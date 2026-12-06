use super::*;
use crate::testing::TestApp;
use rust_decimal::Decimal;

#[tokio::test]
async fn repeat_sync_reuses_accounts_and_rejects_stale_session_writes() {
    let app = TestApp::with_admin().await;
    let member = app.create_managed_member("Yomoni fixture").await;
    let state = &app.state;
    let token = state.crypto.encrypt("synthetic-refresh").unwrap();
    let id = uuid::Uuid::from_u128(7);
    let mut contract = client::Snapshot {
        id,
        total: Decimal::TEN,
        invested: Decimal::ONE,
        supports: vec![client::Support {
            isin: "FR0000120271".into(),
            label: "Synthetic holding".into(),
            date: chrono::NaiveDate::from_ymd_opt(2026, 1, 2).unwrap(),
            number_of_shares: Decimal::ONE,
            share_price: Decimal::TEN,
            outstanding: Decimal::TEN,
        }],
    };
    let first = commit(state, member, None, &token, std::slice::from_ref(&contract))
        .await
        .unwrap();
    assert_eq!(first.0["contracts"], 1);
    let previous = session(&state.db, member).await.unwrap().unwrap();
    assert_ne!(previous.refresh_token, "synthetic-refresh");
    contract.total = Decimal::new(12, 0);
    contract.supports[0].outstanding = contract.total;
    contract.supports[0].share_price = contract.total;
    let second = commit(
        state,
        member,
        Some(&previous),
        &token,
        std::slice::from_ref(&contract),
    )
    .await
    .unwrap();
    assert_eq!(second.0["contracts"], 1);
    assert!(matches!(
        commit(state, member, Some(&previous), &token, &[]).await,
        Err(AppError::Status {
            status: StatusCode::CONFLICT,
            ..
        })
    ));
    let account =
        accounts::find_by_external_id_and_member(&state.db, &format!("yomoni_life_{id}"), member)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(account.current_balance, contract.total);
    assert_eq!(account.provider_invested_eur, Some(contract.invested));
    let saved = holdings::find_by_account(&state.db, account.id)
        .await
        .unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].provider_value_eur, Some(contract.total));
}
