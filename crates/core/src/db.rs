use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;

pub type DbPool = PgPool;

// Relative to this crate, not the working directory.
pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("the database refused the connection: {0}")]
    Connect(#[from] sqlx::Error),
    #[error("a migration failed: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

pub async fn connect(database_url: &str, max_connections: u32) -> Result<DbPool, ConnectError> {
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(ACQUIRE_TIMEOUT)
        .connect(database_url)
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
pub(crate) fn test_database_url() -> Option<String> {
    std::env::var("TEST_DATABASE_URL").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connect_fails_on_an_unreachable_database() {
        let error = connect("postgres://propty:propty@127.0.0.1:1/propty", 1)
            .await
            .expect_err("port 1 is closed");
        assert!(
            matches!(error, ConnectError::Connect(_)),
            "a refused connection is a Connect error, got {error:?}"
        );
    }

    #[tokio::test]
    async fn connect_records_every_migration_and_is_repeatable() {
        let Some(url) = test_database_url() else {
            eprintln!("skipped: TEST_DATABASE_URL is not set");
            return;
        };

        let pool = connect(&url, 2).await.expect("connect and migrate");
        let applied: i64 = sqlx::query_scalar("select count(*) from _sqlx_migrations")
            .fetch_one(&pool)
            .await
            .expect("count the applied migrations");
        assert_eq!(
            applied as usize,
            MIGRATOR.iter().count(),
            "every file in migrations/ is recorded as applied"
        );

        connect(&url, 2)
            .await
            .expect("a second startup finds nothing to apply and succeeds");
    }
}
