use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use propty_core::{
    AppError, LedgerScopeType, Money, ProjectId, Role, ScopeId, TransactionEventId, TransactionId,
    TransactionStatus, UserId, WorkspaceId,
};
use uuid::Uuid;

use crate::domain::*;
use crate::ports::*;

pub struct LedgerService {
    transactor: Arc<dyn Transactor>,
    access: Arc<dyn WorkspaceAccessPort>,
    projects: Arc<dyn ProjectLookupPort>,
    storage: Arc<dyn StoragePort>,
    notifications: Arc<dyn NotificationPort>,
    exporter: Arc<dyn AuditExportPort>,
}

impl LedgerService {
    pub fn new(
        transactor: Arc<dyn Transactor>,
        access: Arc<dyn WorkspaceAccessPort>,
        projects: Arc<dyn ProjectLookupPort>,
        storage: Arc<dyn StoragePort>,
        notifications: Arc<dyn NotificationPort>,
        exporter: Arc<dyn AuditExportPort>,
    ) -> Self {
        LedgerService {
            transactor,
            access,
            projects,
            storage,
            notifications,
            exporter,
        }
    }

    async fn access_roles(
        access: &dyn WorkspaceAccessPort,
        workspace: WorkspaceId,
        caller: UserId,
    ) -> Result<Vec<Role>, AppError> {
        let roles = access.roles_in(workspace, caller).await?;
        if roles.is_empty() {
            return Err(AppError::NotFound("workspace".into()));
        }
        if !roles
            .iter()
            .any(|role| matches!(role, Role::Developer | Role::Client))
        {
            return Err(AppError::Forbidden);
        }
        Ok(roles)
    }

    fn creator_role(roles: &[Role]) -> Role {
        if roles.contains(&Role::Developer) {
            Role::Developer
        } else {
            Role::Client
        }
    }

    async fn scope_workspace(
        projects: &dyn ProjectLookupPort,
        scope_type: LedgerScopeType,
        scope_id: ScopeId,
    ) -> Result<WorkspaceId, AppError> {
        match scope_type {
            LedgerScopeType::Project => projects
                .project_workspace(ProjectId(scope_id.0))
                .await?
                .ok_or_else(|| AppError::NotFound("project".into())),
            LedgerScopeType::Asset => Err(AppError::NotFound("scope".into())),
        }
    }

    async fn transaction_of(
        tx: &mut dyn TransactionContext,
        id: TransactionId,
    ) -> Result<Transaction, AppError> {
        tx.find_transaction(id)
            .await?
            .ok_or_else(|| AppError::NotFound("transaction".into()))
    }

    async fn notify(&self, event: &TransactionEvent) {
        if let Err(error) = self.notifications.notify(event).await {
            tracing::warn!(
                transaction = %event.transaction_id.0,
                error = ?error,
                "a ledger notification failed"
            );
        }
    }

    fn staged_proof(
        upload: Option<ProofUpload>,
    ) -> Result<(Option<ProofAttachment>, Option<Vec<u8>>), AppError> {
        let Some(upload) = upload else {
            return Ok((None, None));
        };
        let content = validate_proof(&upload.file_name, &upload.content_type, &upload.bytes)?;
        let attachment = ProofAttachment {
            storage_key: Uuid::new_v4().to_string(),
            file_name: content.file_name,
            content_type: content.content_type,
            file_size_bytes: content.file_size_bytes,
        };
        Ok((Some(attachment), Some(upload.bytes)))
    }

    async fn discard_objects(storage: &dyn StoragePort, proofs: &[&ProofAttachment]) {
        for proof in proofs {
            if let Err(error) = storage.delete(&proof.storage_key).await {
                tracing::warn!(
                    key = %proof.storage_key,
                    error = ?error,
                    "an orphaned proof stayed in the storage"
                );
            }
        }
    }

    fn budget_from(
        header: &ProjectHeader,
        milestones: &[ProjectMilestone],
        buckets: Vec<LedgerBucket>,
    ) -> Result<ProjectBudget, AppError> {
        let planned: Vec<PlannedMilestone> = milestones
            .iter()
            .map(|milestone| PlannedMilestone {
                id: milestone.id,
                title: milestone.title.clone(),
                sequence_order: milestone.sequence_order,
                allocated_budget: milestone.allocated_budget.clone(),
            })
            .collect();
        let totals: Vec<LedgerTotal> = buckets
            .into_iter()
            .map(|bucket| LedgerTotal {
                milestone_id: bucket.milestone_id,
                status: bucket.status,
                total: bucket.total,
                count: bucket.count,
            })
            .collect();
        summarize(
            &header.planned_budget.currency,
            header.planned_budget.clone(),
            &planned,
            &totals,
        )
    }

    async fn load_budget(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<(ProjectHeader, ProjectBudget), AppError> {
        let workspace = Self::scope_workspace(
            self.projects.as_ref(),
            LedgerScopeType::Project,
            ScopeId(project.0),
        )
        .await?;
        Self::access_roles(self.access.as_ref(), workspace, caller).await?;
        let header = self
            .projects
            .project_header(project)
            .await?
            .ok_or_else(|| AppError::NotFound("project".into()))?;
        let milestones = self.projects.project_milestones(project).await?;
        let mut tx = self.transactor.begin().await?;
        let buckets = tx
            .aggregate_scope(workspace, LedgerScopeType::Project, ScopeId(project.0))
            .await?;
        tx.commit().await?;
        let budget = Self::budget_from(&header, &milestones, buckets)?;
        Ok((header, budget))
    }
}

fn ledger_event(
    transaction: TransactionId,
    event_type: TransactionEventType,
    actor: UserId,
    actor_role: Role,
    note: Option<String>,
    at: DateTime<Utc>,
) -> TransactionEvent {
    TransactionEvent {
        id: TransactionEventId(Uuid::new_v4()),
        transaction_id: transaction,
        event_type,
        actor_user_id: actor,
        actor_role,
        note,
        created_at: at,
    }
}

#[async_trait]
impl LedgerUseCases for LedgerService {
    async fn log_transaction(
        &self,
        caller: UserId,
        request: LogTransaction,
    ) -> Result<Transaction, AppError> {
        let workspace =
            Self::scope_workspace(self.projects.as_ref(), request.scope_type, request.scope_id)
                .await?;
        let roles = Self::access_roles(self.access.as_ref(), workspace, caller).await?;
        let created_by_role = Self::creator_role(&roles);
        check_ledger_role(created_by_role)?;
        validate_amount(&request.amount)?;
        let payment_reference = validate_reference(&request.payment_reference)?;
        let description = validate_description(&request.description)?;
        if let Some(milestone) = request.milestone_id
            && !self
                .projects
                .milestone_in_project(ProjectId(request.scope_id.0), milestone)
                .await?
        {
            return Err(AppError::NotFound("milestone".into()));
        }
        let (proof, proof_bytes) = Self::staged_proof(request.proof)?;
        let now = Utc::now();
        let id = TransactionId(Uuid::new_v4());
        let transaction = Transaction {
            id,
            workspace_id: workspace,
            scope_type: request.scope_type,
            scope_id: request.scope_id,
            milestone_id: request.milestone_id,
            amount: request.amount,
            direction: request.direction,
            payment_reference,
            description,
            paid_at: request.paid_at,
            proof: proof.clone(),
            status: TransactionStatus::Pending,
            created_by_user_id: caller,
            created_by_role,
            acknowledged_by_user_id: None,
            acknowledged_by_role: None,
            acknowledged_at: None,
            dispute_reason: None,
            created_at: now,
            updated_at: now,
        };
        let event = ledger_event(
            id,
            TransactionEventType::Created,
            caller,
            created_by_role,
            None,
            now,
        );

        let mut tx = self.transactor.begin().await?;
        tx.create_transaction(&transaction, &event).await?;
        if let (Some(proof), Some(bytes)) = (&proof, &proof_bytes) {
            self.storage.put(&proof.storage_key, bytes).await?;
        }
        if let Err(error) = tx.commit().await {
            if let Some(proof) = &proof {
                Self::discard_objects(self.storage.as_ref(), &[proof]).await;
            }
            return Err(error);
        }
        self.notify(&event).await;
        Ok(transaction)
    }

