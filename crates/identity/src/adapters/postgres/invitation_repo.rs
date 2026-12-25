use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, InvitationId, Role, UserId, WorkspaceId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, role, scope, status};
use crate::domain::{Invitation, Scope};
use crate::ports::outbound::InvitationRepository;

#[derive(FromRow)]
struct InvitationRow {
    id: Uuid,
    workspace_id: Uuid,
    email: String,
    role: String,
    scope_type: String,
    scope_id: Option<Uuid>,
    invited_by: Uuid,
    token_hash: String,
    status: String,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
}

impl TryFrom<InvitationRow> for Invitation {
    type Error = AppError;

    fn try_from(row: InvitationRow) -> Result<Self, Self::Error> {
        Ok(Invitation {
            id: InvitationId(row.id),
            workspace_id: WorkspaceId(row.workspace_id),
            email: row.email,
            role: role(&row.role)?,
            scope: scope(&row.scope_type, row.scope_id)?,
            invited_by: UserId(row.invited_by),
            token_hash: row.token_hash,
            status: status(&row.status)?,
            expires_at: row.expires_at,
            created_at: row.created_at,
        })
    }
}

#[async_trait]
impl InvitationRepository for PgTx {
    async fn create_invitation(&mut self, invitation: &Invitation) -> Result<(), AppError> {
        sqlx::query(
            "insert into invitations (id, workspace_id, email, role, scope_type, scope_id, invited_by, token_hash, status, expires_at, created_at)
             values ($1, $2, $3, $4::membership_role, $5::scope_type, $6, $7, $8, $9::invitation_status, $10, $11)",
        )
        .bind(invitation.id.0)
        .bind(invitation.workspace_id.0)
        .bind(&invitation.email)
        .bind(invitation.role.as_str())
        .bind(invitation.scope.scope_type.as_str())
        .bind(invitation.scope.scope_id.map(|id| id.0))
        .bind(invitation.invited_by.0)
        .bind(&invitation.token_hash)
        .bind("pending")
        .bind(invitation.expires_at)
        .bind(invitation.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_invitation(&mut self, id: InvitationId) -> Result<Option<Invitation>, AppError> {
        sqlx::query_as::<_, InvitationRow>(
            "select id, workspace_id, email, role::text as role, scope_type::text as scope_type, scope_id,
                    invited_by, token_hash, status::text as status, expires_at, created_at
             from invitations where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(TryInto::try_into)
        .transpose()
    }

    async fn find_invitation_by_token(
        &mut self,
        token_hash: &str,
    ) -> Result<Option<Invitation>, AppError> {
        sqlx::query_as::<_, InvitationRow>(
            "select id, workspace_id, email, role::text as role, scope_type::text as scope_type, scope_id,
                    invited_by, token_hash, status::text as status, expires_at, created_at
             from invitations where token_hash = $1",
        )
        .bind(token_hash)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(TryInto::try_into)
        .transpose()
    }

    async fn pending_invitations(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Invitation>, AppError> {
        let rows: Vec<InvitationRow> = sqlx::query_as(
            "select id, workspace_id, email, role::text as role, scope_type::text as scope_type, scope_id,
                    invited_by, token_hash, status::text as status, expires_at, created_at
             from invitations where workspace_id = $1 and status = 'pending'
             order by created_at, email",
        )
        .bind(workspace.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn has_pending(
        &mut self,
        workspace: WorkspaceId,
        email: &str,
        role: Role,
        scope: Scope,
    ) -> Result<bool, AppError> {
        sqlx::query_scalar(
            "select exists (
                 select 1 from invitations
                 where workspace_id = $1 and email = $2 and role = $3::membership_role
                   and scope_type = $4::scope_type and scope_id is not distinct from $5 and status = 'pending'
             )",
        )
        .bind(workspace.0)
        .bind(email)
        .bind(role.as_str())
        .bind(scope.scope_type.as_str())
        .bind(scope.scope_id.map(|id| id.0))
        .fetch_one(&mut *self.tx)
        .await
        .map_err(db_error)
    }

    async fn mark_accepted(&mut self, id: InvitationId) -> Result<(), AppError> {
        let updated = sqlx::query(
            "update invitations set status = 'accepted' where id = $1 and status = 'pending'",
        )
        .bind(id.0)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::NotFound("invitation".into()));
        }
        Ok(())
    }

    async fn mark_revoked(&mut self, id: InvitationId) -> Result<(), AppError> {
        let updated = sqlx::query(
            "update invitations set status = 'revoked' where id = $1 and status = 'pending'",
        )
        .bind(id.0)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if updated.rows_affected() != 1 {
            return Err(AppError::NotFound("invitation".into()));
        }
        Ok(())
    }
}
