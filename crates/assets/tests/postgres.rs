use chrono::{NaiveDate, Utc};
use propty_assets::adapters::postgres::Postgres;
use propty_assets::domain::{Asset, AssetDocument, ImportBatch};
use propty_assets::ports::outbound::Transactor;
use propty_core::{
    AssetDocumentId, AssetId, AssetSourceType, AssetStatus, AssetType, DocumentCategory,
    ImportBatchId, ImportBatchStatus, ImportFormat, ProjectId, UserId, WorkspaceId,
};
use sqlx::PgPool;
use uuid::Uuid;

async fn seed(pool: &PgPool) -> (UserId, WorkspaceId, ProjectId) {
    let user = UserId(Uuid::new_v4());
    let workspace = WorkspaceId(Uuid::new_v4());
    let project = ProjectId(Uuid::new_v4());
    sqlx::query(
        "insert into users (id, email, password_hash, full_name) values ($1, $2, 'hash', 'Owner')",
    )
    .bind(user.0)
    .bind(format!("owner-{}@example.com", user.0))
    .execute(pool)
    .await
    .expect("a user");
    sqlx::query(
        "insert into workspaces (id, name, slug, created_by, owner_role) values ($1, 'Acme', $2, $3, 'developer')",
    )
    .bind(workspace.0)
    .bind(format!("acme-{}", workspace.0.simple()))
    .bind(user.0)
    .execute(pool)
    .await
    .expect("a workspace");
    sqlx::query(
        "insert into projects (id, workspace_id, name, planned_budget_amount, currency, status, start_date, target_completion_date, created_by)
         values ($1, $2, 'Lekki Villa', 1000.00, 'NGN', 'completed', '2026-01-01', '2026-12-01', $3)",
    )
    .bind(project.0)
    .bind(workspace.0)
    .bind(user.0)
    .execute(pool)
    .await
    .expect("a project");
    (user, workspace, project)
}

fn now() -> chrono::DateTime<Utc> {
    let at = Utc::now();
    chrono::DateTime::from_timestamp_micros(at.timestamp_micros()).expect("microseconds")
}

