use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, patch, post};
use axum::{Extension, Router};

use crate::adapters::http::handlers;
use crate::ports::inbound::LedgerUseCases;
use crate::ports::outbound::SessionResolver;

/// The routing table for `/api/v1/ledger`. Wiring only.
pub fn router(ledger: Arc<dyn LedgerUseCases>, sessions: Arc<dyn SessionResolver>) -> Router {
    Router::new()
        .route(
            "/projects/{project_id}/summary",
            get(handlers::get_budget_summary),
        )
        .route(
            "/projects/{project_id}/audit-pack",
            get(handlers::get_audit_pack),
        )
        .route(
            "/projects/{project_id}/transactions",
            post(handlers::log_transaction)
                .layer(DefaultBodyLimit::max(handlers::PROOF_BODY_LIMIT))
                .get(handlers::list_transactions),
        )
        .route(
            "/transactions/{transaction_id}",
            get(handlers::get_transaction),
        )
        .route(
            "/transactions/{transaction_id}/verify",
            post(handlers::verify_transaction),
        )
        .route(
            "/transactions/{transaction_id}/dispute",
            post(handlers::dispute_transaction),
        )
        .route(
            "/transactions/{transaction_id}/resubmit",
            patch(handlers::resubmit_transaction)
                .layer(DefaultBodyLimit::max(handlers::PROOF_BODY_LIMIT)),
        )
        .route(
            "/transactions/{transaction_id}/void",
            post(handlers::void_transaction),
        )
        .route("/transactions/{transaction_id}/proof", get(handlers::proof))
        .layer(Extension(sessions))
        .with_state(ledger)
}
