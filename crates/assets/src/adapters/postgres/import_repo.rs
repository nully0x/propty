use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, ImportBatchId, UserId, WorkspaceId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, import_format, import_status};
use crate::domain::ImportBatch;
use crate::ports::outbound::ImportBatchRepository;

#[derive(FromRow)]
struct ImportBatchRow {
    id: Uuid,
    workspace_id: Uuid,
    uploaded_by_user_id: Uuid,
    format: String,
    original_file_name: String,
    storage_key: String,
    file_size_bytes: i64,
    total_rows: i32,
    valid_count: i32,
    failed_count: i32,
    status: String,
    created_at: DateTime<Utc>,
    committed_at: Option<DateTime<Utc>>,
}

impl TryFrom<ImportBatchRow> for ImportBatch {
    type Error = AppError;

    fn try_from(row: ImportBatchRow) -> Result<Self, Self::Error> {
        Ok(ImportBatch {
            id: ImportBatchId(row.id),
            workspace_id: WorkspaceId(row.workspace_id),
            uploaded_by_user_id: UserId(row.uploaded_by_user_id),
            format: import_format(&row.format)?,
            original_file_name: row.original_file_name,
            storage_key: row.storage_key,
            file_size_bytes: row.file_size_bytes,
            total_rows: row.total_rows.max(0) as usize,
            valid_count: row.valid_count.max(0) as usize,
            failed_count: row.failed_count.max(0) as usize,
            status: import_status(&row.status)?,
            created_at: row.created_at,
            committed_at: row.committed_at,
        })
    }
}

#[async_trait]
impl ImportBatchRepository for PgTx {
    async fn create_import_batch(&mut self, batch: &ImportBatch) -> Result<(), AppError> {
        sqlx::query(
            "insert into asset_import_batches (id, workspace_id, uploaded_by_user_id, format, original_file_name, storage_key, file_size_bytes, total_rows, valid_count, failed_count, status, created_at, committed_at)
             values ($1, $2, $3, $4::import_format, $5, $6, $7, $8, $9, $10, $11::import_batch_status, $12, $13)",
        )
        .bind(batch.id.0)
        .bind(batch.workspace_id.0)
        .bind(batch.uploaded_by_user_id.0)
        .bind(batch.format.as_str())
        .bind(&batch.original_file_name)
        .bind(&batch.storage_key)
        .bind(batch.file_size_bytes)
        .bind(batch.total_rows as i32)
        .bind(batch.valid_count as i32)
        .bind(batch.failed_count as i32)
        .bind(batch.status.as_str())
        .bind(batch.created_at)
        .bind(batch.committed_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_import_batch(
        &mut self,
        id: ImportBatchId,
    ) -> Result<Option<ImportBatch>, AppError> {
        sqlx::query_as::<_, ImportBatchRow>(
            "select id, workspace_id, uploaded_by_user_id, format::text as format, original_file_name, storage_key, file_size_bytes, total_rows, valid_count, failed_count, status::text as status, created_at, committed_at from asset_import_batches where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(TryInto::try_into)
        .transpose()
    }

    async fn list_import_batches(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<ImportBatch>, AppError> {
        let rows: Vec<ImportBatchRow> = sqlx::query_as(
            "select id, workspace_id, uploaded_by_user_id, format::text as format, original_file_name, storage_key, file_size_bytes, total_rows, valid_count, failed_count, status::text as status, created_at, committed_at from asset_import_batches where workspace_id = $1 order by created_at desc, id desc",
        )
        .bind(workspace.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn mark_import_committed(
        &mut self,
        id: ImportBatchId,
        at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let result = sqlx::query(
            "update asset_import_batches set status = 'committed', committed_at = $2 where id = $1 and status = 'previewed'",
        )
        .bind(id.0)
        .bind(at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::Conflict(
                "import has already been committed".into(),
            ));
        }
        Ok(())
    }

    async fn mark_import_failed(&mut self, id: ImportBatchId) -> Result<(), AppError> {
        let result = sqlx::query(
            "update asset_import_batches set status = 'failed' where id = $1 and status = 'previewed'",
        )
        .bind(id.0)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("import".into()));
        }
        Ok(())
    }
}