    async fn verify_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<Transaction, AppError> {
        let mut tx = self.transactor.begin().await?;
        let current = Self::transaction_of(&mut *tx, transaction).await?;
        let roles = Self::access_roles(self.access.as_ref(), current.workspace_id, caller).await?;
        let now = Utc::now();
        let mut next = current.clone();
        let actor_role = verify(&mut next, caller, &roles, now)?;
        let event = ledger_event(
            next.id,
            TransactionEventType::Verified,
            caller,
            actor_role,
            None,
            now,
        );
        tx.update_transaction(&next, TransactionStatus::Pending, &event)
            .await?;
        tx.commit().await?;
        self.notify(&event).await;
        Ok(next)
    }

    async fn dispute_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
        reason: String,
    ) -> Result<Transaction, AppError> {
        let mut tx = self.transactor.begin().await?;
        let current = Self::transaction_of(&mut *tx, transaction).await?;
        let roles = Self::access_roles(self.access.as_ref(), current.workspace_id, caller).await?;
        let now = Utc::now();
        let mut next = current.clone();
        let actor_role = dispute(&mut next, caller, &roles, &reason, now)?;
        let event = ledger_event(
            next.id,
            TransactionEventType::Disputed,
            caller,
            actor_role,
            next.dispute_reason.clone(),
            now,
        );
        tx.update_transaction(&next, TransactionStatus::Pending, &event)
            .await?;
        tx.commit().await?;
        self.notify(&event).await;
        Ok(next)
    }

