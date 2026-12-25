use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, UserId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error};
use crate::domain::User;
use crate::ports::outbound::UserRepository;

#[derive(FromRow)]
struct UserRow {
    id: Uuid,
    email: String,
    password_hash: String,
    full_name: String,
    created_at: DateTime<Utc>,
}

impl From<UserRow> for User {
    fn from(row: UserRow) -> Self {
        User {
            id: UserId(row.id),
            email: row.email,
            password_hash: row.password_hash,
            full_name: row.full_name,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl UserRepository for PgTx {
    async fn find_user_by_email(&mut self, email: &str) -> Result<Option<User>, AppError> {
        sqlx::query_as::<_, UserRow>(
            "select id, email, password_hash, full_name, created_at from users where email = $1",
        )
        .bind(email)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)
        .map(|row| row.map(User::from))
    }

    async fn find_user(&mut self, id: UserId) -> Result<Option<User>, AppError> {
        sqlx::query_as::<_, UserRow>(
            "select id, email, password_hash, full_name, created_at from users where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)
        .map(|row| row.map(User::from))
    }

    async fn create_user(&mut self, user: &User) -> Result<(), AppError> {
        sqlx::query("insert into users (id, email, password_hash, full_name, created_at) values ($1, $2, $3, $4, $5)")
            .bind(user.id.0)
            .bind(&user.email)
            .bind(&user.password_hash)
            .bind(&user.full_name)
            .bind(user.created_at)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        Ok(())
    }
}
