use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{AppError, AssetId, ImportBatchId, ProjectId, UserId, WorkspaceId};
use sqlx::FromRow;
use uuid::Uuid;

use crate::adapters::postgres::{PgTx, asset_source, asset_status, asset_type, db_error};
use crate::domain::Asset;
use crate::ports::outbound::AssetRepository;

#[derive(FromRow)]
struct AssetRow {
    id: Uuid,
    workspace_id: Uuid,
    source_type: String,
    source_project_id: Option<Uuid>,
    name: String,
    asset_type: String,
    location: Option<String>,
    size: Option<f64>,
    bedrooms: Option<i32>,
    bathrooms: Option<i32>,
    status: String,
    import_batch_id: Option<Uuid>,
    created_by_user_id: Uuid,
    handed_over_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl TryFrom<AssetRow> for Asset {
    type Error = AppError;

    fn try_from(row: AssetRow) -> Result<Self, Self::Error> {
        Ok(Asset {
            id: AssetId(row.id),
            workspace_id: WorkspaceId(row.workspace_id),
            source_type: asset_source(&row.source_type)?,
            source_project_id: row.source_project_id.map(ProjectId),
            name: row.name,
            asset_type: asset_type(&row.asset_type)?,
            location: row.location,
            size: row.size,
            bedrooms: row.bedrooms,
            bathrooms: row.bathrooms,
            status: asset_status(&row.status)?,
            import_batch_id: row.import_batch_id.map(ImportBatchId),
            created_by_user_id: UserId(row.created_by_user_id),
            handed_over_at: row.handed_over_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

#[async_trait]
impl AssetRepository for PgTx {
    async fn create_asset(&mut self, asset: &Asset) -> Result<(), AppError> {
        sqlx::query(
            "insert into assets (id, workspace_id, source_type, source_project_id, name, asset_type, location, size, bedrooms, bathrooms, status, import_batch_id, created_by_user_id, handed_over_at, created_at, updated_at)
             values ($1, $2, $3::asset_source_type, $4, $5, $6::asset_type, $7, $8, $9, $10, $11::asset_status, $12, $13, $14, $15, $16)",
        )
        .bind(asset.id.0)
        .bind(asset.workspace_id.0)
        .bind(asset.source_type.as_str())
        .bind(asset.source_project_id.map(|id| id.0))
        .bind(&asset.name)
        .bind(asset.asset_type.as_str())
        .bind(asset.location.as_deref())
        .bind(asset.size)
        .bind(asset.bedrooms)
        .bind(asset.bathrooms)
        .bind(asset.status.as_str())
        .bind(asset.import_batch_id.map(|id| id.0))
        .bind(asset.created_by_user_id.0)
        .bind(asset.handed_over_at)
        .bind(asset.created_at)
        .bind(asset.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(|error| {
            if let sqlx::Error::Database(db) = &error
                && db.is_unique_violation()
                && db.constraint() == Some("assets_source_project_unique")
            {
                return AppError::Conflict("Project has already been handed over".into());
            }
            db_error(error)
        })?;
        Ok(())
    }

    async fn find_asset(&mut self, id: AssetId) -> Result<Option<Asset>, AppError> {
        sqlx::query_as::<_, AssetRow>(
            "select id, workspace_id, source_type::text as source_type, source_project_id, name, asset_type::text as asset_type, location, size, bedrooms, bathrooms, status::text as status, import_batch_id, created_by_user_id, handed_over_at, created_at, updated_at from assets where id = $1",
        )
            .bind(id.0)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(db_error)?
            .map(TryInto::try_into)
            .transpose()
    }

    async fn find_asset_by_source_project(
        &mut self,
        project: ProjectId,
    ) -> Result<Option<Asset>, AppError> {
        sqlx::query_as::<_, AssetRow>(
            "select id, workspace_id, source_type::text as source_type, source_project_id, name, asset_type::text as asset_type, location, size, bedrooms, bathrooms, status::text as status, import_batch_id, created_by_user_id, handed_over_at, created_at, updated_at from assets where source_type = 'project_handover' and source_project_id = $1",
        )
        .bind(project.0)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(db_error)?
        .map(TryInto::try_into)
        .transpose()
    }

    async fn list_workspace_assets(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Asset>, AppError> {
        let rows: Vec<AssetRow> = sqlx::query_as(
            "select id, workspace_id, source_type::text as source_type, source_project_id, name, asset_type::text as asset_type, location, size, bedrooms, bathrooms, status::text as status, import_batch_id, created_by_user_id, handed_over_at, created_at, updated_at from assets where workspace_id = $1 order by created_at, id",
        )
        .bind(workspace.0)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn list_assets_by_ids(
        &mut self,
        workspace: WorkspaceId,
        ids: &[AssetId],
    ) -> Result<Vec<Asset>, AppError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Uuid> = ids.iter().map(|id| id.0).collect();
        let rows: Vec<AssetRow> = sqlx::query_as(
            "select id, workspace_id, source_type::text as source_type, source_project_id, name, asset_type::text as asset_type, location, size, bedrooms, bathrooms, status::text as status, import_batch_id, created_by_user_id, handed_over_at, created_at, updated_at from assets where workspace_id = $1 and id = any($2) order by created_at, id",
        )
        .bind(workspace.0)
        .bind(&ids)
        .fetch_all(&mut *self.tx)
        .await
        .map_err(db_error)?;
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn update_asset(&mut self, asset: &Asset) -> Result<(), AppError> {
        let result = sqlx::query(
            "update assets set name = $2, asset_type = $3::asset_type, location = $4, size = $5, bedrooms = $6, bathrooms = $7, status = $8::asset_status, updated_at = $9 where id = $1",
        )
        .bind(asset.id.0)
        .bind(&asset.name)
        .bind(asset.asset_type.as_str())
        .bind(asset.location.as_deref())
        .bind(asset.size)
        .bind(asset.bedrooms)
        .bind(asset.bathrooms)
        .bind(asset.status.as_str())
        .bind(asset.updated_at)
        .execute(&mut *self.tx)
        .await
        .map_err(db_error)?;
        if result.rows_affected() == 0 {
            return Err(AppError::NotFound("asset".into()));
        }
        Ok(())
    }
}
