use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::{Extension, Router};

use crate::adapters::http::handlers;
use crate::ports::inbound::AssetsUseCases;
use crate::ports::outbound::SessionResolver;

/// The routing table for `/api/v1/assets`. Wiring only.
pub fn router(assets: Arc<dyn AssetsUseCases>, sessions: Arc<dyn SessionResolver>) -> Router {
    Router::new()
        .route("/handover/{project_id}", post(handlers::handover_project))
        .route(
            "/workspaces/{workspace_id}/external",
            post(handlers::create_external_asset),
        )
        .route("/workspaces/{workspace_id}", get(handlers::list_assets))
        .route(
            "/workspaces/{workspace_id}/import",
            post(handlers::import_assets).layer(DefaultBodyLimit::max(handlers::IMPORT_BODY_LIMIT)),
        )
        .route(
            "/workspaces/{workspace_id}/import/{batch_id}/commit",
            post(handlers::commit_import),
        )
        .route(
            "/workspaces/{workspace_id}/imports",
            get(handlers::list_imports),
        )
        .route(
            "/imports/{batch_id}/download",
            get(handlers::download_import),
        )
        .route(
            "/projects/{project_id}/asset",
            get(handlers::get_project_asset),
        )
        .route(
            "/{asset_id}",
            get(handlers::get_asset).patch(handlers::update_asset),
        )
        .route(
            "/{asset_id}/documents",
            post(handlers::upload_document)
                .layer(DefaultBodyLimit::max(handlers::DOCUMENT_BODY_LIMIT))
                .get(handlers::list_documents),
        )
        .route(
            "/documents/{document_id}",
            axum::routing::delete(handlers::delete_document),
        )
        .route(
            "/documents/{document_id}/download",
            get(handlers::download_document),
        )
        .layer(Extension(sessions))
        .with_state(assets)
}
