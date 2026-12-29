use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, MediaAttachmentId, ProgressUpdateId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error};
use crate::domain::MediaAttachment;
use crate::ports::outbound::MediaRepository;

#[derive(FromRow)]
struct AttachmentRow {
    id: Uuid,
    progress_update_id: Uuid,
    storage_key: String,
    file_name: String,
    content_type: String,
    file_size_bytes: i64,
    created_at: DateTime<Utc>,
}

impl From<AttachmentRow> for MediaAttachment {
    fn from(row: AttachmentRow) -> Self {
        MediaAttachment {
            id: MediaAttachmentId(row.id),
            progress_update_id: ProgressUpdateId(row.progress_update_id),
            storage_key: row.storage_key,
            file_name: row.file_name,
            content_type: row.content_type,
            file_size_bytes: row.file_size_bytes,
            created_at: row.created_at,
        }
    }
}

#[async_trait]
impl MediaRepository for PgTx {
    async fn create_attachment(&mut self, media: &MediaAttachment) -> Result<(), AppError> {
        sqlx::query(
            "insert into media_attachments (id, progress_update_id, storage_key, file_name, content_type, file_size_bytes, created_at)
             values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(media.id.0)
        .bind(media.progress_update_id.0)
        .bind(&media.storage_key)
        .bind(&media.file_name)
        .bind(&media.content_type)
        .bind(media.file_size_bytes)
        .bind(media.created_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_attachment(
        &mut self,
        id: MediaAttachmentId,
    ) -> Result<Option<MediaAttachment>, AppError> {
        Ok(sqlx::query_as::<_, AttachmentRow>(
            "select id, progress_update_id, storage_key, file_name, content_type, file_size_bytes, created_at from media_attachments where id = $1",
        )
        .bind(id.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(MediaAttachment::from))
    }

    async fn attachments_for_updates(
        &mut self,
        updates: &[ProgressUpdateId],
    ) -> Result<Vec<MediaAttachment>, AppError> {
        if updates.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = updates.iter().map(|id| id.0).collect();
        let rows: Vec<AttachmentRow> = sqlx::query_as(
            "select id, progress_update_id, storage_key, file_name, content_type, file_size_bytes, created_at
             from media_attachments where progress_update_id = any($1) order by created_at, id",
        )
        .bind(&ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(rows.into_iter().map(MediaAttachment::from).collect())
    }

    async fn delete_attachment(&mut self, id: MediaAttachmentId) -> Result<(), AppError> {
        let result = sqlx::query("delete from media_attachments where id = $1")
            .bind(id.0)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("attachment".into()));
        }
        Ok(())
    }
}
