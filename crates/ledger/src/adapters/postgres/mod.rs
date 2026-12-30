mod transaction_repo;

use anyhow::anyhow;
use async_trait::async_trait;
use propty_core::{
    AppError, Currency, LedgerScopeType, Money, Role, TransactionDirection, TransactionStatus,
};
use sqlx::Transaction as SqlxTransaction;
use sqlx::postgres::PgPool;

use crate::domain::TransactionEventType;
use crate::ports::outbound::{TransactionContext, Transactor};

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
    async fn begin(&self) -> Result<Box<dyn TransactionContext>, AppError> {
        let tx = self.pool.begin().await.map_err(db_error)?;
        Ok(Box::new(PgTx { tx }))
    }
}

/// All ledger repositories over one SQLx transaction. Dropping it without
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

pub(super) fn money(amount: &str, currency: &str) -> Result<Money, AppError> {
    let minor_units = Money::parse_minor_units(amount).map_err(|error| {
        AppError::Internal(anyhow!(
            "a stored amount {amount:?} is not money: {error:?}"
        ))
    })?;
    let currency = currency.parse::<Currency>().map_err(|_| {
        AppError::Internal(anyhow!("a stored currency {currency:?} is not ISO 4217"))
    })?;
    Ok(Money::new(minor_units, currency))
}

pub(super) fn role(text: &str) -> Result<Role, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown role {text:?}")))
}

pub(super) fn transaction_status(text: &str) -> Result<TransactionStatus, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown transaction status {text:?}")))
}

pub(super) fn transaction_direction(text: &str) -> Result<TransactionDirection, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown direction {text:?}")))
}

pub(super) fn scope_type(text: &str) -> Result<LedgerScopeType, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown ledger scope type {text:?}")))
}

pub(super) fn event_type(text: &str) -> Result<TransactionEventType, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown transaction event type {text:?}")))
}

#[async_trait]
impl TransactionContext for PgTx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        let PgTx { tx } = *self;
        tx.commit().await.map_err(db_error)
    }
}
