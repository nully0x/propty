use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, MembershipId, Role, UserId, WorkspaceId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, role, scope};
use crate::domain::{Membership, Scope, Workspace};
use crate::ports::inbound::MembershipView;
use crate::ports::outbound::WorkspaceRepository;

#[derive(FromRow)]
struct WorkspaceRow {
    id: Uuid,
    name: String,
    slug: String,
    created_by: Uuid,
    owner_role: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<WorkspaceRow> for Workspace {
    type Error = AppError;

    fn try_from(row: WorkspaceRow) -> Result<Self, Self::Error> {
        Ok(Workspace {
            id: WorkspaceId(row.id),
            name: row.name,
            slug: row.slug,
            created_by: UserId(row.created_by),
            owner_role: role(&row.owner_role)?,
            created_at: row.created_at,
        })
    }
}

#[derive(FromRow)]
struct MembershipViewRow {
    membership_id: Uuid,
    role: String,
    scope_type: String,
    scope_id: Option<Uuid>,
    workspace_id: Uuid,
    name: String,
    slug: String,
    created_by: Uuid,
    owner_role: String,
    created_at: DateTime<Utc>,
}

impl TryFrom<MembershipViewRow> for MembershipView {
    type Error = AppError;

    fn try_from(row: MembershipViewRow) -> Result<Self, Self::Error> {
        Ok(MembershipView {
            membership_id: MembershipId(row.membership_id),
            workspace: Workspace {
                id: WorkspaceId(row.workspace_id),
                name: row.name,
                slug: row.slug,
                created_by: UserId(row.created_by),
                owner_role: role(&row.owner_role)?,
                created_at: row.created_at,
            },
            role: role(&row.role)?,
            scope: scope(&row.scope_type, row.scope_id)?,
        })
    }
}

#[async_trait]
impl WorkspaceRepository for PgTx {
    async fn find_workspace(&mut self, id: WorkspaceId) -> Result<Option<Workspace>, AppError> {
        let row = sqlx::query_as::<_, WorkspaceRow>(
            "select id, name, slug, created_by, owner_role::text as owner_role, created_at from workspaces where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?;
        row.map(TryInto::try_into).transpose()
    }

    async fn create_workspace(&mut self, workspace: &Workspace) -> Result<(), AppError> {
        sqlx::query(
            "insert into workspaces (id, name, slug, created_by, owner_role, created_at)
             values ($1, $2, $3, $4, $5::membership_role, $6)",
        )
        .bind(workspace.id.0)
        .bind(&workspace.name)
        .bind(&workspace.slug)
        .bind(workspace.created_by.0)
        .bind(workspace.owner_role.as_str())
        .bind(workspace.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn memberships_with_workspaces(
        &mut self,
        user: UserId,
    ) -> Result<Vec<MembershipView>, AppError> {
        let rows: Vec<MembershipViewRow> = sqlx::query_as(
            "select m.id as membership_id, m.role::text as role, m.scope_type::text as scope_type, m.scope_id,
                    w.id as workspace_id, w.name, w.slug, w.created_by, w.owner_role::text as owner_role, w.created_at
             from memberships m join workspaces w on w.id = m.workspace_id
             where m.user_id = $1
             order by w.created_at, w.slug",
        )
        .bind(user.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn roles_in(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
    ) -> Result<Vec<Role>, AppError> {
        let texts: Vec<String> = sqlx::query_scalar(
            "select role::text as role from memberships where workspace_id = $1 and user_id = $2",
        )
        .bind(workspace.0)
        .bind(user.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        texts.iter().map(|text| role(text)).collect()
    }

    async fn roles_covering(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        target: Scope,
    ) -> Result<Vec<Role>, AppError> {
        let texts: Vec<String> = sqlx::query_scalar(
            "select role::text as role from memberships
             where workspace_id = $1 and user_id = $2
               and ((scope_type = 'workspace' and scope_id is null)
                    or (scope_type = $3::scope_type and scope_id = $4))",
        )
        .bind(workspace.0)
        .bind(user.0)
        .bind(target.scope_type.as_str())
        .bind(target.scope_id.map(|id| id.0))
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        texts.iter().map(|text| role(text)).collect()
    }

    async fn has_membership(
        &mut self,
        workspace: WorkspaceId,
        user: UserId,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError> {
        sqlx::query_scalar(
            "select exists (
                 select 1 from memberships
                 where workspace_id = $1 and user_id = $2 and role = $3::membership_role
                   and scope_type = $4::scope_type and scope_id is not distinct from $5
             )",
        )
        .bind(workspace.0)
        .bind(user.0)
        .bind(role.as_str())
        .bind(scope.scope_type.as_str())
        .bind(scope.scope_id.map(|id| id.0))
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)
    }

    async fn scope_members(
        &mut self,
        workspace: WorkspaceId,
        role: Role,
        scope: Scope,
    ) -> Result<Vec<UserId>, AppError> {
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "select user_id from memberships
             where workspace_id = $1 and role = $2::membership_role
               and scope_type = $3::scope_type and scope_id is not distinct from $4
             order by user_id",
        )
        .bind(workspace.0)
        .bind(role.as_str())
        .bind(scope.scope_type.as_str())
        .bind(scope.scope_id.map(|id| id.0))
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(ids.into_iter().map(UserId).collect())
    }

    async fn add_membership(&mut self, membership: &Membership) -> Result<(), AppError> {
        sqlx::query(
            "insert into memberships (id, workspace_id, user_id, role, scope_type, scope_id, invited_by, created_at)
             values ($1, $2, $3, $4::membership_role, $5::scope_type, $6, $7, $8)",
        )
        .bind(membership.id.0)
        .bind(membership.workspace_id.0)
        .bind(membership.user_id.0)
        .bind(membership.role.as_str())
        .bind(membership.scope.scope_type.as_str())
        .bind(membership.scope.scope_id.map(|id| id.0))
        .bind(membership.invited_by.map(|id| id.0))
        .bind(membership.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
