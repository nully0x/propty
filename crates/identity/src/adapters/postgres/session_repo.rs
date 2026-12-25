use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, SessionId, UserId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error};
use crate::domain::Session;
use crate::ports::outbound::SessionRepository;

#[derive(FromRow)]
struct SessionRow {
    id: Uuid,
    user_id: Uuid,
    token_hash: String,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
}

impl From<SessionRow> for Session {
    fn from(row: SessionRow) -> Self {
        Session {
            id: SessionId(row.id),
            user_id: UserId(row.user_id),
            token_hash: row.token_hash,
            created_at: row.created_at,
            expires_at: row.expires_at,
        }
    }
}

#[async_trait]
impl SessionRepository for PgTx {
    async fn create_session(&mut self, session: &Session) -> Result<(), AppError> {
        sqlx::query("insert into sessions (id, user_id, token_hash, created_at, expires_at) values ($1, $2, $3, $4, $5)")
            .bind(session.id.0)
            .bind(session.user_id.0)
            .bind(&session.token_hash)
            .bind(session.created_at)
            .bind(session.expires_at)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn find_active_session(
        &mut self,
        token_hash: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<Session>, AppError> {
        sqlx::query_as::<_, SessionRow>(
            "select id, user_id, token_hash, created_at, expires_at from sessions
             where token_hash = $1 and expires_at > $2",
        )
        .bind(token_hash)
        .bind(now)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)
        .map(|row| row.map(Session::from))
    }

    async fn delete_session(&mut self, id: SessionId) -> Result<(), AppError> {
        let deleted = sqlx::query("delete from sessions where id = $1")
            .bind(id.0)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        if deleted.rows_affected() != 1 {
            return Err(AppError::NotFound("session".into()));
        }
        Ok(())
    }
}
