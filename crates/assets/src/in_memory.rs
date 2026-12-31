use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{
    AppError, AssetDocumentId, AssetId, AssetSourceType, DocumentCategory, ImportBatchId,
    ImportBatchStatus, ProjectId, WorkspaceId,
};

use crate::domain::{Asset, AssetDocument, ImportBatch};
use crate::ports::*;

#[derive(Clone, Default)]
pub struct Data {
    pub assets: Vec<Asset>,
    pub documents: Vec<AssetDocument>,
    pub import_batches: Vec<ImportBatch>,
}

#[derive(Clone, Default)]
pub struct InMemory(pub Arc<Mutex<Data>>);

impl InMemory {
    pub fn edit(&self, change: impl FnOnce(&mut Data)) {
        change(&mut self.0.lock().unwrap());
    }

    pub fn snapshot(&self) -> Data {
        self.0.lock().unwrap().clone()
    }
}

struct Tx {
    shared: Arc<Mutex<Data>>,
    data: Data,
}

#[async_trait]
impl Transactor for InMemory {
    async fn begin(&self) -> Result<Box<dyn Transaction>, AppError> {
        Ok(Box::new(Tx {
            shared: self.0.clone(),
            data: self.snapshot(),
        }))
    }
}

#[async_trait]
impl Transaction for Tx {
    async fn commit(self: Box<Self>) -> Result<(), AppError> {
        let Tx { shared, data } = *self;
        *shared.lock().unwrap() = data;
        Ok(())
    }
}

fn order_assets(mut assets: Vec<Asset>) -> Vec<Asset> {
    assets.sort_by_key(|asset| (asset.created_at, asset.id.0));
    assets
}

#[async_trait]
impl AssetRepository for Tx {
    async fn create_asset(&mut self, asset: &Asset) -> Result<(), AppError> {
        if let Some(project) = asset.source_project_id
            && self
                .data
                .assets
                .iter()
                .any(|other| other.source_project_id == Some(project))
        {
            return Err(AppError::Conflict(
                "Project has already been handed over".into(),
            ));
        }
        if self.data.assets.iter().any(|other| other.id == asset.id) {
            return Err(AppError::Conflict(
                "a record with these values already exists".into(),
            ));
        }
        self.data.assets.push(asset.clone());
        Ok(())
    }

    async fn find_asset(&mut self, id: AssetId) -> Result<Option<Asset>, AppError> {
        Ok(self
            .data
            .assets
            .iter()
            .find(|asset| asset.id == id)
            .cloned())
    }

    async fn find_asset_by_source_project(
        &mut self,
        project: ProjectId,
    ) -> Result<Option<Asset>, AppError> {
        Ok(self
            .data
            .assets
            .iter()
            .find(|asset| {
                asset.source_type == AssetSourceType::ProjectHandover
                    && asset.source_project_id == Some(project)
            })
            .cloned())
    }

    async fn list_workspace_assets(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<Asset>, AppError> {
        Ok(order_assets(
            self.data
                .assets
                .iter()
                .filter(|asset| asset.workspace_id == workspace)
                .cloned()
                .collect(),
        ))
    }

    async fn list_assets_by_ids(
        &mut self,
        workspace: WorkspaceId,
        ids: &[AssetId],
    ) -> Result<Vec<Asset>, AppError> {
        Ok(order_assets(
            self.data
                .assets
                .iter()
                .filter(|asset| asset.workspace_id == workspace && ids.contains(&asset.id))
                .cloned()
                .collect(),
        ))
    }

    async fn update_asset(&mut self, asset: &Asset) -> Result<(), AppError> {
        let current = self
            .data
            .assets
            .iter_mut()
            .find(|current| current.id == asset.id)
            .ok_or_else(|| AppError::NotFound("asset".into()))?;
        *current = asset.clone();
        Ok(())
    }
}

#[async_trait]
impl DocumentRepository for Tx {
    async fn create_document(&mut self, document: &AssetDocument) -> Result<(), AppError> {
        if self
            .data
            .documents
            .iter()
            .any(|other| other.id == document.id || other.storage_key == document.storage_key)
        {
            return Err(AppError::Conflict(
                "a record with these values already exists".into(),
            ));
        }
        self.data.documents.push(document.clone());
        Ok(())
    }

