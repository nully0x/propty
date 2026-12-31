mod asset_repo;
mod document_repo;
mod import_repo;

use anyhow::anyhow;
use async_trait::async_trait;
use propty_core::{
    AppError, AssetSourceType, AssetStatus, AssetType, DocumentCategory, ImportBatchStatus,
    ImportFormat,
};
use sqlx::Transaction as SqlxTransaction;
use sqlx::postgres::PgPool;

use crate::ports::outbound::{Transaction, Transactor};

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

pub struct PgTx {
    pub(super) tx: SqlxTransaction<'static, sqlx::Postgres>,
}

pub(super) fn db_error(error: sqlx::Error) -> AppError {
    match &error {
        sqlx::Error::RowNotFound => AppError::NotFound("record".into()),
        sqlx::Error::Database(db) if db.is_unique_violation() => {
            AppError::Conflict("a record with these values already exists".into())
        }
        sqlx::Error::Database(db) if db.is_foreign_key_violation() => {
            AppError::NotFound("referenced record".into())
        }
        sqlx::Error::Database(db) if db.is_check_violation() => {
            AppError::Validation(db.message().to_owned())
        }
        _ => AppError::Internal(anyhow::Error::new(error)),
    }
}

pub(super) fn asset_type(text: &str) -> Result<AssetType, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown asset type {text:?}")))
}

pub(super) fn asset_status(text: &str) -> Result<AssetStatus, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown asset status {text:?}")))
}

pub(super) fn asset_source(text: &str) -> Result<AssetSourceType, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown asset source {text:?}")))
}

pub(super) fn import_format(text: &str) -> Result<ImportFormat, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown import format {text:?}")))
}

pub(super) fn import_status(text: &str) -> Result<ImportBatchStatus, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown import status {text:?}")))
}

pub(super) fn document_category(text: &str) -> Result<DocumentCategory, AppError> {
    text.parse()
        .map_err(|_| AppError::Internal(anyhow!("unknown document category {text:?}")))
}

#[async_trait]
impl Transaction for PgTx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        let PgTx { tx } = *self;
        tx.commit().await.map_err(db_error)
    }
}
