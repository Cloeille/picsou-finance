//! Accounts, dashboard, history, analysis, logos, securities (track T2).

pub mod analysis;
pub mod classification;
pub mod connection;
pub mod crowdfunding_loans;
pub mod dashboard;
pub mod dto;
pub mod history;
pub mod holdings;
pub mod institution_logo;
pub mod instrument_logo;
pub mod jdecimal;
pub mod meta;
pub mod ownership;
pub mod positions;
pub mod price_alias;
pub mod query;
pub mod realized_pnl;
pub mod scale;
pub mod seams;
pub mod security;
pub mod service;
pub mod tracked_fund;
pub mod validation;

pub use seams::Seams;

use crate::routes::Routes;

pub fn register(routes: &mut Routes) {
    holdings::register(routes);
    classification::register(routes);
    price_alias::register(routes);
    analysis::register(routes);
    security::register(routes);
    instrument_logo::register(routes);
    institution_logo::register(routes);
    positions::register(routes);
    realized_pnl::register(routes);
    crowdfunding_loans::register(routes);
    routes
        .get("/api/accounts", service::find_all)
        .post("/api/accounts", service::create)
        .get("/api/accounts/deleted", connection::list_deleted_accounts)
        .put("/api/accounts/display-order", service::set_display_order)
        .get("/api/accounts/{id}", service::find_by_id)
        .put("/api/accounts/{id}", service::update)
        .put("/api/accounts/{id}/visibility", service::set_hidden)
        .put("/api/accounts/{id}/display", service::set_collapsed)
        .put("/api/accounts/{id}/pinned", service::set_pinned)
        .get("/api/accounts/{id}/history", service::get_history)
        .post("/api/accounts/{id}/history", service::add_snapshot)
        .get("/api/accounts/{id}/transactions", service::get_transactions)
        .post("/api/accounts/{id}/transactions", service::add_transaction)
        .post(
            "/api/accounts/{id}/transactions/merge",
            service::merge_transactions,
        )
        .get(
            "/api/accounts/{id}/transaction-conflicts",
            service::get_import_conflicts,
        )
        .post(
            "/api/accounts/{id}/transaction-conflicts/{conflictId}/resolve",
            service::resolve_import_conflict,
        )
        .put(
            "/api/accounts/{id}/transactions/{txId}",
            service::update_transaction,
        )
        .delete(
            "/api/accounts/{id}/transactions/{txId}",
            service::delete_transaction,
        )
        .put("/api/accounts/{id}/real-estate", meta::update_real_estate)
        .put("/api/accounts/{id}/debt", meta::update_debt)
        .get("/api/accounts/{id}/loan-summary", meta::loan_summary)
        .put("/api/accounts/{id}/scpi", meta::update_scpi)
        .post(
            "/api/accounts/{id}/valuation/refresh",
            meta::refresh_valuation,
        )
        .get(
            "/api/accounts/{id}/deletion-impact",
            connection::deletion_impact,
        )
        .delete("/api/accounts/{id}", connection::delete_account)
        .post("/api/accounts/{id}/restore", connection::restore_account)
        .get("/api/accounts/{id}/ownership", ownership::get_ownership)
        .put("/api/accounts/{id}/ownership", ownership::replace_ownership)
        .get("/api/dashboard", dashboard::get_dashboard)
        .get("/api/history", history::get_history)
        .get("/api/history/pnl", history::get_pnl)
        .get("/api/history/net-worth/intraday", history::get_intraday);
}