    async fn find_document(
        &mut self,
        id: AssetDocumentId,
    ) -> Result<Option<AssetDocument>, AppError> {
        Ok(self
            .data
            .documents
            .iter()
            .find(|document| document.id == id)
            .cloned())
    }

    async fn list_asset_documents(
        &mut self,
        asset: AssetId,
        category: Option<DocumentCategory>,
    ) -> Result<Vec<AssetDocument>, AppError> {
        let mut documents: Vec<AssetDocument> = self
            .data
            .documents
            .iter()
            .filter(|document| document.asset_id == asset)
            .filter(|document| category.is_none_or(|wanted| document.category == wanted))
            .cloned()
            .collect();
        documents.sort_by_key(|document| (document.created_at, document.id.0));
        Ok(documents)
    }

    async fn delete_document(&mut self, id: AssetDocumentId) -> Result<(), AppError> {
        let before = self.data.documents.len();
        self.data.documents.retain(|document| document.id != id);
        if self.data.documents.len() == before {
            return Err(AppError::NotFound("document".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl ImportBatchRepository for Tx {
    async fn create_import_batch(&mut self, batch: &ImportBatch) -> Result<(), AppError> {
        if self
            .data
            .import_batches
            .iter()
            .any(|other| other.id == batch.id || other.storage_key == batch.storage_key)
        {
            return Err(AppError::Conflict(
                "a record with these values already exists".into(),
            ));
        }
        self.data.import_batches.push(batch.clone());
        Ok(())
    }

    async fn find_import_batch(
        &mut self,
        id: ImportBatchId,
    ) -> Result<Option<ImportBatch>, AppError> {
        Ok(self
            .data
            .import_batches
            .iter()
            .find(|batch| batch.id == id)
            .cloned())
    }

    async fn list_import_batches(
        &mut self,
        workspace: WorkspaceId,
    ) -> Result<Vec<ImportBatch>, AppError> {
        let mut batches: Vec<ImportBatch> = self
            .data
            .import_batches
            .iter()
            .filter(|batch| batch.workspace_id == workspace)
            .cloned()
            .collect();
        batches.sort_by_key(|batch| std::cmp::Reverse((batch.created_at, batch.id.0)));
        Ok(batches)
    }

    async fn mark_import_committed(
        &mut self,
        id: ImportBatchId,
        at: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let batch = self
            .data
            .import_batches
            .iter_mut()
            .find(|batch| batch.id == id && batch.status == ImportBatchStatus::Previewed)
            .ok_or_else(|| AppError::Conflict("import has already been committed".into()))?;
        batch.status = ImportBatchStatus::Committed;
        batch.committed_at = Some(at);
        Ok(())
    }

    async fn mark_import_failed(&mut self, id: ImportBatchId) -> Result<(), AppError> {
        let batch = self
            .data
            .import_batches
            .iter_mut()
            .find(|batch| batch.id == id && batch.status == ImportBatchStatus::Previewed)
            .ok_or_else(|| AppError::NotFound("import".into()))?;
        batch.status = ImportBatchStatus::Failed;
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct MemoryStorage(pub Arc<Mutex<HashMap<String, Vec<u8>>>>);

#[async_trait]
impl StoragePort for MemoryStorage {
    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), AppError> {
        self.0
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
        Ok(())
    }

    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }

    async fn delete(&self, key: &str) -> Result<(), AppError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct BrokenStorage;

#[async_trait]
impl StoragePort for BrokenStorage {
    async fn put(&self, key: &str, _bytes: &[u8]) -> Result<(), AppError> {
        Err(AppError::Internal(anyhow::anyhow!(
            "the storage is broken for {key}"
        )))
    }

    async fn get(&self, _key: &str) -> Result<Option<Vec<u8>>, AppError> {
        Ok(None)
    }

    async fn delete(&self, _key: &str) -> Result<(), AppError> {
        Ok(())
    }
}
