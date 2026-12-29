use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post, put};
use axum::{Extension, Router};

use crate::adapters::http::handlers;
use crate::adapters::http::handlers::{CREATE_UPDATE_BODY_LIMIT, UPLOAD_BODY_LIMIT};
use crate::ports::inbound::ProjectsUseCases;
use crate::ports::outbound::SessionResolver;

/// The routing table for `/api/v1/projects`. Wiring only.
pub fn router(projects: Arc<dyn ProjectsUseCases>, sessions: Arc<dyn SessionResolver>) -> Router {
    Router::new()
        .route(
            "/workspaces/{workspace_id}",
            post(handlers::create_project).get(handlers::list_projects),
        )
        .route(
            "/{project_id}",
            get(handlers::get_project).patch(handlers::update_project),
        )
        .route(
            "/{project_id}/milestones",
            post(handlers::create_milestone).get(handlers::list_milestones),
        )
        .route(
            "/{project_id}/milestones/{milestone_id}",
            patch(handlers::update_milestone),
        )
        .route(
            "/{project_id}/milestones/order",
            put(handlers::reorder_milestones),
        )
        .route(
            "/{project_id}/updates",
            post(handlers::create_progress_update)
                .layer(DefaultBodyLimit::max(CREATE_UPDATE_BODY_LIMIT))
                .get(handlers::list_progress_updates),
        )
        .route(
            "/{project_id}/updates/{update_id}/media",
            post(handlers::attach_media).layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/media/{media_id}/download", get(handlers::download_media))
        .route("/media/{media_id}", delete(handlers::delete_media))
        .layer(Extension(sessions))
        .with_state(projects)
}
