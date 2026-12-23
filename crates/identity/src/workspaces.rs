use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use chrono::{DateTime, Utc};
use propty_core::extract::{Json, Path};
use propty_core::{AppError, AppState};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::CurrentUser;

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type, Serialize, Deserialize)]
#[sqlx(type_name = "membership_role", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Developer,
    Client,
    PropertyManager,
    Tenant,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub created_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow, Serialize)]
pub struct WorkspaceWithRole {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub workspace: Workspace,
    pub role: Role,
}

#[derive(sqlx::FromRow, Serialize)]
pub struct Member {
    pub user_id: Uuid,
    pub email: String,
    pub full_name: String,
    pub role: Role,
    pub created_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct CreateWorkspaceRequest {
    pub name: String,
    pub slug: String,
}

pub async fn create(
    current: CurrentUser,
    State(state): State<AppState>,
    Json(request): Json<CreateWorkspaceRequest>,
) -> Result<(StatusCode, Json<Workspace>), AppError> {
    let name = validate_name(&request.name)?;
    let slug = validate_slug(&request.slug)?;
    let taken: Option<Uuid> = sqlx::query_scalar("select id from workspaces where slug = $1")
        .bind(&slug)
        .fetch_optional(&state.db)
        .await?;
    if taken.is_some() {
        return Err(AppError::Conflict("slug already in use".into()));
    }

    let workspace = Workspace {
        id: Uuid::new_v4(),
        name,
        slug,
        created_at: Utc::now(),
    };
    let mut tx = state.db.begin().await?;
    sqlx::query("insert into workspaces (id, name, slug, created_by, created_at) values ($1, $2, $3, $4, $5)")
        .bind(workspace.id)
        .bind(&workspace.name)
        .bind(&workspace.slug)
        .bind(current.user.id)
        .bind(workspace.created_at)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "insert into memberships (workspace_id, user_id, role) values ($1, $2, 'developer')",
    )
    .bind(workspace.id)
    .bind(current.user.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok((StatusCode::CREATED, Json(workspace)))
}

pub async fn list(
    current: CurrentUser,
    State(state): State<AppState>,
) -> Result<Json<Vec<WorkspaceWithRole>>, AppError> {
    let rows = sqlx::query_as::<_, WorkspaceWithRole>(
        "select w.id, w.name, w.slug, w.created_at, m.role
         from workspaces w join memberships m on m.workspace_id = w.id
         where m.user_id = $1
         order by w.created_at, w.slug",
    )
    .bind(current.user.id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub async fn members(
    current: CurrentUser,
    State(state): State<AppState>,
    Path(workspace): Path<Uuid>,
) -> Result<Json<Vec<Member>>, AppError> {
    require_member(&state.db, workspace, current.user.id).await?;
    let rows = sqlx::query_as::<_, Member>(
        "select u.id as user_id, u.email, u.full_name, m.role, m.created_at
         from memberships m join users u on u.id = m.user_id
         where m.workspace_id = $1
         order by m.created_at, u.email",
    )
    .bind(workspace)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows))
}

pub(crate) async fn require_member(
    db: &PgPool,
    workspace: Uuid,
    user: Uuid,
) -> Result<Role, AppError> {
    sqlx::query_scalar::<_, Role>(
        "select role from memberships where workspace_id = $1 and user_id = $2",
    )
    .bind(workspace)
    .bind(user)
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFound("workspace".into()))
}

pub(crate) async fn require_developer(
    db: &PgPool,
    workspace: Uuid,
    user: Uuid,
) -> Result<(), AppError> {
    if require_member(db, workspace, user).await? != Role::Developer {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

pub fn validate_name(raw: &str) -> Result<String, AppError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(AppError::BadRequest(
            "name must be 1 to 100 characters".into(),
        ));
    }
    Ok(name.to_owned())
}

pub fn validate_slug(raw: &str) -> Result<String, AppError> {
    let plain = |group: &str| {
        !group.is_empty()
            && group
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    };
    if !(3..=32).contains(&raw.len()) || !raw.split('-').all(plain) {
        return Err(AppError::BadRequest(
            "slug must be 3 to 32 characters: a-z, 0-9, and single hyphens".into(),
        ));
    }
    Ok(raw.to_owned())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/workspaces", get(list).post(create))
        .route("/workspaces/{id}/members", get(members))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_is_3_to_32_lowercase_groups_joined_by_single_hyphens() {
        for good in ["abc", "a1-b2-c3", "1234567890123456789012345678901a"] {
            assert_eq!(validate_slug(good).expect("valid slug"), good);
        }

        let bad = [
            "ab", "-abc", "abc-", "a--b", "Acme", "ac me", "ac_me", "a.b",
        ];
        for bad in bad {
            assert!(validate_slug(bad).is_err(), "{bad:?}");
        }
        assert!(validate_slug(&"a".repeat(33)).is_err());
    }

    #[test]
    fn name_is_trimmed_and_1_to_100_characters() {
        assert_eq!(
            validate_name("  Acme Homes ").expect("valid name"),
            "Acme Homes"
        );
        assert!(validate_name("   ").is_err());
        assert!(validate_name(&"a".repeat(101)).is_err());
    }
}