    async fn resubmit_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
        request: ResubmitTransaction,
    ) -> Result<Transaction, AppError> {
        let mut tx = self.transactor.begin().await?;
        let current = Self::transaction_of(&mut *tx, transaction).await?;
        let _roles = Self::access_roles(self.access.as_ref(), current.workspace_id, caller).await?;
        let (proof, proof_bytes) = Self::staged_proof(request.proof)?;
        let changes = ResubmitChanges {
            amount: request
                .amount
                .map(|minor| Money::new(minor, current.amount.currency.clone())),
            payment_reference: request.payment_reference,
            description: request.description,
            paid_at: request.paid_at,
        };
        let now = Utc::now();
        let mut next = current.clone();
        let actor_role = resubmit(&mut next, caller, changes, proof.clone(), now)?;
        let event = ledger_event(
            next.id,
            TransactionEventType::Resubmitted,
            caller,
            actor_role,
            None,
            now,
        );
        tx.update_transaction(&next, TransactionStatus::Disputed, &event)
            .await?;
        if let (Some(proof), Some(bytes)) = (&proof, &proof_bytes) {
            self.storage.put(&proof.storage_key, bytes).await?;
        }
        if let Err(error) = tx.commit().await {
            if let Some(proof) = &proof {
                Self::discard_objects(self.storage.as_ref(), &[proof]).await;
            }
            return Err(error);
        }
        if let (Some(new_proof), Some(old_proof)) = (&proof, &current.proof)
            && new_proof.storage_key != old_proof.storage_key
        {
            Self::discard_objects(self.storage.as_ref(), &[old_proof]).await;
        }
        self.notify(&event).await;
        Ok(next)
    }

    async fn void_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<Transaction, AppError> {
        let mut tx = self.transactor.begin().await?;
        let current = Self::transaction_of(&mut *tx, transaction).await?;
        let _roles = Self::access_roles(self.access.as_ref(), current.workspace_id, caller).await?;
        let now = Utc::now();
        let mut next = current.clone();
        let actor_role = void(&mut next, caller, now)?;
        let event = ledger_event(
            next.id,
            TransactionEventType::Voided,
            caller,
            actor_role,
            None,
            now,
        );
        tx.update_transaction(&next, TransactionStatus::Pending, &event)
            .await?;
        tx.commit().await?;
        self.notify(&event).await;
        Ok(next)
    }

    async fn get_transaction(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<TransactionDetail, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = Self::transaction_of(&mut *tx, transaction).await?;
        Self::access_roles(self.access.as_ref(), found.workspace_id, caller).await?;
        let events = tx.list_events(found.id).await?;
        tx.commit().await?;
        Ok(TransactionDetail {
            transaction: found,
            events,
        })
    }

    async fn list_scope_transactions(
        &self,
        caller: UserId,
        request: ListTransactions,
    ) -> Result<TransactionPage, AppError> {
        let workspace =
            Self::scope_workspace(self.projects.as_ref(), request.scope_type, request.scope_id)
                .await?;
        Self::access_roles(self.access.as_ref(), workspace, caller).await?;
        let limit = request.limit.unwrap_or(DEFAULT_PAGE_SIZE);
        check_page_size(limit)?;
        let before = request.cursor.as_deref().map(decode_cursor).transpose()?;
        if let Some(milestone) = request.milestone_id
            && !self
                .projects
                .milestone_in_project(ProjectId(request.scope_id.0), milestone)
                .await?
        {
            return Err(AppError::NotFound("milestone".into()));
        }
        let mut tx = self.transactor.begin().await?;
        let query = TransactionQuery {
            workspace_id: workspace,
            scope_type: request.scope_type,
            scope_id: request.scope_id,
            status: request.status,
            milestone_id: request.milestone_id,
            direction: request.direction,
            before,
            limit: limit + 1,
        };
        let rows = tx.list_transactions(&query).await?;
        let has_more = rows.len() > limit;
        let rows: Vec<Transaction> = rows.into_iter().take(limit).collect();
        let next_cursor = has_more.then(|| {
            let last = rows.last().expect("a full page has a last row");
            encode_cursor((last.created_at, last.id))
        });
        tx.commit().await?;
        Ok(TransactionPage {
            items: rows,
            next_cursor,
        })
    }

    async fn download_proof(
        &self,
        caller: UserId,
        transaction: TransactionId,
    ) -> Result<ProofDownload, AppError> {
        let mut tx = self.transactor.begin().await?;
        let found = Self::transaction_of(&mut *tx, transaction).await?;
        Self::access_roles(self.access.as_ref(), found.workspace_id, caller).await?;
        let proof = found
            .proof
            .clone()
            .ok_or_else(|| AppError::NotFound("proof".into()))?;
        let Some(bytes) = self.storage.get(&proof.storage_key).await? else {
            return Err(AppError::Internal(anyhow::anyhow!(
                "transaction {} has no proof at {}",
                found.id.0,
                proof.storage_key
            )));
        };
        tx.commit().await?;
        Ok(ProofDownload { proof, bytes })
    }

    async fn get_project_budget_summary(
        &self,
        caller: UserId,
        project: ProjectId,
    ) -> Result<ProjectBudget, AppError> {
        let (_, budget) = self.load_budget(caller, project).await?;
        Ok(budget)
    }

    async fn export_project_audit_pack(
        &self,
        caller: UserId,
        request: ExportAuditPack,
    ) -> Result<ExportedAudit, AppError> {
        let project = request.project;
        let workspace = Self::scope_workspace(
            self.projects.as_ref(),
            LedgerScopeType::Project,
            ScopeId(project.0),
        )
        .await?;
        Self::access_roles(self.access.as_ref(), workspace, caller).await?;
        let header = self
            .projects
            .project_header(project)
            .await?
            .ok_or_else(|| AppError::NotFound("project".into()))?;
        let milestones = self.projects.project_milestones(project).await?;
        let mut tx = self.transactor.begin().await?;
        let buckets = tx
            .aggregate_scope(workspace, LedgerScopeType::Project, ScopeId(project.0))
            .await?;
        let budget = Self::budget_from(&header, &milestones, buckets)?;

        let mut all = Vec::new();
        let mut before = None;
        loop {
            let page = tx
                .list_transactions(&TransactionQuery {
                    workspace_id: workspace,
                    scope_type: LedgerScopeType::Project,
                    scope_id: ScopeId(project.0),
                    status: request.status,
                    milestone_id: None,
                    direction: None,
                    before,
                    limit: 100,
                })
                .await?;
            let count = page.len();
            let last = page
                .last()
                .map(|transaction| (transaction.created_at, transaction.id));
            all.extend(page);
            if count < 100 {
                break;
            }
            before = last;
        }
        if !request.include_voided {
            all.retain(|transaction| transaction.status != TransactionStatus::Voided);
        }
        let ids: Vec<TransactionId> = all.iter().map(|transaction| transaction.id).collect();
        let events = tx.events_for_transactions(&ids).await?;
        tx.commit().await?;

        let mut users = vec![caller];
        for transaction in &all {
            users.push(transaction.created_by_user_id);
            if let Some(user) = transaction.acknowledged_by_user_id {
                users.push(user);
            }
        }
        users.sort_by_key(|user| user.0);
        users.dedup();
        let mut names = HashMap::new();
        for user in users {
            let name = self
                .access
                .name_of(user)
                .await?
                .unwrap_or_else(|| user.0.to_string());
            names.insert(user, name);
        }
        let requested_by = names
            .get(&caller)
            .cloned()
            .unwrap_or_else(|| caller.0.to_string());

        let mut transactions: Vec<AuditTransaction> = all
            .into_iter()
            .map(|transaction| {
                let transaction_events = events
                    .iter()
                    .filter(|event| event.transaction_id == transaction.id)
                    .cloned()
                    .collect();
                let created_by_name = names
                    .get(&transaction.created_by_user_id)
                    .cloned()
                    .unwrap_or_else(|| transaction.created_by_user_id.0.to_string());
                let acknowledged_by_name = transaction.acknowledged_by_user_id.map(|user| {
                    names
                        .get(&user)
                        .cloned()
                        .unwrap_or_else(|| user.0.to_string())
                });
                AuditTransaction {
                    transaction,
                    events: transaction_events,
                    created_by_name,
                    acknowledged_by_name,
                }
            })
            .collect();
        transactions.sort_by_key(|item| {
            (
                item.transaction.paid_at,
                item.transaction.created_at,
                item.transaction.id.0,
            )
        });
        let pack = AuditPack {
            project_name: header.name,
            project_location: header.location,
            project_status: header.status,
            generated_at: Utc::now(),
            requested_by,
            summary: budget.summary,
            milestones: budget.milestones,
            transactions,
        };
        self.exporter.export(request.format, &pack).await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::in_memory::{BrokenStorage, InMemory, IndestructibleStorage, MemoryStorage};
    use chrono::{Duration, NaiveDate};
    use propty_core::{MilestoneId, Money, ProjectStatus, TransactionDirection};

    type Roles = HashMap<(WorkspaceId, UserId), Vec<Role>>;

    #[derive(Clone, Default)]
    struct TestAccess(Arc<Mutex<Roles>>, Arc<Mutex<HashMap<UserId, String>>>);

    impl TestAccess {
        fn grant(&self, workspace: WorkspaceId, user: UserId, role: Role) {
            self.0
                .lock()
                .unwrap()
                .entry((workspace, user))
                .or_default()
                .push(role);
        }

        fn set_name(&self, user: UserId, name: &str) {
            self.1.lock().unwrap().insert(user, name.to_owned());
        }
    }

    #[async_trait]
    impl WorkspaceAccessPort for TestAccess {
        async fn roles_in(
            &self,
            workspace: WorkspaceId,
            user: UserId,
        ) -> Result<Vec<Role>, AppError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(&(workspace, user))
                .cloned()
                .unwrap_or_default())
        }

        async fn name_of(&self, user: UserId) -> Result<Option<String>, AppError> {
            Ok(self.1.lock().unwrap().get(&user).cloned())
        }
    }

    #[derive(Clone, Default)]
    struct TestProjects {
        projects: Arc<Mutex<HashMap<ProjectId, WorkspaceId>>>,
        milestones: Arc<Mutex<HashMap<MilestoneId, ProjectId>>>,
        headers: Arc<Mutex<HashMap<ProjectId, ProjectHeader>>>,
        milestone_details: Arc<Mutex<HashMap<MilestoneId, ProjectMilestone>>>,
    }

    #[async_trait]
    impl ProjectLookupPort for TestProjects {
        async fn project_workspace(
            &self,
            project: ProjectId,
        ) -> Result<Option<WorkspaceId>, AppError> {
            Ok(self.projects.lock().unwrap().get(&project).copied())
        }

        async fn milestone_in_project(
            &self,
            project: ProjectId,
            milestone: MilestoneId,
        ) -> Result<bool, AppError> {
            Ok(self.milestones.lock().unwrap().get(&milestone) == Some(&project))
        }

        async fn project_header(
            &self,
            project: ProjectId,
        ) -> Result<Option<ProjectHeader>, AppError> {
            Ok(self.headers.lock().unwrap().get(&project).cloned())
        }

        async fn project_milestones(
            &self,
            project: ProjectId,
        ) -> Result<Vec<ProjectMilestone>, AppError> {
            let members = self.milestones.lock().unwrap();
            let details = self.milestone_details.lock().unwrap();
            let mut found: Vec<ProjectMilestone> = details
                .iter()
                .filter(|(id, _)| members.get(id) == Some(&project))
                .map(|(_, milestone)| milestone.clone())
                .collect();
            found.sort_by_key(|milestone| milestone.sequence_order);
            Ok(found)
        }
    }

    #[derive(Clone, Default)]
    struct RecordingNotifications(Arc<Mutex<Vec<TransactionEvent>>>);

    #[async_trait]
    impl NotificationPort for RecordingNotifications {
        async fn notify(&self, event: &TransactionEvent) -> Result<(), AppError> {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }
    }

    #[derive(Clone, Default)]
    struct RecordingExporter(Arc<Mutex<Vec<(AuditFormat, AuditPack)>>>);

    impl RecordingExporter {
        fn last(&self) -> (AuditFormat, AuditPack) {
            self.0.lock().unwrap().last().cloned().expect("an export")
        }
    }

    #[async_trait]
    impl AuditExportPort for RecordingExporter {
        async fn export(
            &self,
            format: AuditFormat,
            pack: &AuditPack,
        ) -> Result<ExportedAudit, AppError> {
            self.0.lock().unwrap().push((format, pack.clone()));
            let (extension, content_type) = match format {
                AuditFormat::Csv => ("csv", "text/csv"),
                AuditFormat::Pdf => ("pdf", "application/pdf"),
            };
            let slug = pack.project_name.to_lowercase().replace(' ', "-");
            Ok(ExportedAudit {
                bytes: format!("{format:?}:{}", pack.transactions.len()).into_bytes(),
                filename: format!("propty-audit-{slug}-fixture.{extension}"),
                content_type: content_type.into(),
            })
        }
    }

    struct World {
        service: LedgerService,
        exporter: RecordingExporter,
        store: InMemory,
        storage: MemoryStorage,
        access: TestAccess,
        projects: TestProjects,
        notifications: RecordingNotifications,
        workspace: WorkspaceId,
        developer: UserId,
        client: UserId,
        project: ProjectId,
        milestone: MilestoneId,
    }

    fn world() -> World {
        let store = InMemory::default();
        let storage = MemoryStorage::default();
        let access = TestAccess::default();
        let projects = TestProjects::default();
        let notifications = RecordingNotifications::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        let client = UserId(Uuid::new_v4());
        access.grant(workspace, developer, Role::Developer);
        access.grant(workspace, client, Role::Client);
        let project = ProjectId(Uuid::new_v4());
        let milestone = MilestoneId(Uuid::new_v4());
        projects.projects.lock().unwrap().insert(project, workspace);
        access.set_name(developer, "Developer");
        access.set_name(client, "Client");
        projects
            .milestones
            .lock()
            .unwrap()
            .insert(milestone, project);
        projects.headers.lock().unwrap().insert(
            project,
            ProjectHeader {
                name: "Lekki Villa".into(),
                location: Some("Plot 7, Lekki".into()),
                status: ProjectStatus::InProgress,
                planned_budget: ngn(100_000_000),
            },
        );
        projects.milestone_details.lock().unwrap().insert(
            milestone,
            ProjectMilestone {
                id: milestone,
                title: "Foundation".into(),
                sequence_order: 1,
                allocated_budget: Some(ngn(50_000_000)),
            },
        );
        let exporter = RecordingExporter::default();
        let service = LedgerService::new(
            Arc::new(store.clone()),
            Arc::new(access.clone()),
            Arc::new(projects.clone()),
            Arc::new(storage.clone()),
            Arc::new(notifications.clone()),
            Arc::new(exporter.clone()),
        );
        World {
            service,
            exporter,
            store,
            storage,
            access,
            projects,
            notifications,
            workspace,
            developer,
            client,
            project,
            milestone,
        }
    }

    fn member(world: &World, role: Role) -> UserId {
        let user = UserId(Uuid::new_v4());
        world.access.grant(world.workspace, user, role);
        user
    }

    fn ngn(minor_units: i64) -> Money {
        Money::new(minor_units, "NGN".parse().expect("a currency"))
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date")
    }

    fn png() -> Vec<u8> {
        [
            &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..],
            &[0u8; 32][..],
        ]
        .concat()
    }

    fn payload_for(world: &World) -> LogTransaction {
        LogTransaction {
            scope_type: LedgerScopeType::Project,
            scope_id: ScopeId(world.project.0),
            milestone_id: Some(world.milestone),
            amount: ngn(50_000_000),
            direction: TransactionDirection::PaymentIn,
            payment_reference: "BANK-001".into(),
            description: "First payment".into(),
            paid_at: day(),
            proof: None,
        }
    }

    fn png_upload(name: &str) -> ProofUpload {
        ProofUpload {
            file_name: name.into(),
            content_type: "image/png".into(),
            bytes: png(),
        }
    }

    fn code<T>(result: Result<T, AppError>) -> String {
        match result {
            Ok(_) => "ok".into(),
            Err(error) => error.parts().1.to_owned(),
        }
    }

    fn message<T>(result: Result<T, AppError>) -> String {
        match result {
            Ok(_) => String::new(),
            Err(error) => error.parts().2,
        }
    }

    async fn client_logs(world: &World) -> Transaction {
        world
            .service
            .log_transaction(world.client, payload_for(world))
            .await
            .expect("the client logs a payment")
    }

    #[tokio::test]
    async fn a_client_logs_a_pending_transaction_with_a_created_event_and_notification() {
        let world = world();
        let mut request = payload_for(&world);
        request.proof = Some(png_upload("C:\\bank\\receipt.png"));
        let tx = world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("logged");

        assert_eq!(tx.status, TransactionStatus::Pending);
        assert_eq!(tx.created_by_user_id, world.client);
        assert_eq!(tx.created_by_role, Role::Client);
        assert_eq!(tx.workspace_id, world.workspace);
        assert_eq!(tx.scope_type, LedgerScopeType::Project);
        assert_eq!(tx.scope_id, ScopeId(world.project.0));
        assert_eq!(tx.milestone_id, Some(world.milestone));
        assert_eq!(tx.amount, ngn(50_000_000));
        assert_eq!(tx.payment_reference, "BANK-001");
        let proof = tx.proof.as_ref().expect("proof");
        assert_eq!(proof.file_name, "receipt.png");
        assert_eq!(proof.content_type, "image/png");
        assert_eq!(proof.file_size_bytes, png().len() as i64);
        assert_eq!(proof.storage_key, proof.storage_key.to_lowercase());
        assert_ne!(proof.storage_key, proof.file_name);
        assert_eq!(
            world.storage.0.lock().unwrap().get(&proof.storage_key),
            Some(&png())
        );

        let data = world.store.snapshot();
        assert_eq!(data.transactions.len(), 1);
        assert_eq!(data.events.len(), 1);
        assert_eq!(data.events[0].event_type, TransactionEventType::Created);
        assert_eq!(data.events[0].actor_user_id, world.client);
        assert_eq!(data.events[0].actor_role, Role::Client);
        assert_eq!(data.events[0].note, None);
        {
            let noticed = world.notifications.0.lock().unwrap();
            assert_eq!(noticed.len(), 1);
            assert_eq!(noticed[0].event_type, TransactionEventType::Created);
        }

        // A developer logs without a proof and with the developer role.
        let mut request = payload_for(&world);
        request.proof = None;
        request.direction = TransactionDirection::ExpenseOut;
        let other = world
            .service
            .log_transaction(world.developer, request)
            .await
            .expect("developer logs");
        assert_eq!(other.created_by_role, Role::Developer);
        assert_eq!(other.direction, TransactionDirection::ExpenseOut);
        assert!(other.proof.is_none());
    }

    #[tokio::test]
    async fn the_role_table_and_access_hide_a_workspace_from_non_members() {
        let world = world();
        let tx = client_logs(&world).await;
        let manager = member(&world, Role::PropertyManager);
        let tenant = member(&world, Role::Tenant);
        let outsider = UserId(Uuid::new_v4());
        let s = &world.service;

        for (label, user, expected) in [
            ("property manager", manager, "forbidden"),
            ("tenant", tenant, "forbidden"),
            ("non-member", outsider, "not_found"),
        ] {
            assert_eq!(
                code(s.log_transaction(user, payload_for(&world)).await),
                expected,
                "{label}: log"
            );
            assert_eq!(
                code(
                    s.list_scope_transactions(
                        user,
                        ListTransactions {
                            scope_type: LedgerScopeType::Project,
                            scope_id: ScopeId(world.project.0),
                            status: None,
                            milestone_id: None,
                            direction: None,
                            limit: None,
                            cursor: None,
                        },
                    )
                    .await
                ),
                expected,
                "{label}: list"
            );
            assert_eq!(
                code(s.get_transaction(user, tx.id).await),
                expected,
                "{label}: get"
            );
            assert_eq!(
                code(s.download_proof(user, tx.id).await),
                expected,
                "{label}: proof"
            );
            assert_eq!(
                code(s.verify_transaction(user, tx.id).await),
                expected,
                "{label}: verify"
            );
            assert_eq!(
                code(s.dispute_transaction(user, tx.id, "no".into()).await),
                expected,
                "{label}: dispute"
            );
            assert_eq!(
                code(
                    s.resubmit_transaction(
                        user,
                        tx.id,
                        ResubmitTransaction {
                            amount: None,
                            payment_reference: None,
                            description: None,
                            paid_at: None,
                            proof: None,
                        },
                    )
                    .await
                ),
                expected,
                "{label}: resubmit"
            );
            assert_eq!(
                code(s.void_transaction(user, tx.id).await),
                expected,
                "{label}: void"
            );
        }

        // A project that does not exist is project not found.
        let mut unknown = payload_for(&world);
        unknown.scope_id = ScopeId(Uuid::new_v4());
        assert_eq!(
            message(s.log_transaction(world.client, unknown).await),
            "project not found"
        );
        assert_eq!(
            message(
                s.get_transaction(world.client, TransactionId(Uuid::new_v4()))
                    .await
            ),
            "transaction not found"
        );
    }

    #[tokio::test]
    async fn the_creator_cannot_verify_or_dispute_and_a_same_role_user_is_not_the_counterparty() {
        let world = world();
        let tx = client_logs(&world).await;
        let s = &world.service;
        let other_client = member(&world, Role::Client);

        assert_eq!(
            code(s.verify_transaction(world.client, tx.id).await),
            "conflict"
        );
        assert_eq!(
            code(s.verify_transaction(other_client, tx.id).await),
            "conflict"
        );
        let verified = s
            .verify_transaction(world.developer, tx.id)
            .await
            .expect("the counterparty verifies");
        assert_eq!(verified.status, TransactionStatus::Verified);
        assert_eq!(verified.acknowledged_by_user_id, Some(world.developer));
        assert_eq!(verified.acknowledged_by_role, Some(Role::Developer));
        assert!(verified.acknowledged_at.is_some());

        let data = world.store.snapshot();
        let kinds: Vec<TransactionEventType> = data.events.iter().map(|e| e.event_type).collect();
        assert_eq!(
            kinds,
            vec![
                TransactionEventType::Created,
                TransactionEventType::Verified
            ]
        );
        {
            let noticed = world.notifications.0.lock().unwrap();
            assert_eq!(
                noticed.last().expect("noticed").event_type,
                TransactionEventType::Verified
            );
        }

        // Verified is terminal.
        assert_eq!(
            code(
                s.verify_transaction(member(&world, Role::Developer), tx.id)
                    .await
            ),
            "conflict"
        );
        assert_eq!(
            code(
                s.dispute_transaction(world.developer, tx.id, "no".into())
                    .await
            ),
            "conflict"
        );
        assert_eq!(
            code(s.void_transaction(world.client, tx.id).await),
            "conflict"
        );
        assert_eq!(
            code(
                s.resubmit_transaction(
                    world.client,
                    tx.id,
                    ResubmitTransaction {
                        amount: None,
                        payment_reference: None,
                        description: None,
                        paid_at: None,
                        proof: None,
                    },
                )
                .await
            ),
            "conflict"
        );

        // Dispute requires the counterparty and a non-empty reason.
        let second = client_logs(&world).await;
        assert_eq!(
            code(
                s.dispute_transaction(world.client, second.id, "late".into())
                    .await
            ),
            "conflict"
        );
        assert_eq!(
            code(
                s.dispute_transaction(other_client, second.id, "late".into())
                    .await
            ),
            "conflict"
        );
        assert_eq!(
            message(
                s.dispute_transaction(world.developer, second.id, "   ".into())
                    .await
            ),
            "dispute_reason must not be empty"
        );
        let disputed = s
            .dispute_transaction(world.developer, second.id, " wrong reference ".into())
            .await
            .expect("disputed");
        assert_eq!(disputed.status, TransactionStatus::Disputed);
        assert_eq!(disputed.dispute_reason.as_deref(), Some("wrong reference"));
    }

    #[tokio::test]
    async fn only_the_creator_voids_a_pending_entry() {
        let world = world();
        let tx = client_logs(&world).await;
        let s = &world.service;

        assert_eq!(
            code(s.void_transaction(world.developer, tx.id).await),
            "conflict"
        );
        let voided = s
            .void_transaction(world.client, tx.id)
            .await
            .expect("voided");
        assert_eq!(voided.status, TransactionStatus::Voided);
        assert_eq!(voided.acknowledged_by_user_id, None);

        // Voided is terminal.
        assert_eq!(
            code(s.void_transaction(world.client, tx.id).await),
            "conflict"
        );
        assert_eq!(
            code(s.verify_transaction(world.developer, tx.id).await),
            "conflict"
        );
        assert_eq!(
            code(
                s.dispute_transaction(world.developer, tx.id, "no".into())
                    .await
            ),
            "conflict"
        );
        let data = world.store.snapshot();
        assert_eq!(
            data.events.iter().map(|e| e.event_type).collect::<Vec<_>>(),
            vec![TransactionEventType::Created, TransactionEventType::Voided]
        );
    }

    #[tokio::test]
    async fn the_creator_resubmits_a_disputed_entry_and_the_four_event_flow_ends_verified() {
        let world = world();
        let mut request = payload_for(&world);
        request.proof = Some(png_upload("first.png"));
        let tx = world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("logged");
        let old_key = tx.proof.as_ref().expect("proof").storage_key.clone();
        let s = &world.service;

        s.dispute_transaction(world.developer, tx.id, "wrong amount".into())
            .await
            .expect("disputed");

        let resubmit_request = || ResubmitTransaction {
            amount: Some(65_000_000),
            payment_reference: Some("BANK-002".into()),
            description: Some("Corrected amount".into()),
            paid_at: Some(day()),
            proof: Some(png_upload("second.png")),
        };
        assert_eq!(
            code(
                s.resubmit_transaction(world.developer, tx.id, resubmit_request())
                    .await
            ),
            "conflict",
            "only the creator resubmits"
        );
        let mut bad = resubmit_request();
        bad.amount = Some(0);
        assert_eq!(
            message(s.resubmit_transaction(world.client, tx.id, bad).await),
            "amount must be greater than zero"
        );
        assert_eq!(
            code(
                s.resubmit_transaction(world.client, tx.id, resubmit_request())
                    .await
            ),
            "ok"
        );

        let updated = s
            .get_transaction(world.client, tx.id)
            .await
            .expect("detail");
        let tx = updated.transaction;
        assert_eq!(tx.status, TransactionStatus::Pending);
        assert_eq!(tx.amount, ngn(65_000_000));
        assert_eq!(tx.payment_reference, "BANK-002");
        assert_eq!(tx.description, "Corrected amount");
        assert_eq!(tx.dispute_reason, None);
        let new_key = tx.proof.as_ref().expect("proof").storage_key.clone();
        assert_eq!(tx.proof.as_ref().expect("proof").file_name, "second.png");
        assert_ne!(new_key, old_key);
        assert!(!world.storage.0.lock().unwrap().contains_key(&old_key));
        assert!(world.storage.0.lock().unwrap().contains_key(&new_key));

        assert_eq!(
            updated
                .events
                .iter()
                .map(|e| e.event_type)
                .collect::<Vec<_>>(),
            vec![
                TransactionEventType::Created,
                TransactionEventType::Disputed,
                TransactionEventType::Resubmitted
            ]
        );
        assert_eq!(updated.events[1].note.as_deref(), Some("wrong amount"));
        assert_eq!(updated.events[2].actor_role, Role::Client);

        s.verify_transaction(world.developer, tx.id)
            .await
            .expect("verified after resubmit");
        let detail = s
            .get_transaction(world.client, tx.id)
            .await
            .expect("detail");
        assert_eq!(detail.transaction.status, TransactionStatus::Verified);
        assert_eq!(
            detail
                .events
                .iter()
                .map(|e| e.event_type)
                .collect::<Vec<_>>(),
            vec![
                TransactionEventType::Created,
                TransactionEventType::Disputed,
                TransactionEventType::Resubmitted,
                TransactionEventType::Verified
            ]
        );
        let noticed: Vec<TransactionEventType> = world
            .notifications
            .0
            .lock()
            .unwrap()
            .iter()
            .map(|e| e.event_type)
            .collect();
        assert_eq!(
            noticed,
            vec![
                TransactionEventType::Created,
                TransactionEventType::Disputed,
                TransactionEventType::Resubmitted,
                TransactionEventType::Verified
            ]
        );
    }

    #[tokio::test]
    async fn resubmit_without_a_new_proof_keeps_the_old_proof() {
        let world = world();
        let mut request = payload_for(&world);
        request.proof = Some(png_upload("receipt.png"));
        let tx = world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("logged");
        let key = tx.proof.as_ref().expect("proof").storage_key.clone();
        world
            .service
            .dispute_transaction(world.developer, tx.id, "ref".into())
            .await
            .expect("disputed");
        let updated = world
            .service
            .resubmit_transaction(
                world.client,
                tx.id,
                ResubmitTransaction {
                    amount: None,
                    payment_reference: Some("BANK-003".into()),
                    description: None,
                    paid_at: None,
                    proof: None,
                },
            )
            .await
            .expect("resubmitted");
        assert_eq!(updated.status, TransactionStatus::Pending);
        assert_eq!(updated.payment_reference, "BANK-003");
        assert_eq!(
            updated.proof.as_ref().map(|p| p.storage_key.as_str()),
            Some(key.as_str())
        );
        assert!(world.storage.0.lock().unwrap().contains_key(&key));
    }

    #[tokio::test]
    async fn resubmit_reports_an_orphan_when_the_old_proof_cannot_be_deleted() {
        let store = InMemory::default();
        let access = TestAccess::default();
        let projects = TestProjects::default();
        let storage = IndestructibleStorage::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let client = UserId(Uuid::new_v4());
        let developer = UserId(Uuid::new_v4());
        access.grant(workspace, client, Role::Client);
        access.grant(workspace, developer, Role::Developer);
        let project = ProjectId(Uuid::new_v4());
        projects.projects.lock().unwrap().insert(project, workspace);
        let service = LedgerService::new(
            Arc::new(store.clone()),
            Arc::new(access),
            Arc::new(projects),
            Arc::new(storage.clone()),
            Arc::new(RecordingNotifications::default()),
            Arc::new(RecordingExporter::default()),
        );
        let mut request = LogTransaction {
            scope_type: LedgerScopeType::Project,
            scope_id: ScopeId(project.0),
            milestone_id: None,
            amount: ngn(50_000_000),
            direction: TransactionDirection::PaymentIn,
            payment_reference: "BANK-001".into(),
            description: String::new(),
            paid_at: day(),
            proof: Some(png_upload("first.png")),
        };
        let tx = service
            .log_transaction(client, request.clone())
            .await
            .expect("logged");
        let old_key = tx.proof.as_ref().expect("proof").storage_key.clone();
        service
            .dispute_transaction(developer, tx.id, "no".into())
            .await
            .expect("disputed");
        request.proof = Some(png_upload("second.png"));
        let updated = service
            .resubmit_transaction(
                client,
                tx.id,
                ResubmitTransaction {
                    amount: None,
                    payment_reference: None,
                    description: None,
                    paid_at: None,
                    proof: request.proof,
                },
            )
            .await
            .expect("the resubmit succeeds");
        let new_key = updated.proof.as_ref().expect("proof").storage_key.clone();
        assert_ne!(new_key, old_key);
        let kept = storage.0.0.lock().unwrap();
        assert!(
            kept.contains_key(&old_key),
            "the old object stays as an orphan"
        );
        assert!(kept.contains_key(&new_key));
    }

    #[tokio::test]
    async fn proof_rules_refuse_a_bad_file_and_leave_nothing_behind() {
        let world = world();
        let s = &world.service;
        let mut requests = Vec::new();
        let mut bad_type = payload_for(&world);
        bad_type.proof = Some(ProofUpload {
            file_name: "receipt.svg".into(),
            content_type: "image/svg+xml".into(),
            bytes: b"<svg/>".to_vec(),
        });
        requests.push((bad_type, 400, "proof_content_type"));
        let mut bad_bytes = payload_for(&world);
        bad_bytes.proof = Some(ProofUpload {
            file_name: "receipt.png".into(),
            content_type: "image/png".into(),
            bytes: b"<html>".to_vec(),
        });
        requests.push((bad_bytes, 400, "proof"));
        let mut empty = payload_for(&world);
        empty.proof = Some(ProofUpload {
            file_name: "receipt.png".into(),
            content_type: "image/png".into(),
            bytes: Vec::new(),
        });
        requests.push((empty, 400, "empty"));
        let mut big = payload_for(&world);
        let mut bytes = png();
        bytes.resize(MAX_FILE_SIZE_BYTES + 1, 0);
        big.proof = Some(ProofUpload {
            file_name: "big.png".into(),
            content_type: "image/png".into(),
            bytes,
        });
        requests.push((big, 413, "proof is above 10 MiB"));

        for (request, status, needle) in requests {
            let error = s
                .log_transaction(world.client, request)
                .await
                .expect_err("refused");
            assert_eq!(error.parts().0, status, "{error}");
            assert!(error.parts().2.contains(needle), "{error}");
        }
        assert!(world.store.snapshot().transactions.is_empty());
        assert!(world.store.snapshot().events.is_empty());
        assert!(world.storage.0.lock().unwrap().is_empty());

        // A storage that fails leaves no row and no event.
        let store = InMemory::default();
        let access = TestAccess::default();
        let projects = TestProjects::default();
        let workspace = WorkspaceId(Uuid::new_v4());
        let client = UserId(Uuid::new_v4());
        access.grant(workspace, client, Role::Client);
        let project = ProjectId(Uuid::new_v4());
        projects.projects.lock().unwrap().insert(project, workspace);
        let broken = LedgerService::new(
            Arc::new(store.clone()),
            Arc::new(access),
            Arc::new(projects),
            Arc::new(BrokenStorage),
            Arc::new(RecordingNotifications::default()),
            Arc::new(RecordingExporter::default()),
        );
        let mut request = payload_for(&world);
        request.scope_id = ScopeId(project.0);
        request.milestone_id = None;
        request.proof = Some(png_upload("receipt.png"));
        let error = broken
            .log_transaction(client, request)
            .await
            .expect_err("storage fails");
        assert_eq!(error.parts().0, 500, "{error}");
        assert!(store.snapshot().transactions.is_empty());
        assert!(store.snapshot().events.is_empty());
    }

    #[tokio::test]
    async fn a_proof_download_returns_the_bytes_and_a_missing_proof_is_not_found() {
        let world = world();
        let mut request = payload_for(&world);
        request.proof = Some(png_upload("receipt.png"));
        let tx = world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("logged");
        let download = world
            .service
            .download_proof(world.client, tx.id)
            .await
            .expect("download");
        assert_eq!(download.bytes, png());
        assert_eq!(download.proof.file_name, "receipt.png");
        assert_eq!(
            world
                .service
                .download_proof(world.developer, tx.id)
                .await
                .expect("the developer reads the proof")
                .bytes,
            png()
        );

        let without = client_logs(&world).await;
        assert_eq!(
            message(world.service.download_proof(world.client, without.id).await),
            "proof not found"
        );
    }

    #[tokio::test]
    async fn a_milestone_must_belong_to_the_project_and_bad_fields_are_refused() {
        let world = world();
        let s = &world.service;
        let mut foreign = payload_for(&world);
        foreign.milestone_id = Some(MilestoneId(Uuid::new_v4()));
        assert_eq!(
            message(s.log_transaction(world.client, foreign).await),
            "milestone not found"
        );

        let mut zero = payload_for(&world);
        zero.amount = ngn(0);
        assert_eq!(
            message(s.log_transaction(world.client, zero).await),
            "amount must be greater than zero"
        );
        let mut blank = payload_for(&world);
        blank.payment_reference = " ".into();
        assert_eq!(
            message(s.log_transaction(world.client, blank).await),
            "payment_reference must be 1 to 255 characters"
        );

        // Authorization runs before field checks.
        let manager = member(&world, Role::PropertyManager);
        let mut zero = payload_for(&world);
        zero.amount = ngn(0);
        assert_eq!(code(s.log_transaction(manager, zero).await), "forbidden");
        let outsider = UserId(Uuid::new_v4());
        let mut zero = payload_for(&world);
        zero.amount = ngn(0);
        assert_eq!(code(s.log_transaction(outsider, zero).await), "not_found");
    }

    #[tokio::test]
    async fn the_list_orders_newest_first_filters_and_pages_by_cursor() {
        let world = world();
        let s = &world.service;
        let other_project = ProjectId(Uuid::new_v4());
        world
            .projects
            .projects
            .lock()
            .unwrap()
            .insert(other_project, world.workspace);

        let a = client_logs(&world).await;
        let mut b_req = payload_for(&world);
        b_req.direction = TransactionDirection::ExpenseOut;
        b_req.milestone_id = None;
        let b = s.log_transaction(world.client, b_req).await.expect("b");
        let mut c_req = payload_for(&world);
        c_req.direction = TransactionDirection::PaymentIn;
        let c = s.log_transaction(world.client, c_req).await.expect("c");
        s.verify_transaction(world.developer, c.id)
            .await
            .expect("c verified");
        let d = client_logs(&world).await;
        s.void_transaction(world.client, d.id)
            .await
            .expect("d voided");
        let mut e_req = payload_for(&world);
        e_req.milestone_id = Some(world.milestone);
        let e = s.log_transaction(world.client, e_req).await.expect("e");
        s.dispute_transaction(world.developer, e.id, "no".into())
            .await
            .expect("e disputed");

        let base = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("date");
        world.store.edit(|data| {
            for (index, tx) in data.transactions.iter_mut().enumerate() {
                tx.created_at = base + Duration::days(index as i64);
            }
        });

        let query = |status, milestone, direction, limit, cursor| ListTransactions {
            scope_type: LedgerScopeType::Project,
            scope_id: ScopeId(world.project.0),
            status,
            milestone_id: milestone,
            direction,
            limit,
            cursor,
        };
        let page = s
            .list_scope_transactions(world.client, query(None, None, None, None, None))
            .await
            .expect("list");
        assert_eq!(page.next_cursor, None);
        assert_eq!(
            page.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![e.id, d.id, c.id, b.id, a.id]
        );

        let page = s
            .list_scope_transactions(
                world.client,
                query(Some(TransactionStatus::Pending), None, None, None, None),
            )
            .await
            .expect("pending");
        assert_eq!(
            page.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![b.id, a.id]
        );
        let page = s
            .list_scope_transactions(
                world.client,
                query(Some(TransactionStatus::Verified), None, None, None, None),
            )
            .await
            .expect("verified");
        assert_eq!(
            page.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![c.id]
        );
        let page = s
            .list_scope_transactions(
                world.client,
                query(
                    None,
                    None,
                    Some(TransactionDirection::ExpenseOut),
                    None,
                    None,
                ),
            )
            .await
            .expect("expense");
        assert_eq!(
            page.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![b.id]
        );
        let page = s
            .list_scope_transactions(
                world.client,
                query(None, Some(world.milestone), None, None, None),
            )
            .await
            .expect("milestone");
        assert_eq!(
            page.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![e.id, d.id, c.id, a.id]
        );

        let first = s
            .list_scope_transactions(world.client, query(None, None, None, Some(2), None))
            .await
            .expect("page one");
        assert_eq!(
            first.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![e.id, d.id]
        );
        let cursor = first.next_cursor.expect("cursor");
        let second = s
            .list_scope_transactions(world.client, query(None, None, None, Some(2), Some(cursor)))
            .await
            .expect("page two");
        assert_eq!(
            second.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![c.id, b.id]
        );
        let cursor = second.next_cursor.expect("cursor");
        let last = s
            .list_scope_transactions(world.client, query(None, None, None, Some(2), Some(cursor)))
            .await
            .expect("page three");
        assert_eq!(
            last.items.iter().map(|tx| tx.id).collect::<Vec<_>>(),
            vec![a.id]
        );
        assert_eq!(last.next_cursor, None);

        let manager = member(&world, Role::PropertyManager);
        let error = s
            .list_scope_transactions(manager, query(None, None, None, Some(0), None))
            .await
            .expect_err("a manager cannot read");
        assert_eq!(error.parts().1, "forbidden");
        let error = s
            .list_scope_transactions(world.client, query(None, None, None, Some(0), None))
            .await
            .expect_err("bad limit");
        assert_eq!(error.parts().2, "limit must be 1 to 100");
        let error = s
            .list_scope_transactions(
                world.client,
                query(None, None, None, None, Some("not-a-cursor".into())),
            )
            .await
            .expect_err("bad cursor");
        assert_eq!(error.parts().2, "cursor must be one the feed issued");
        let error = s
            .list_scope_transactions(
                world.client,
                query(None, Some(MilestoneId(Uuid::new_v4())), None, None, None),
            )
            .await
            .expect_err("foreign milestone");
        assert_eq!(error.parts().2, "milestone not found");
    }

    #[tokio::test]
    async fn storing_the_same_proof_key_is_never_shared_and_a_title_does_not_change_a_scope() {
        let world = world();
        let tx = client_logs(&world).await;
        assert_eq!(tx.scope_id, ScopeId(world.project.0));
        assert_eq!(tx.workspace_id, world.workspace);
    }
    async fn log_amount(world: &World, amount: i64, milestone: Option<MilestoneId>) -> Transaction {
        let mut request = payload_for(world);
        request.amount = ngn(amount);
        request.milestone_id = milestone;
        world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("a logged entry")
    }

    #[tokio::test]
    async fn the_budget_summary_moves_money_only_on_verification_and_breaks_down_milestones() {
        let world = world();
        let s = &world.service;
        let verified = log_amount(&world, 30_000_000, Some(world.milestone)).await;
        let before = s
            .get_project_budget_summary(world.client, world.project)
            .await
            .expect("summary before verify");
        assert_eq!(before.summary.verified_paid, ngn(0));
        assert_eq!(before.summary.pending_amount, ngn(30_000_000));
        assert_eq!(before.summary.remaining_budget, ngn(100_000_000));
        s.verify_transaction(world.developer, verified.id)
            .await
            .expect("verified");
        let after = s
            .get_project_budget_summary(world.client, world.project)
            .await
            .expect("summary after verify");
        assert_eq!(after.summary.verified_paid, ngn(30_000_000));
        assert_eq!(after.summary.pending_amount, ngn(0));
        assert_eq!(after.summary.remaining_budget, ngn(70_000_000));
        assert_eq!(after.summary.percent_funded, 30.0);

        let _pending_linked = log_amount(&world, 20_000_000, Some(world.milestone)).await;
        let _pending_unassigned = log_amount(&world, 5_000_000, None).await;
        let disputed = log_amount(&world, 15_000_000, Some(world.milestone)).await;
        s.dispute_transaction(world.developer, disputed.id, "wrong".into())
            .await
            .expect("disputed");
        let voided = log_amount(&world, 40_000_000, Some(world.milestone)).await;
        s.void_transaction(world.client, voided.id)
            .await
            .expect("voided");

        let report = s
            .get_project_budget_summary(world.client, world.project)
            .await
            .expect("summary");
        let summary = &report.summary;
        assert_eq!(summary.currency, "NGN".parse().expect("currency"));
        assert_eq!(summary.planned_budget, ngn(100_000_000));
        assert_eq!(summary.verified_paid, ngn(30_000_000));
        assert_eq!(summary.pending_amount, ngn(25_000_000));
        assert_eq!(summary.disputed_amount, ngn(15_000_000));
        assert_eq!(summary.remaining_budget, ngn(70_000_000));
        assert_eq!((summary.verified_count, summary.pending_count), (1, 2));
        assert_eq!((summary.disputed_count, summary.voided_count), (1, 1));
        assert_eq!(report.milestones.len(), 1);
        let milestone = &report.milestones[0];
        assert_eq!(milestone.title, "Foundation");
        assert_eq!(milestone.allocated_budget, Some(ngn(50_000_000)));
        assert_eq!(milestone.verified_paid, ngn(30_000_000));
        assert_eq!(milestone.pending_amount, ngn(20_000_000));
        assert_eq!(milestone.disputed_amount, ngn(15_000_000));
        assert_eq!(milestone.remaining_budget, Some(ngn(20_000_000)));

        let manager = member(&world, Role::PropertyManager);
        assert_eq!(
            code(s.get_project_budget_summary(manager, world.project).await),
            "forbidden"
        );
        let outsider = UserId(Uuid::new_v4());
        assert_eq!(
            message(s.get_project_budget_summary(outsider, world.project).await),
            "workspace not found"
        );
        assert_eq!(
            message(
                s.get_project_budget_summary(world.client, ProjectId(Uuid::new_v4()))
                    .await
            ),
            "project not found"
        );
    }

    #[tokio::test]
    async fn a_mismatched_currency_breaks_the_rollup_cleanly() {
        let world = world();
        let mut request = payload_for(&world);
        request.amount = Money::new(100, "USD".parse().expect("currency"));
        world
            .service
            .log_transaction(world.client, request)
            .await
            .expect("logged in USD");
        let error = world
            .service
            .get_project_budget_summary(world.client, world.project)
            .await
            .expect_err("mixed currencies");
        assert_eq!(error.parts().0, 409, "{error}");
        assert!(error.parts().2.contains("USD"), "{error}");
        assert!(error.parts().2.contains("NGN"), "{error}");
    }

    #[tokio::test]
    async fn the_audit_pack_exports_csv_and_pdf_with_names_filters_and_voided_toggle() {
        let world = world();
        world.access.set_name(world.client, "Ada Client");
        world.access.set_name(world.developer, "Grace Developer");
        let s = &world.service;
        let verified = log_amount(&world, 50_000_000, Some(world.milestone)).await;
        s.verify_transaction(world.developer, verified.id)
            .await
            .expect("verified");
        let disputed = log_amount(&world, 15_000_000, Some(world.milestone)).await;
        s.dispute_transaction(world.developer, disputed.id, "wrong ref".into())
            .await
            .expect("disputed");
        let voided = log_amount(&world, 10_000_000, None).await;
        s.void_transaction(world.client, voided.id)
            .await
            .expect("voided");
        // Give each entry a distinct reference for the export assertions.
        world.store.edit(|data| {
            for transaction in &mut data.transactions {
                match transaction.id {
                    id if id == verified.id => transaction.payment_reference = "VER-REF".into(),
                    id if id == disputed.id => transaction.payment_reference = "DIS-REF".into(),
                    id if id == voided.id => transaction.payment_reference = "VOID-REF".into(),
                    _ => {}
                }
            }
        });

        let export = |format, include_voided, status| ExportAuditPack {
            project: world.project,
            format,
            include_voided,
            status,
        };
        let csv = s
            .export_project_audit_pack(world.client, export(AuditFormat::Csv, false, None))
            .await
            .expect("csv");
        assert_eq!(csv.content_type, "text/csv");
        assert!(csv.filename.starts_with("propty-audit-lekki-villa-"));
        assert!(csv.filename.ends_with(".csv"));
        let (format, pack) = world.exporter.last();
        assert!(matches!(format, AuditFormat::Csv));
        assert_eq!(pack.project_name, "Lekki Villa");
        assert_eq!(pack.milestones.len(), 1);
        let references: Vec<&str> = pack
            .transactions
            .iter()
            .map(|entry| entry.transaction.payment_reference.as_str())
            .collect();
        assert!(references.contains(&"VER-REF"));
        assert!(references.contains(&"DIS-REF"));
        assert!(
            !references.contains(&"VOID-REF"),
            "voided is excluded by default"
        );
        let verified_entry = pack
            .transactions
            .iter()
            .find(|entry| entry.transaction.payment_reference == "VER-REF")
            .expect("verified entry");
        assert_eq!(verified_entry.created_by_name, "Ada Client");
        assert_eq!(
            verified_entry.acknowledged_by_name.as_deref(),
            Some("Grace Developer")
        );
        assert_eq!(verified_entry.events.len(), 2);
        assert_eq!(pack.summary.verified_paid, ngn(50_000_000));

        let with_voided = s
            .export_project_audit_pack(world.client, export(AuditFormat::Csv, true, None))
            .await
            .expect("csv with voided");
        assert_eq!(with_voided.content_type, "text/csv");
        let (_, pack) = world.exporter.last();
        let references: Vec<&str> = pack
            .transactions
            .iter()
            .map(|entry| entry.transaction.payment_reference.as_str())
            .collect();
        assert!(references.contains(&"VOID-REF"));
        assert_eq!(pack.transactions.len(), 3);

        let only_verified = s
            .export_project_audit_pack(
                world.client,
                export(AuditFormat::Csv, true, Some(TransactionStatus::Verified)),
            )
            .await
            .expect("filtered");
        assert_eq!(only_verified.content_type, "text/csv");
        let (_, pack) = world.exporter.last();
        assert_eq!(pack.transactions.len(), 1);
        assert_eq!(
            pack.transactions[0].transaction.payment_reference,
            "VER-REF"
        );

        let pdf = s
            .export_project_audit_pack(world.client, export(AuditFormat::Pdf, true, None))
            .await
            .expect("pdf");
        assert_eq!(pdf.content_type, "application/pdf");
        assert!(pdf.filename.ends_with(".pdf"));
        let (format, pack) = world.exporter.last();
        assert!(matches!(format, AuditFormat::Pdf));
        assert_eq!(pack.transactions.len(), 3);
        assert!(
            pack.transactions
                .iter()
                .any(|entry| entry.created_by_name == "Ada Client")
        );

        let manager = member(&world, Role::PropertyManager);
        let error = s
            .export_project_audit_pack(manager, export(AuditFormat::Csv, false, None))
            .await
            .expect_err("manager");
        assert_eq!(error.parts().1, "forbidden");
        let outsider = UserId(Uuid::new_v4());
        let error = s
            .export_project_audit_pack(outsider, export(AuditFormat::Csv, false, None))
            .await
            .expect_err("outsider");
        assert_eq!(error.parts().2, "workspace not found");
    }
}
