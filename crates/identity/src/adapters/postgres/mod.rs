mod invitation_repo;
mod session_repo;
mod user_repo;
mod workspace_repo;

use anyhow::anyhow;
use async_trait::async_trait;
use propty_core::{AppError, Role, ScopeId, ScopeType};
use sqlx::Transaction as SqlxTransaction;
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::domain::{InvitationStatus, Scope};
use crate::ports::outbound::{Transaction, Transactor};

/// Opens one database transaction per unit of work.
pub struct Postgres {
    pool: PgPool,
}

impl Postgres {
    pub fn new(pool: PgPool) -> Self {
        Postgres { pool }
    }
}

#[async_trait]
impl Transactor for Postgres {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError> {
        let tx = self.pool.begin().await.map_err(db_error)?;
        Ok(Box::new(PgTx { tx }))
    }
}

/// All four repositories over one SQLx transaction. Dropping it without
/// `commit` rolls back everything the workflow wrote.
pub struct PgTx {
    pub(super) tx: SqlxTransaction<'static, sqlx::Postgres>,
}

// Constraint violations keep their meaning; everything else is internal,
// so the client never sees SQL or constraint names.
pub(super) fn db_error(error: sqlx::Error) -> AppError {
    match &error {
        sqlx::Error::RowNotFound => AppError::NotFound("record".into()),
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("a record with these values already exists".into())
        }
        sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
            AppError::NotFound("referenced record".into())
        }
        _ => AppError::Internal(anyhow::Error::new(error)),
    }
}

pub(super) fn role(text: &str) -> Result<Role, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown role {text:?}")))
}

pub(super) fn scope(scope_type: &str, scope_id: Option<Uuid>) -> Result<Scope, AppError> {
    let scope_type = scope_type
        .parse::<ScopeType>()
        .map_err(|_| AppError::Internal(anyhow!("unknown scope type {scope_type:?}")))?;
    Ok(Scope {
        scope_type,
        scope_id: scope_id.map(ScopeId),
    })
}

pub(super) fn status(text: &str) -> Result<InvitationStatus, AppError> {
    match text {
        "pending" => Ok(InvitationStatus::Pending),
        "accepted" => Ok(InvitationStatus::Accepted),
        "revoked" => Ok(InvitationStatus::Revoked),
        _ => Err(AppError::Internal(anyhow!(
            "unknown invitation status {text:?}"
        ))),
    }
}

#[async_trait]
impl Transaction for PgTx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        let PgTx { tx } = *self;
        tx.commit().await.map_err(db_error)
    }
}
