use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use propty_core::{
    AppError, AssetDocumentId, AssetId, AssetSourceType, AssetStatus, DocumentCategory,
    ImportBatchId, ImportBatchStatus, ProjectId, ProjectStatus, Role, UserId, WorkspaceId,
};
use uuid::Uuid;

use crate::domain::*;
use crate::ports::*;

fn require_asset_read(access: &AssetAccess) -> Result<(), AppError> {
    if access.admin
        || access
            .roles
            .iter()
            .any(|role| matches!(role, Role::Client | Role::PropertyManager | Role::Tenant))
    {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

fn require_asset_owner(access: &AssetAccess) -> Result<(), AppError> {
    if access.admin || access.roles.contains(&Role::Client) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

fn require_document_upload(
    access: &AssetAccess,
    category: DocumentCategory,
) -> Result<(), AppError> {
    if access.admin || access.roles.contains(&Role::Client) {
        return Ok(());
    }
    if access.roles.contains(&Role::PropertyManager) && category.is_operational() {
        return Ok(());
    }
    Err(AppError::Forbidden)
}

fn can_read_documents(
    access: &AssetAccess,
    documents: Vec<AssetDocument>,
) -> Result<Vec<AssetDocument>, AppError> {
    if access.admin || access.roles.contains(&Role::Client) {
        return Ok(documents);
    }
    let manager = access.roles.contains(&Role::PropertyManager);
    let tenant = access.roles.contains(&Role::Tenant);
    if !manager && !tenant {
        return Err(AppError::Forbidden);
    }
    Ok(documents
        .into_iter()
        .filter(|document| {
            (manager && document.category.is_operational())
                || (tenant && document.visible_to_tenant)
        })
        .collect())
}

fn require_document_read(access: &AssetAccess, document: &AssetDocument) -> Result<(), AppError> {
    if access.admin || access.roles.contains(&Role::Client) {
        return Ok(());
    }
    if access.roles.contains(&Role::PropertyManager) && document.category.is_operational() {
        return Ok(());
    }
    if access.roles.contains(&Role::Tenant) && document.visible_to_tenant {
        return Ok(());
    }
    Err(AppError::Forbidden)
}

pub struct AssetsService {
    transactor: Arc<dyn Transactor>,
    access: Arc<dyn WorkspaceAccessPort>,
    projects: Arc<dyn ProjectHandoverPort>,
    memberships: Arc<dyn MembershipGrantPort>,
    storage: Arc<dyn StoragePort>,
}

impl AssetsService {
    pub fn new(
        transactor: Arc<dyn Transactor>,
        access: Arc<dyn WorkspaceAccessPort>,
        projects: Arc<dyn ProjectHandoverPort>,
        memberships: Arc<dyn MembershipGrantPort>,
        storage: Arc<dyn StoragePort>,
    ) -> Self {
        AssetsService {
            transactor,
            access,
            projects,
            memberships,
            storage,
        }
    }

    async fn import_access(
        &self,
        workspace: WorkspaceId,
        caller: UserId,
    ) -> Result<bool, AppError> {
        let access = self
            .access
            .workspace_access(workspace, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        match access {
            WorkspaceAccess::Admin => Ok(true),
            WorkspaceAccess::Scoped { roles, .. } if roles.contains(&Role::Client) => Ok(false),
            WorkspaceAccess::Scoped { .. } => Err(AppError::Forbidden),
        }
    }

    async fn asset_with_access(
        &self,
        tx: &mut dyn Transaction,
        caller: UserId,
        id: AssetId,
    ) -> Result<(Asset, AssetAccess), AppError> {
        let asset = tx
            .find_asset(id)
            .await?
            .ok_or_else(|| AppError::NotFound("asset".into()))?;
        let access = self
            .access
            .asset_access(asset.workspace_id, asset.id, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        Ok((asset, access))
    }
}

#[async_trait]
impl AssetDirectory for AssetsService {
    async fn asset_workspace(&self, asset: AssetId) -> Result<Option<WorkspaceId>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = tx.find_asset(asset).await?.map(|asset| asset.workspace_id);
        tx.commit().await?;
        Ok(found)
    }
}

#[async_trait]
impl AssetsUseCases for AssetsService {
    async fn handover_project(
        &self,
        caller: UserId,
        request: HandoverProject,
    ) -> Result<Asset, AppError> {
        let project = self
            .projects
            .project_for_handover(request.project)
            .await?
            .ok_or_else(|| AppError::NotFound("project".into()))?;
        let access = self
            .access
            .project_access(project.workspace_id, request.project, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        if !(access.admin
            || access
                .roles
                .iter()
                .any(|role| matches!(role, Role::Developer | Role::Client)))
        {
            return Err(AppError::Forbidden);
        }
        if project.status != ProjectStatus::Completed {
            return Err(AppError::Conflict(
                "project must be completed before handover".into(),
            ));
        }

        let location = match request.location {
            Some(raw) => validate_location(Some(&raw))?,
            None => validate_location(project.location.as_deref())?,
        };
        check_size(request.size)?;
        check_count("bedrooms", request.bedrooms)?;
        check_count("bathrooms", request.bathrooms)?;
        check_source(AssetSourceType::ProjectHandover, Some(request.project))?;

        let mut tx = self.transactor.begin().await?;
        if tx
            .find_asset_by_source_project(request.project)
            .await?
            .is_some()
        {
            return Err(AppError::Conflict(
                "Project has already been handed over".into(),
            ));
        }
        let now = Utc::now();
        let asset = Asset {
            id: AssetId(Uuid::new_v4()),
            workspace_id: project.workspace_id,
            source_type: AssetSourceType::ProjectHandover,
            source_project_id: Some(request.project),
            name: project.name,
            asset_type: request.asset_type,
            location,
            size: request.size,
            bedrooms: request.bedrooms,
            bathrooms: request.bathrooms,
            status: AssetStatus::Active,
            import_batch_id: None,
            created_by_user_id: caller,
            handed_over_at: Some(now),
            created_at: now,
            updated_at: now,
        };
        tx.create_asset(&asset).await?;
        tx.commit().await?;

        let mut clients = project.client_user_ids;
        clients.sort_by_key(|id| id.0);
        clients.dedup();
        for client in clients {
            self.memberships
                .grant_asset_client(asset.workspace_id, asset.id, client)
                .await?;
        }
        Ok(asset)
    }

    async fn create_external_asset(
        &self,
        caller: UserId,
        request: CreateExternalAsset,
    ) -> Result<Asset, AppError> {
        let access = self
            .access
            .workspace_access(request.workspace, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        let admin = match access {
            WorkspaceAccess::Admin => true,
            WorkspaceAccess::Scoped { roles, .. } => {
                if roles.contains(&Role::Client) {
                    false
                } else {
                    return Err(AppError::Forbidden);
                }
            }
        };
        let name = validate_name(&request.name)?;
        let location = validate_location(request.location.as_deref())?;
        check_size(request.size)?;
        check_count("bedrooms", request.bedrooms)?;
        check_count("bathrooms", request.bathrooms)?;
        check_source(AssetSourceType::ExternalDirect, None)?;

        let now = Utc::now();
        let asset = Asset {
            id: AssetId(Uuid::new_v4()),
            workspace_id: request.workspace,
            source_type: AssetSourceType::ExternalDirect,
            source_project_id: None,
            name,
            asset_type: request.asset_type,
            location,
            size: request.size,
            bedrooms: request.bedrooms,
            bathrooms: request.bathrooms,
            status: request.status.unwrap_or(AssetStatus::Active),
            import_batch_id: None,
            created_by_user_id: caller,
            handed_over_at: None,
            created_at: now,
            updated_at: now,
        };
        let mut tx = self.transactor.begin().await?;
        tx.create_asset(&asset).await?;
        tx.commit().await?;
        if !admin {
            self.memberships
                .grant_asset_client(asset.workspace_id, asset.id, caller)
                .await?;
        }
        Ok(asset)
    }

    async fn get_asset(&self, caller: UserId, asset: AssetId) -> Result<Asset, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (asset, access) = self.asset_with_access(&mut *tx, caller, asset).await?;
        require_asset_read(&access)?;
        tx.commit().await?;
        Ok(asset)
    }

    async fn list_accessible_assets(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<Asset>, AppError> {
        let access = self
            .access
            .workspace_access(workspace, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        let mut tx = self.transactor.begin().await?;
        let assets = match access {
            WorkspaceAccess::Admin => tx.list_workspace_assets(workspace).await?,
            WorkspaceAccess::Scoped { asset_ids, .. } => {
                if asset_ids.is_empty() {
                    Vec::new()
                } else {
                    tx.list_assets_by_ids(workspace, &asset_ids).await?
                }
            }
        };
        tx.commit().await?;
        Ok(assets)
    }

    async fn update_asset(
        &self,
        caller: UserId,
        asset: AssetId,
        request: UpdateAsset,
    ) -> Result<Asset, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (current, access) = self.asset_with_access(&mut *tx, caller, asset).await?;
        require_asset_owner(&access)?;
        let name = request.name.as_deref().map(validate_name).transpose()?;
        let location = match request.location {
            Some(raw) => Some(validate_location(raw.as_deref())?),
            None => None,
        };
        if let Some(size) = request.size {
            check_size(size)?;
        }
        if let Some(bedrooms) = request.bedrooms {
            check_count("bedrooms", bedrooms)?;
        }
        if let Some(bathrooms) = request.bathrooms {
            check_count("bathrooms", bathrooms)?;
        }
        let mut next = current;
        if let Some(name) = name {
            next.name = name;
        }
        if let Some(asset_type) = request.asset_type {
            next.asset_type = asset_type;
        }
        if let Some(location) = location {
            next.location = location;
        }
        if let Some(size) = request.size {
            next.size = size;
        }
        if let Some(bedrooms) = request.bedrooms {
            next.bedrooms = bedrooms;
        }
        if let Some(bathrooms) = request.bathrooms {
            next.bathrooms = bathrooms;
        }
        if let Some(status) = request.status {
            next.status = status;
        }
        next.updated_at = Utc::now();
        tx.update_asset(&next).await?;
        tx.commit().await?;
        Ok(next)
    }

    async fn upload_document(
        &self,
        caller: UserId,
        request: UploadDocument,
    ) -> Result<AssetDocument, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (asset, access) = self
            .asset_with_access(&mut *tx, caller, request.asset)
            .await?;
        require_document_upload(&access, request.category)?;
        let title = validate_title(&request.title)?;
        check_document_file(&request.file.content_type, &request.file.bytes)?;
        let id = AssetDocumentId(Uuid::new_v4());
        let now = Utc::now();
        let document = AssetDocument {
            id,
            asset_id: asset.id,
            title,
            category: request.category,
            expires_at: request.expires_at,
            visible_to_tenant: request.visible_to_tenant,
            storage_key: id.0.to_string(),
            file_name: sanitize_file_name(&request.file.file_name),
            content_type: request.file.content_type,
            file_size_bytes: request.file.bytes.len() as i64,
            uploaded_by_user_id: caller,
            created_at: now,
            updated_at: now,
        };
        tx.create_document(&document).await?;
        self.storage
            .put(&document.storage_key, &request.file.bytes)
            .await?;
        if let Err(error) = tx.commit().await {
            if let Err(delete_error) = self.storage.delete(&document.storage_key).await {
                tracing::warn!(key = %document.storage_key, error = ?delete_error, "an orphaned vault document stayed in storage");
            }
            return Err(error);
        }
        Ok(document)
    }

    async fn list_asset_documents(
        &self,
        caller: UserId,
        asset: AssetId,
        category: Option<DocumentCategory>,
    ) -> Result<Vec<AssetDocument>, AppError> {
        let mut tx = self.transactor.begin().await?;
        let (asset, access) = self.asset_with_access(&mut *tx, caller, asset).await?;
        require_asset_read(&access)?;
        let documents = tx.list_asset_documents(asset.id, category).await?;
        let documents = can_read_documents(&access, documents)?;
        tx.commit().await?;
        Ok(documents)
    }

    async fn delete_document(
        &self,
        caller: UserId,
        document: AssetDocumentId,
    ) -> Result<(), AppError> {
        let mut tx = self.transactor.begin().await?;
        let document = tx
            .find_document(document)
            .await?
            .ok_or_else(|| AppError::NotFound("document".into()))?;
        let (_, access) = self
            .asset_with_access(&mut *tx, caller, document.asset_id)
            .await?;
        require_asset_owner(&access)?;
        tx.delete_document(document.id).await?;
        tx.commit().await?;
        if let Err(error) = self.storage.delete(&document.storage_key).await {
            tracing::warn!(key = %document.storage_key, error = ?error, "an orphaned vault document stayed in storage");
        }
        Ok(())
    }

    async fn download_document(
        &self,
        caller: UserId,
        document: AssetDocumentId,
    ) -> Result<DocumentDownload, AppError> {
        let mut tx = self.transactor.begin().await?;
        let document = tx
            .find_document(document)
            .await?
            .ok_or_else(|| AppError::NotFound("document".into()))?;
        let (_, access) = self
            .asset_with_access(&mut *tx, caller, document.asset_id)
            .await?;
        require_document_read(&access, &document)?;
        let Some(bytes) = self.storage.get(&document.storage_key).await? else {
            return Err(AppError::Internal(anyhow::anyhow!(
                "document {} has no file at {}",
                document.id.0,
                document.storage_key
            )));
        };
        tx.commit().await?;
        Ok(DocumentDownload { document, bytes })
    }

    async fn project_asset_id(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<Option<AssetId>, AppError> {
        let info = self
            .projects
            .project_for_handover(project)
            .await?
            .ok_or_else(|| AppError::NotFound("project".into()))?;
        let access = self
            .access
            .project_access(info.workspace_id, project, caller)
            .await?
            .ok_or_else(|| AppError::NotFound("workspace".into()))?;
        if !(access.admin
            || access
                .roles
                .iter()
                .any(|role| matches!(role, Role::Developer | Role::Client)))
        {
            return Err(AppError::Forbidden);
        }
        let mut tx = self.transactor.begin().await?;
        let asset = tx.find_asset_by_source_project(project).await?;
        tx.commit().await?;
        Ok(asset.map(|asset| asset.id))
    }

    async fn dry_run_import(
        &self,
        caller: UserId,
        request: DryRunImport,
    ) -> Result<ImportReport, AppError> {
        self.import_access(request.workspace, caller).await?;
        check_import_file(&request.bytes)?;
        let format = detect_format(&request.file_name, request.content_type.as_deref());
        let preview = parse_import(format, &request.bytes)?;
        let batch_id = ImportBatchId(Uuid::new_v4());
        let now = Utc::now();
        let storage_key = format!(
            "workspaces/{}/imports/{}.{}",
            request.workspace.0,
            batch_id.0,
            format.as_str()
        );
        let batch = ImportBatch {
            id: batch_id,
            workspace_id: request.workspace,
            uploaded_by_user_id: caller,
            format,
            original_file_name: sanitize_import_file_name(&request.file_name),
            storage_key: storage_key.clone(),
            file_size_bytes: request.bytes.len() as i64,
            total_rows: preview.total_rows,
            valid_count: preview.valid_count(),
            failed_count: preview.errors.len(),
            status: ImportBatchStatus::Previewed,
            created_at: now,
            committed_at: None,
        };
        self.storage.put(&storage_key, &request.bytes).await?;
        let mut tx = self.transactor.begin().await?;
        if let Err(error) = tx.create_import_batch(&batch).await {
            if let Err(delete_error) = self.storage.delete(&storage_key).await {
                tracing::warn!(key = %storage_key, error = ?delete_error, "an orphaned import file stayed in storage");
            }
            return Err(error);
        }
        if let Err(error) = tx.commit().await {
            if let Err(delete_error) = self.storage.delete(&storage_key).await {
                tracing::warn!(key = %storage_key, error = ?delete_error, "an orphaned import file stayed in storage");
            }
            return Err(error);
        }
        Ok(ImportReport {
            batch,
            errors: preview.errors,
        })
    }

    async fn commit_import(
        &self,
        caller: UserId,
        request: CommitImport,
    ) -> Result<ImportReport, AppError> {
        self.import_access(request.workspace, caller).await?;
        let mut tx = self.transactor.begin().await?;
        let batch = tx
            .find_import_batch(request.batch)
            .await?
            .filter(|batch| batch.workspace_id == request.workspace)
            .ok_or_else(|| AppError::NotFound("import".into()))?;
        tx.commit().await?;
        match batch.status {
            ImportBatchStatus::Previewed => {}
            ImportBatchStatus::Committed => {
                return Err(AppError::Conflict(
                    "import has already been committed".into(),
                ));
            }
            ImportBatchStatus::Failed => {
                return Err(AppError::Conflict("import failed".into()));
            }
        }
        let Some(bytes) = self.storage.get(&batch.storage_key).await? else {
            let mut failed = self.transactor.begin().await?;
            let _ = failed.mark_import_failed(batch.id).await;
            let _ = failed.commit().await;
            return Err(AppError::Internal(anyhow::anyhow!(
                "import {} has no file at {}",
                batch.id.0,
                batch.storage_key
            )));
        };
        let preview = match parse_import(batch.format, &bytes) {
            Ok(preview) => preview,
            Err(error) => {
                let mut failed = self.transactor.begin().await?;
                let _ = failed.mark_import_failed(batch.id).await;
                let _ = failed.commit().await;
                return Err(error);
            }
        };
        if !preview.errors.is_empty() && !request.skip_invalid {
            return Err(AppError::Validation(format!(
                "import has {} invalid row(s); use skip_invalid=true to import the valid rows",
                preview.errors.len()
            )));
        }
        let now = Utc::now();
        let mut tx = self.transactor.begin().await?;
        let current = tx
            .find_import_batch(batch.id)
            .await?
            .ok_or_else(|| AppError::NotFound("import".into()))?;
        if current.status != ImportBatchStatus::Previewed {
            return Err(AppError::Conflict(
                "import has already been committed".into(),
            ));
        }
        for row in &preview.rows {
            let asset = Asset {
                id: AssetId(Uuid::new_v4()),
                workspace_id: batch.workspace_id,
                source_type: AssetSourceType::ExternalDirect,
                source_project_id: None,
                name: row.name.clone(),
                asset_type: row.asset_type,
                location: row.location.clone(),
                size: row.size,
                bedrooms: row.bedrooms,
                bathrooms: row.bathrooms,
                status: row.status,
                import_batch_id: Some(batch.id),
                created_by_user_id: caller,
                handed_over_at: None,
                created_at: now,
                updated_at: now,
            };
            tx.create_asset(&asset).await?;
        }
        tx.mark_import_committed(batch.id, now).await?;
        tx.commit().await?;
        let mut committed = batch;
        committed.status = ImportBatchStatus::Committed;
        committed.committed_at = Some(now);
        Ok(ImportReport {
            batch: committed,
            errors: preview.errors,
        })
    }

    async fn list_imports(
        &self,
        caller: UserId,
        workspace: WorkspaceId,
    ) -> Result<Vec<ImportBatch>, AppError> {
        self.import_access(workspace, caller).await?;
        let mut tx = self.transactor.begin().await?;
        let batches = tx.list_import_batches(workspace).await?;
        tx.commit().await?;
        Ok(batches)
    }

    async fn download_import(
        &self,
        caller: UserId,
        batch: ImportBatchId,
    ) -> Result<ImportBatchDownload, AppError> {
        let mut tx = self.transactor.begin().await?;
        let batch = tx
            .find_import_batch(batch)
            .await?
            .ok_or_else(|| AppError::NotFound("import".into()))?;
        tx.commit().await?;
        self.import_access(batch.workspace_id, caller).await?;
        let Some(bytes) = self.storage.get(&batch.storage_key).await? else {
            return Err(AppError::Internal(anyhow::anyhow!(
                "import {} has no file at {}",
                batch.id.0,
                batch.storage_key
            )));
        };
        Ok(ImportBatchDownload { batch, bytes })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use chrono::NaiveDate;
    use propty_core::{AssetSourceType, AssetStatus, AssetType, DocumentCategory, ProjectStatus};

    use super::*;
    use crate::in_memory::{BrokenStorage, InMemory, MemoryStorage};

    type WorkspaceKey = (WorkspaceId, UserId);
    type ProjectKey = (WorkspaceId, ProjectId, UserId);
    type AssetKey = (WorkspaceId, AssetId, UserId);

    #[derive(Clone, Default)]
    struct TestAccess {
        admins: Arc<Mutex<Vec<WorkspaceKey>>>,
        workspace_roles: Arc<Mutex<HashMap<WorkspaceKey, Vec<Role>>>>,
        project_roles: Arc<Mutex<HashMap<ProjectKey, Vec<Role>>>>,
        asset_roles: Arc<Mutex<HashMap<AssetKey, Vec<Role>>>>,
    }

    impl TestAccess {
        fn admin(&self, workspace: WorkspaceId, user: UserId) {
            self.admins.lock().unwrap().push((workspace, user));
        }
        fn workspace_role(&self, workspace: WorkspaceId, user: UserId, role: Role) {
            self.workspace_roles
                .lock()
                .unwrap()
                .entry((workspace, user))
                .or_default()
                .push(role);
        }
        fn project_role(
            &self,
            workspace: WorkspaceId,
            project: ProjectId,
            user: UserId,
            role: Role,
        ) {
            self.project_roles
                .lock()
                .unwrap()
                .entry((workspace, project, user))
                .or_default()
                .push(role);
        }
        fn asset_role(&self, workspace: WorkspaceId, asset: AssetId, user: UserId, role: Role) {
            self.asset_roles
                .lock()
                .unwrap()
                .entry((workspace, asset, user))
                .or_default()
                .push(role);
        }
    }

    #[async_trait]
    impl WorkspaceAccessPort for TestAccess {
        async fn workspace_access(
            &self,
            workspace: WorkspaceId,
            user: UserId,
        ) -> Result<Option<WorkspaceAccess>, AppError> {
            let key = (workspace, user);
            let admin = self.admins.lock().unwrap().contains(&key);
            let ws_roles = self
                .workspace_roles
                .lock()
                .unwrap()
                .get(&key)
                .cloned()
                .unwrap_or_default();
            let project_roles = self
                .project_roles
                .lock()
                .unwrap()
                .iter()
                .filter(|((w, _, u), _)| *w == workspace && *u == user)
                .flat_map(|(_, roles)| roles.clone())
                .collect::<Vec<_>>();
            let asset_memberships: Vec<(Role, AssetId)> = self
                .asset_roles
                .lock()
                .unwrap()
                .iter()
                .filter(|((w, _, u), _)| *w == workspace && *u == user)
                .flat_map(|((_, asset, _), roles)| roles.iter().map(move |role| (*role, *asset)))
                .collect();
            if !admin
                && ws_roles.is_empty()
                && project_roles.is_empty()
                && asset_memberships.is_empty()
            {
                return Ok(None);
            }
            if admin {
                return Ok(Some(WorkspaceAccess::Admin));
            }
            let mut roles = ws_roles;
            roles.extend(project_roles);
            let mut asset_ids: Vec<AssetId> = asset_memberships
                .into_iter()
                .map(|(role, asset)| {
                    roles.push(role);
                    asset
                })
                .collect();
            asset_ids.sort_by_key(|id| id.0);
            asset_ids.dedup();
            Ok(Some(WorkspaceAccess::Scoped { roles, asset_ids }))
        }

        async fn project_access(
            &self,
            workspace: WorkspaceId,
            project: ProjectId,
            user: UserId,
        ) -> Result<Option<ProjectAccess>, AppError> {
            let admin = self.admins.lock().unwrap().contains(&(workspace, user));
            let has_membership = admin
                || self
                    .workspace_roles
                    .lock()
                    .unwrap()
                    .contains_key(&(workspace, user))
                || self
                    .project_roles
                    .lock()
                    .unwrap()
                    .keys()
                    .any(|(w, _, u)| *w == workspace && *u == user)
                || self
                    .asset_roles
                    .lock()
                    .unwrap()
                    .keys()
                    .any(|(w, _, u)| *w == workspace && *u == user);
            if !has_membership {
                return Ok(None);
            }
            let roles = self
                .project_roles
                .lock()
                .unwrap()
                .get(&(workspace, project, user))
                .cloned()
                .unwrap_or_default();
            Ok(Some(ProjectAccess { admin, roles }))
        }

        async fn asset_access(
            &self,
            workspace: WorkspaceId,
            asset: AssetId,
            user: UserId,
        ) -> Result<Option<AssetAccess>, AppError> {
            let admin = self.admins.lock().unwrap().contains(&(workspace, user));
            let has_membership = admin
                || self
                    .workspace_roles
                    .lock()
                    .unwrap()
                    .contains_key(&(workspace, user))
                || self
                    .project_roles
                    .lock()
                    .unwrap()
                    .keys()
                    .any(|(w, _, u)| *w == workspace && *u == user)
                || self
                    .asset_roles
                    .lock()
                    .unwrap()
                    .keys()
                    .any(|(w, _, u)| *w == workspace && *u == user);
            if !has_membership {
                return Ok(None);
            }
            let roles = self
                .asset_roles
                .lock()
                .unwrap()
                .get(&(workspace, asset, user))
                .cloned()
                .unwrap_or_default();
            Ok(Some(AssetAccess { admin, roles }))
        }
    }

    #[derive(Clone, Default)]
    struct TestProjects(Arc<Mutex<HashMap<ProjectId, ProjectHandoverData>>>);

    #[async_trait]
    impl ProjectHandoverPort for TestProjects {
        async fn project_for_handover(
            &self,
            project: ProjectId,
        ) -> Result<Option<ProjectHandoverData>, AppError> {
            Ok(self.0.lock().unwrap().get(&project).cloned())
        }
    }

    #[derive(Clone, Default)]
    struct TestMemberships(Arc<Mutex<Vec<(WorkspaceId, AssetId, UserId)>>>);

    #[async_trait]
    impl MembershipGrantPort for TestMemberships {
        async fn grant_asset_client(
            &self,
            workspace: WorkspaceId,
            asset: AssetId,
            user: UserId,
        ) -> Result<(), AppError> {
            self.0.lock().unwrap().push((workspace, asset, user));
            Ok(())
        }
    }

    struct World {
        service: AssetsService,
        store: InMemory,
        storage: MemoryStorage,
        access: TestAccess,
        projects: TestProjects,
        memberships: TestMemberships,
        workspace: WorkspaceId,
        admin: UserId,
        client: UserId,
        manager: UserId,
        tenant: UserId,
        outsider: UserId,
        project: ProjectId,
    }

    fn build_world(storage: MemoryStorage, broken: bool) -> World {
        let store = InMemory::default();
        let access = TestAccess::default();
        let projects = TestProjects::default();
        let memberships = TestMemberships::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let admin = UserId(Uuid::new_v4());
        let client = UserId(Uuid::new_v4());
        let manager = UserId(Uuid::new_v4());
        let tenant = UserId(Uuid::new_v4());
        let outsider = UserId(Uuid::new_v4());
        let project = ProjectId(Uuid::new_v4());
        access.admin(workspace, admin);
        access.project_role(workspace, project, client, Role::Client);
        projects.0.lock().unwrap().insert(
            project,
            ProjectHandoverData {
                workspace_id: workspace,
                name: "Lekki Villa".into(),
                location: Some("Plot 7, Lekki".into()),
                status: ProjectStatus::Completed,
                client_user_ids: vec![client],
            },
        );
        let storage_port: Arc<dyn StoragePort> = if broken {
            Arc::new(BrokenStorage)
        } else {
            Arc::new(storage.clone())
        };
        let service = AssetsService::new(
            Arc::new(store.clone()),
            Arc::new(access.clone()),
            Arc::new(projects.clone()),
            Arc::new(memberships.clone()),
            storage_port,
        );
        World {
            service,
            store,
            storage,
            access,
            projects,
            memberships,
            workspace,
            admin,
            client,
            manager,
            tenant,
            outsider,
            project,
        }
    }

    fn world() -> World {
        build_world(MemoryStorage::default(), false)
    }

    fn external_request(workspace: WorkspaceId) -> CreateExternalAsset {
        CreateExternalAsset {
            workspace,
            name: "  Palm Court  ".into(),
            asset_type: AssetType::Residential,
            location: Some("  Victoria Island  ".into()),
            size: Some(120.5),
            bedrooms: Some(3),
            bathrooms: Some(2),
            status: None,
        }
    }

    fn handover_request(project: ProjectId) -> HandoverProject {
        HandoverProject {
            project,
            asset_type: AssetType::Residential,
            location: None,
            size: Some(240.0),
            bedrooms: Some(4),
            bathrooms: Some(3),
        }
    }

    fn png_upload(name: &str) -> DocumentUpload {
        DocumentUpload {
            file_name: name.into(),
            content_type: "image/png".into(),
            bytes: vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0],
        }
    }

    async fn make_external(world: &World) -> Asset {
        world
            .service
            .create_external_asset(world.admin, external_request(world.workspace))
            .await
            .expect("external asset")
    }

    async fn upload(
        world: &World,
        asset: AssetId,
        caller: UserId,
        title: &str,
        category: DocumentCategory,
        visible: bool,
    ) -> Result<AssetDocument, AppError> {
        world
            .service
            .upload_document(
                caller,
                UploadDocument {
                    asset,
                    title: title.into(),
                    category,
                    expires_at: Some(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()),
                    visible_to_tenant: visible,
                    file: png_upload("doc.png"),
                },
            )
            .await
    }

    #[tokio::test]
    async fn a_completed_project_hands_over_once_and_grants_clients_the_asset() {
        let world = world();
        let asset = world
            .service
            .handover_project(world.admin, handover_request(world.project))
            .await
            .expect("handover");
        assert_eq!(asset.source_type, AssetSourceType::ProjectHandover);
        assert_eq!(asset.source_project_id, Some(world.project));
        assert_eq!(asset.name, "Lekki Villa");
        assert_eq!(asset.location.as_deref(), Some("Plot 7, Lekki"));
        assert_eq!(asset.status, AssetStatus::Active);
        assert_eq!(asset.created_by_user_id, world.admin);
        assert!(asset.handed_over_at.is_some());
        assert_eq!(
            world.memberships.0.lock().unwrap().as_slice(),
            &[(world.workspace, asset.id, world.client)]
        );

        let error = world
            .service
            .handover_project(world.client, handover_request(world.project))
            .await
            .expect_err("double handover");
        assert_eq!(
            error.parts(),
            (
                409,
                "conflict",
                "Project has already been handed over".into()
            )
        );

        let incomplete = ProjectId(Uuid::new_v4());
        world.projects.0.lock().unwrap().insert(
            incomplete,
            ProjectHandoverData {
                workspace_id: world.workspace,
                name: "Unfinished".into(),
                location: None,
                status: ProjectStatus::InProgress,
                client_user_ids: vec![],
            },
        );
        let error = world
            .service
            .handover_project(world.admin, handover_request(incomplete))
            .await
            .expect_err("incomplete project");
        assert_eq!(
            error.parts(),
            (
                409,
                "conflict",
                "project must be completed before handover".into()
            )
        );
        let error = world
            .service
            .handover_project(world.admin, handover_request(ProjectId(Uuid::new_v4())))
            .await
            .expect_err("missing project");
        assert_eq!(
            error.parts(),
            (404, "not_found", "project not found".into())
        );
    }

    #[tokio::test]
    async fn handover_allows_admin_and_project_staff_but_not_other_members() {
        let world = world();
        let developer = UserId(Uuid::new_v4());
        world
            .access
            .project_role(world.workspace, world.project, developer, Role::Developer);
        let asset = world
            .service
            .handover_project(developer, handover_request(world.project))
            .await
            .expect("developer handover");
        assert_eq!(asset.created_by_user_id, developer);

        let other = build_world(MemoryStorage::default(), false);
        other
            .access
            .workspace_role(other.workspace, other.manager, Role::PropertyManager);
        let error = other
            .service
            .handover_project(other.manager, handover_request(other.project))
            .await
            .expect_err("manager");
        assert_eq!(error.parts().1, "forbidden");
        let error = other
            .service
            .handover_project(other.outsider, handover_request(other.project))
            .await
            .expect_err("outsider");
        assert_eq!(error.parts().2, "workspace not found");

        let client_owner = build_world(MemoryStorage::default(), false);
        let asset = client_owner
            .service
            .handover_project(client_owner.client, handover_request(client_owner.project))
            .await
            .expect("project client handover");
        assert_eq!(asset.created_by_user_id, client_owner.client);
    }

    #[tokio::test]
    async fn external_asset_allows_admin_or_client_and_grants_client_membership() {
        let world = world();
        let asset = world
            .service
            .create_external_asset(world.admin, external_request(world.workspace))
            .await
            .expect("admin external");
        assert_eq!(asset.source_type, AssetSourceType::ExternalDirect);
        assert_eq!(asset.source_project_id, None);
        assert_eq!(asset.name, "Palm Court");
        assert_eq!(asset.location.as_deref(), Some("Victoria Island"));
        assert_eq!(asset.size, Some(120.5));
        assert_eq!(asset.status, AssetStatus::Active);
        assert!(world.memberships.0.lock().unwrap().is_empty());

        let client = UserId(Uuid::new_v4());
        world
            .access
            .workspace_role(world.workspace, client, Role::Client);
        let asset = world
            .service
            .create_external_asset(client, external_request(world.workspace))
            .await
            .expect("client external");
        assert_eq!(
            world.memberships.0.lock().unwrap().as_slice(),
            &[(world.workspace, asset.id, client)]
        );

        let developer = UserId(Uuid::new_v4());
        world
            .access
            .workspace_role(world.workspace, developer, Role::Developer);
        let error = world
            .service
            .create_external_asset(developer, external_request(world.workspace))
            .await
            .expect_err("developer");
        assert_eq!(error.parts().1, "forbidden");
        let error = world
            .service
            .create_external_asset(world.outsider, external_request(world.workspace))
            .await
            .expect_err("outsider");
        assert_eq!(error.parts().2, "workspace not found");

        let mut bad = external_request(world.workspace);
        bad.name = " ".into();
        let error = world
            .service
            .create_external_asset(world.admin, bad)
            .await
            .expect_err("invalid name");
        assert_eq!(error.parts().0, 400);
        let mut bad = external_request(world.workspace);
        bad.size = Some(-1.0);
        assert_eq!(
            world
                .service
                .create_external_asset(world.admin, bad)
                .await
                .expect_err("negative size")
                .parts()
                .0,
            400
        );
    }

    #[tokio::test]
    async fn asset_detail_and_list_are_scoped_to_asset_memberships() {
        let world = world();
        let first = make_external(&world).await;
        let second = make_external(&world).await;
        world
            .access
            .asset_role(world.workspace, first.id, world.client, Role::Client);
        world.access.asset_role(
            world.workspace,
            first.id,
            world.manager,
            Role::PropertyManager,
        );
        world
            .access
            .asset_role(world.workspace, first.id, world.tenant, Role::Tenant);

        let admin_list = world
            .service
            .list_accessible_assets(world.admin, world.workspace)
            .await
            .expect("admin list");
        assert_eq!(admin_list.len(), 2);
        for caller in [world.client, world.manager, world.tenant] {
            let list = world
                .service
                .list_accessible_assets(caller, world.workspace)
                .await
                .expect("scoped list");
            assert_eq!(
                list.iter().map(|a| a.id).collect::<Vec<_>>(),
                vec![first.id]
            );
            world
                .service
                .get_asset(caller, first.id)
                .await
                .expect("read own asset");
            assert_eq!(
                world
                    .service
                    .get_asset(caller, second.id)
                    .await
                    .expect_err("another asset")
                    .parts()
                    .1,
                "forbidden"
            );
        }
        let error = world
            .service
            .get_asset(world.outsider, first.id)
            .await
            .expect_err("outsider");
        assert_eq!(error.parts().2, "workspace not found");
    }

    #[tokio::test]
    async fn only_admin_or_client_updates_asset_details() {
        let world = world();
        let asset = make_external(&world).await;
        world
            .access
            .asset_role(world.workspace, asset.id, world.client, Role::Client);
        world.access.asset_role(
            world.workspace,
            asset.id,
            world.manager,
            Role::PropertyManager,
        );

        let updated = world
            .service
            .update_asset(
                world.client,
                asset.id,
                UpdateAsset {
                    name: Some("New Name".into()),
                    asset_type: Some(AssetType::Commercial),
                    location: Some(None),
                    size: Some(Some(200.0)),
                    bedrooms: Some(None),
                    bathrooms: Some(Some(4)),
                    status: Some(AssetStatus::Maintenance),
                },
            )
            .await
            .expect("client update");
        assert_eq!(updated.name, "New Name");
        assert_eq!(updated.asset_type, AssetType::Commercial);
        assert_eq!(updated.location, None);
        assert_eq!(updated.size, Some(200.0));
        assert_eq!(updated.bedrooms, None);
        assert_eq!(updated.bathrooms, Some(4));
        assert_eq!(updated.status, AssetStatus::Maintenance);

        let error = world
            .service
            .update_asset(
                world.manager,
                asset.id,
                UpdateAsset {
                    status: Some(AssetStatus::Archived),
                    name: None,
                    asset_type: None,
                    location: None,
                    size: None,
                    bedrooms: None,
                    bathrooms: None,
                },
            )
            .await
            .expect_err("manager update");
        assert_eq!(error.parts().1, "forbidden");
    }

    #[tokio::test]
    async fn vault_documents_enforce_category_visibility_upload_and_delete_rules() {
        let world = world();
        let asset = make_external(&world).await;
        world
            .access
            .asset_role(world.workspace, asset.id, world.client, Role::Client);
        world.access.asset_role(
            world.workspace,
            asset.id,
            world.manager,
            Role::PropertyManager,
        );
        world
            .access
            .asset_role(world.workspace, asset.id, world.tenant, Role::Tenant);

        let deed = upload(
            &world,
            asset.id,
            world.client,
            "Title Deed",
            DocumentCategory::TitleDeed,
            false,
        )
        .await
        .expect("deed");
        let manual = upload(
            &world,
            asset.id,
            world.admin,
            "Manual",
            DocumentCategory::Manual,
            true,
        )
        .await
        .expect("manual");
        let warranty = upload(
            &world,
            asset.id,
            world.manager,
            "Warranty",
            DocumentCategory::Warranty,
            false,
        )
        .await
        .expect("manager operational upload");

        let error = upload(
            &world,
            asset.id,
            world.manager,
            "Deed",
            DocumentCategory::TitleDeed,
            false,
        )
        .await
        .expect_err("manager cannot upload deed");
        assert_eq!(error.parts().1, "forbidden");
        let error = upload(
            &world,
            asset.id,
            world.tenant,
            "Note",
            DocumentCategory::Other,
            true,
        )
        .await
        .expect_err("tenant upload");
        assert_eq!(error.parts().1, "forbidden");

        let tenant_docs = world
            .service
            .list_asset_documents(world.tenant, asset.id, None)
            .await
            .expect("tenant list");
        assert_eq!(
            tenant_docs.iter().map(|d| d.id).collect::<Vec<_>>(),
            vec![manual.id]
        );
        let manager_docs = world
            .service
            .list_asset_documents(world.manager, asset.id, None)
            .await
            .expect("manager list");
        assert_eq!(
            manager_docs.iter().map(|d| d.category).collect::<Vec<_>>(),
            vec![DocumentCategory::Manual, DocumentCategory::Warranty]
        );
        let all = world
            .service
            .list_asset_documents(world.client, asset.id, None)
            .await
            .expect("client list");
        assert_eq!(all.len(), 3);
        let filtered = world
            .service
            .list_asset_documents(world.client, asset.id, Some(DocumentCategory::Manual))
            .await
            .expect("filtered");
        assert_eq!(filtered.len(), 1);

        let manual_download = world
            .service
            .download_document(world.tenant, manual.id)
            .await
            .expect("tenant downloads manual");
        assert_eq!(manual_download.bytes, png_upload("x").bytes);
        assert_eq!(
            world
                .service
                .download_document(world.tenant, deed.id)
                .await
                .expect_err("tenant deed")
                .parts()
                .1,
            "forbidden"
        );
        assert_eq!(
            world
                .service
                .download_document(world.manager, deed.id)
                .await
                .expect_err("manager deed")
                .parts()
                .1,
            "forbidden"
        );

        assert_eq!(
            world
                .service
                .delete_document(world.manager, deed.id)
                .await
                .expect_err("manager delete")
                .parts()
                .1,
            "forbidden"
        );
        world
            .service
            .delete_document(world.client, manual.id)
            .await
            .expect("client deletes");
        assert!(
            !world
                .storage
                .0
                .lock()
                .unwrap()
                .contains_key(&manual.storage_key)
        );
        assert_eq!(
            world
                .service
                .delete_document(world.client, manual.id)
                .await
                .expect_err("gone")
                .parts()
                .1,
            "not_found"
        );
        let _ = (deed, warranty, asset);
    }

    #[tokio::test]
    async fn document_validation_and_storage_failure_keep_the_vault_consistent() {
        let world = world();
        let asset = make_external(&world).await;
        let request = UploadDocument {
            asset: asset.id,
            title: "  Blueprint  ".into(),
            category: DocumentCategory::Blueprint,
            expires_at: None,
            visible_to_tenant: false,
            file: DocumentUpload {
                file_name: r"C:\x\plan.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: b"%PDF-1.7 plan".to_vec(),
            },
        };
        let doc = world
            .service
            .upload_document(world.admin, request)
            .await
            .expect("blueprint");
        assert_eq!(doc.title, "Blueprint");
        assert_eq!(doc.file_name, "plan.pdf");
        assert_eq!(doc.content_type, "application/pdf");

        let bad = UploadDocument {
            asset: asset.id,
            title: "Bad".into(),
            category: DocumentCategory::Other,
            expires_at: None,
            visible_to_tenant: false,
            file: DocumentUpload {
                file_name: "bad.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: b"<html>".to_vec(),
            },
        };
        assert_eq!(
            world
                .service
                .upload_document(world.admin, bad)
                .await
                .expect_err("bad signature")
                .parts()
                .0,
            400
        );

        let broken = build_world(MemoryStorage::default(), true);
        let broken_asset = make_external(&broken).await;
        let request = UploadDocument {
            asset: broken_asset.id,
            title: "Plan".into(),
            category: DocumentCategory::Blueprint,
            expires_at: None,
            visible_to_tenant: false,
            file: png_upload("plan.png"),
        };
        assert_eq!(
            broken
                .service
                .upload_document(broken.admin, request)
                .await
                .expect_err("storage fails")
                .parts()
                .0,
            500
        );
        assert!(broken.store.snapshot().documents.is_empty());
    }

    #[tokio::test]
    async fn import_dry_run_commit_and_storage_bytes_are_auditable() {
        let world = world();
        let csv = b"name,asset_type,location,size,bedrooms,bathrooms\nVilla,residential,Lekki,120.5,3,2\nBad,house,,,,\n";
        let report = world
            .service
            .dry_run_import(
                world.admin,
                DryRunImport {
                    workspace: world.workspace,
                    file_name: "properties.csv".into(),
                    content_type: Some("text/csv".into()),
                    bytes: csv.to_vec(),
                },
            )
            .await
            .expect("dry run");
        assert_eq!(report.batch.status, ImportBatchStatus::Previewed);
        assert_eq!(report.batch.total_rows, 2);
        assert_eq!(report.batch.valid_count, 1);
        assert_eq!(report.batch.failed_count, 1);
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].row, 3);
        let expected_key = format!(
            "workspaces/{}/imports/{}.csv",
            world.workspace.0, report.batch.id.0
        );
        assert_eq!(report.batch.storage_key, expected_key);
        assert_eq!(
            world.storage.0.lock().unwrap().get(&expected_key),
            Some(&csv.to_vec())
        );
        let loaded = world
            .service
            .download_import(world.admin, report.batch.id)
            .await
            .expect("download");
        assert_eq!(loaded.bytes, csv);
        assert_eq!(loaded.batch.original_file_name, "properties.csv");
        let listed = world
            .service
            .list_imports(world.admin, world.workspace)
            .await
            .expect("history");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, report.batch.id);

        let error = world
            .service
            .commit_import(
                world.admin,
                CommitImport {
                    workspace: world.workspace,
                    batch: report.batch.id,
                    skip_invalid: false,
                },
            )
            .await
            .expect_err("invalid rows need skip");
        assert_eq!(error.parts().0, 400);
        assert!(world.store.snapshot().assets.is_empty());

        let committed = world
            .service
            .commit_import(
                world.admin,
                CommitImport {
                    workspace: world.workspace,
                    batch: report.batch.id,
                    skip_invalid: true,
                },
            )
            .await
            .expect("commit");
        assert_eq!(committed.batch.status, ImportBatchStatus::Committed);
        assert!(committed.batch.committed_at.is_some());
        let assets = world.store.snapshot().assets;
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].name, "Villa");
        assert_eq!(assets[0].source_type, AssetSourceType::ExternalDirect);
        assert_eq!(assets[0].import_batch_id, Some(report.batch.id));
        assert_eq!(assets[0].created_by_user_id, world.admin);
        assert_eq!(assets[0].bedrooms, Some(3));

        let error = world
            .service
            .commit_import(
                world.admin,
                CommitImport {
                    workspace: world.workspace,
                    batch: report.batch.id,
                    skip_invalid: true,
                },
            )
            .await
            .expect_err("double commit");
        assert_eq!(
            error.parts(),
            (409, "conflict", "import has already been committed".into())
        );

        let error = world
            .service
            .dry_run_import(
                world.admin,
                DryRunImport {
                    workspace: world.workspace,
                    file_name: "bad.csv".into(),
                    content_type: None,
                    bytes: b"not_a_header\n1\n".to_vec(),
                },
            )
            .await
            .expect_err("missing required header");
        assert_eq!(error.parts().0, 400);
        assert_eq!(world.store.snapshot().import_batches.len(), 1);
    }

    #[tokio::test]
    async fn import_access_is_owner_or_client_only() {
        let world = world();
        let csv = b"name,asset_type\nVilla,residential\n";
        let request = || DryRunImport {
            workspace: world.workspace,
            file_name: "p.csv".into(),
            content_type: None,
            bytes: csv.to_vec(),
        };
        world
            .access
            .workspace_role(world.workspace, world.client, Role::Client);
        world
            .access
            .workspace_role(world.workspace, world.manager, Role::PropertyManager);
        world
            .access
            .workspace_role(world.workspace, world.tenant, Role::Tenant);
        let report = world
            .service
            .dry_run_import(world.client, request())
            .await
            .expect("client import");
        for caller in [world.manager, world.tenant] {
            assert_eq!(
                world
                    .service
                    .dry_run_import(caller, request())
                    .await
                    .expect_err("forbidden")
                    .parts()
                    .1,
                "forbidden"
            );
            assert_eq!(
                world
                    .service
                    .list_imports(caller, world.workspace)
                    .await
                    .expect_err("forbidden")
                    .parts()
                    .1,
                "forbidden"
            );
        }
        assert_eq!(
            world
                .service
                .dry_run_import(world.outsider, request())
                .await
                .expect_err("outsider")
                .parts()
                .2,
            "workspace not found"
        );
        let _ = report;
    }

    #[tokio::test]
    async fn project_asset_lookup_checks_project_access() {
        let world = world();
        assert_eq!(
            world
                .service
                .project_asset_id(world.admin, world.project)
                .await
                .expect("lookup"),
            None
        );
        let asset = world
            .service
            .handover_project(world.admin, handover_request(world.project))
            .await
            .expect("handover");
        assert_eq!(
            world
                .service
                .project_asset_id(world.client, world.project)
                .await
                .expect("client lookup"),
            Some(asset.id)
        );
        let error = world
            .service
            .project_asset_id(world.outsider, world.project)
            .await
            .expect_err("outsider lookup");
        assert_eq!(error.parts().2, "workspace not found");
    }
}