#[sqlx::test(migrations = "../../migrations")]
async fn assets_round_trip_and_a_project_hands_over_once(pool: PgPool) {
    let (user, workspace, project) = seed(&pool).await;
    let postgres = Postgres::new(pool.clone());

    let mut tx = postgres.begin().await.expect("begin");
    let handover = Asset {
        id: AssetId(Uuid::new_v4()),
        workspace_id: workspace,
        source_type: AssetSourceType::ProjectHandover,
        source_project_id: Some(project),
        name: "Lekki Villa".into(),
        asset_type: AssetType::Residential,
        location: Some("Plot 7, Lekki".into()),
        size: Some(240.5),
        bedrooms: Some(4),
        bathrooms: Some(3),
        status: AssetStatus::Active,
        import_batch_id: None,
        created_by_user_id: user,
        handed_over_at: Some(now()),
        created_at: now(),
        updated_at: now(),
    };
    tx.create_asset(&handover).await.expect("handover asset");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_asset(handover.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found, handover);
    assert_eq!(
        tx.find_asset_by_source_project(project)
            .await
            .expect("by project")
            .map(|a| a.id),
        Some(handover.id)
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_asset(&Asset {
            id: AssetId(Uuid::new_v4()),
            ..handover.clone()
        })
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
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    let external = Asset {
        id: AssetId(Uuid::new_v4()),
        workspace_id: workspace,
        source_type: AssetSourceType::ExternalDirect,
        source_project_id: None,
        name: "Palm Court".into(),
        asset_type: AssetType::Commercial,
        location: None,
        size: None,
        bedrooms: None,
        bathrooms: None,
        status: AssetStatus::Vacant,
        import_batch_id: None,
        created_by_user_id: user,
        handed_over_at: None,
        created_at: now(),
        updated_at: now(),
    };
    tx.create_asset(&external).await.expect("external asset");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let list = tx.list_workspace_assets(workspace).await.expect("list");
    assert_eq!(list.len(), 2);
    let only = tx
        .list_assets_by_ids(workspace, &[external.id])
        .await
        .expect("by ids");
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].id, external.id);
    assert!(
        tx.list_assets_by_ids(workspace, &[])
            .await
            .expect("empty")
            .is_empty()
    );

    let mut updated = external.clone();
    updated.name = "Palm Court Updated".into();
    updated.status = AssetStatus::Maintenance;
    updated.updated_at = now();
    tx.update_asset(&updated).await.expect("update");
    assert_eq!(
        tx.find_asset(external.id)
            .await
            .expect("find")
            .expect("found")
            .name,
        "Palm Court Updated"
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn documents_round_trip_filter_and_delete(pool: PgPool) {
    let (user, workspace, _) = seed(&pool).await;
    let postgres = Postgres::new(pool);
    let asset = Asset {
        id: AssetId(Uuid::new_v4()),
        workspace_id: workspace,
        source_type: AssetSourceType::ExternalDirect,
        source_project_id: None,
        name: "Vault".into(),
        asset_type: AssetType::Unit,
        location: None,
        size: None,
        bedrooms: None,
        bathrooms: None,
        status: AssetStatus::Active,
        import_batch_id: None,
        created_by_user_id: user,
        handed_over_at: None,
        created_at: now(),
        updated_at: now(),
    };
    let create_doc = |title: &str, category, visible| AssetDocument {
        id: AssetDocumentId(Uuid::new_v4()),
        asset_id: asset.id,
        title: title.into(),
        category,
        expires_at: Some(NaiveDate::from_ymd_opt(2027, 1, 1).unwrap()),
        visible_to_tenant: visible,
        storage_key: format!("key-{}", Uuid::new_v4()),
        file_name: "doc.pdf".into(),
        content_type: "application/pdf".into(),
        file_size_bytes: 12,
        uploaded_by_user_id: user,
        created_at: now(),
        updated_at: now(),
    };
    let deed = create_doc("Deed", DocumentCategory::TitleDeed, false);
    let manual = create_doc("Manual", DocumentCategory::Manual, true);

    let mut tx = postgres.begin().await.expect("begin");
    tx.create_asset(&asset).await.expect("asset");
    tx.create_document(&deed).await.expect("deed");
    tx.create_document(&manual).await.expect("manual");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_document(manual.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found, manual);
    assert_eq!(
        tx.list_asset_documents(asset.id, None)
            .await
            .expect("list")
            .len(),
        2
    );
    let manuals = tx
        .list_asset_documents(asset.id, Some(DocumentCategory::Manual))
        .await
        .expect("filtered");
    assert_eq!(manuals.len(), 1);
    assert_eq!(manuals[0].id, manual.id);
    tx.delete_document(deed.id).await.expect("delete");
    assert_eq!(tx.find_document(deed.id).await.expect("find"), None);
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn import_batches_round_trip_and_assets_reference_their_batch(pool: PgPool) {
    let (user, workspace, _) = seed(&pool).await;
    let postgres = Postgres::new(pool);
    let batch = ImportBatch {
        id: ImportBatchId(Uuid::new_v4()),
        workspace_id: workspace,
        uploaded_by_user_id: user,
        format: ImportFormat::Csv,
        original_file_name: "assets.csv".into(),
        storage_key: format!("workspaces/{}/imports/{}.csv", workspace.0, Uuid::new_v4()),
        file_size_bytes: 42,
        total_rows: 2,
        valid_count: 1,
        failed_count: 1,
        status: ImportBatchStatus::Previewed,
        created_at: now(),
        committed_at: None,
    };
    let mut tx = postgres.begin().await.expect("begin");
    tx.create_import_batch(&batch).await.expect("create batch");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let listed = tx
        .list_import_batches(workspace)
        .await
        .expect("list batches");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0], batch);
    assert_eq!(
        tx.find_import_batch(batch.id)
            .await
            .expect("find")
            .expect("found"),
        batch
    );
    assert_eq!(
        tx.find_import_batch(ImportBatchId(Uuid::new_v4()))
            .await
            .expect("missing"),
        None
    );
    let committed_at = now();
    tx.mark_import_committed(batch.id, committed_at)
        .await
        .expect("commit batch");
    let error = tx
        .mark_import_committed(batch.id, committed_at)
        .await
        .expect_err("already committed");
    assert_eq!(
        error.parts(),
        (409, "conflict", "import has already been committed".into())
    );
    let stored = tx
        .find_import_batch(batch.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(stored.status, ImportBatchStatus::Committed);
    assert_eq!(stored.committed_at, Some(committed_at));

    let asset = Asset {
        id: AssetId(Uuid::new_v4()),
        workspace_id: workspace,
        source_type: AssetSourceType::ExternalDirect,
        source_project_id: None,
        name: "Imported".into(),
        asset_type: AssetType::Residential,
        location: None,
        size: None,
        bedrooms: None,
        bathrooms: None,
        status: AssetStatus::Active,
        import_batch_id: Some(batch.id),
        created_by_user_id: user,
        handed_over_at: None,
        created_at: now(),
        updated_at: now(),
    };
    tx.create_asset(&asset).await.expect("imported asset");
    tx.commit().await.expect("commit");
    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_asset(asset.id)
        .await
        .expect("find asset")
        .expect("found");
    assert_eq!(found.import_batch_id, Some(batch.id));
    tx.commit().await.expect("commit");
}
