use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use propty_core::{AppError, AssetDocumentId, AssetId, DocumentCategory, UserId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, db_error, document_category};
use crate::domain::AssetDocument;
use crate::ports::outbound::DocumentRepository;

#[derive(FromRow)]
struct DocumentRow {
    id: Uuid,
    asset_id: Uuid,
    title: String,
    category: String,
    expires_at: Option<NaiveDate>,
    visible_to_tenant: bool,
    storage_key: String,
    file_name: String,
    content_type: String,
    file_size_bytes: i64,
    uploaded_by_user_id: Uuid,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<DocumentRow> for AssetDocument {
    type Error = AppError;

    fn try_from(row: DocumentRow) -> Result<Self, Self::Error> {
        Ok(AssetDocument {
            id: AssetDocumentId(row.id),
            asset_id: AssetId(row.asset_id),
            title: row.title,
            category: document_category(&row.category)?,
            expires_at: row.expires_at,
            visible_to_tenant: row.visible_to_tenant,
            storage_key: row.storage_key,
            file_name: row.file_name,
            content_type: row.content_type,
            file_size_bytes: row.file_size_bytes,
            uploaded_by_user_id: UserId(row.uploaded_by_user_id),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[async_trait]
impl DocumentRepository for PgTx {
    async fn create_document(&mut self, document: &AssetDocument) -> Result<(), AppError> {
        sqlx::query(
            "insert into asset_documents (id, asset_id, title, category, expires_at, visible_to_tenant, storage_key, file_name, content_type, file_size_bytes, uploaded_by_user_id, created_at, updated_at)
             values ($1, $2, $3, $4::document_category, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        )
        .bind(document.id.0)
        .bind(document.asset_id.0)
        .bind(&document.title)
        .bind(document.category.as_str())
        .bind(document.expires_at)
        .bind(document.visible_to_tenant)
        .bind(&document.storage_key)
        .bind(&document.file_name)
        .bind(&document.content_type)
        .bind(document.file_size_bytes)
        .bind(document.uploaded_by_user_id.0)
        .bind(document.created_at)
        .bind(document.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn find_document(
        &mut self,
        id: AssetDocumentId,
    ) -> Result<Option<AssetDocument>, AppError> {
        sqlx::query_as::<_, DocumentRow>(
            "select id, asset_id, title, category::text as category, expires_at, visible_to_tenant, storage_key, file_name, content_type, file_size_bytes, uploaded_by_user_id, created_at, updated_at from asset_documents where id = $1",
        )
            .bind(id.0)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn list_asset_documents(
        &mut self,
        asset: AssetId,
        category: Option<DocumentCategory>,
    ) -> Result<Vec<AssetDocument>, AppError> {
        let rows: Vec<DocumentRow> = sqlx::query_as(
            "select id, asset_id, title, category::text as category, expires_at, visible_to_tenant, storage_key, file_name, content_type, file_size_bytes, uploaded_by_user_id, created_at, updated_at from asset_documents where asset_id = $1 and ($2::text is null or category = $2::document_category) order by created_at, id",
        )
        .bind(asset.0)
        .bind(category.map(|value| value.as_str()))
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn delete_document(&mut self, id: AssetDocumentId) -> Result<(), AppError> {
        let result = sqlx::query("delete from asset_documents where id = $1")
            .bind(id.0)
            .execute(&mut *self.tx)
            .await
            .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("document".into()));
        }
        Ok(())
    }
}
