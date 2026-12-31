// Adapter seam tests: the ledger repositories against a real Postgres that
// the sqlx harness migrates from migrations/.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use propty_core::{
    LedgerScopeType, MilestoneId, Money, ProjectId, Role, ScopeId, TransactionDirection,
    TransactionEventId, TransactionId, TransactionStatus, UserId, WorkspaceId,
};
use propty_ledger::adapters::postgres::Postgres;
use propty_ledger::domain::*;
use propty_ledger::ports::outbound::*;
use sqlx::PgPool;
use uuid::Uuid;

async fn owner_with_workspace(pool: &PgPool) -> (UserId, WorkspaceId) {
    let user = UserId(Uuid::new_v4());
    let workspace = WorkspaceId(Uuid::new_v4());
    sqlx::query("insert into users (id, email, password_hash, full_name) values ($1, $2, 'hash', 'Test User')")
        .bind(user.0)
        .bind(format!("{}@example.com", user.0))
        .execute(pool)
        .await
        .expect("a user");
    sqlx::query("insert into workspaces (id, name, slug, created_by, owner_role) values ($1, 'Acme', $2, $3, 'developer'::membership_role)")
        .bind(workspace.0)
        .bind(format!("acme-{}", Uuid::new_v4().simple()))
        .bind(user.0)
        .execute(pool)
        .await
        .expect("a workspace");
    (user, workspace)
}

async fn project_with_milestone(
    pool: &PgPool,
    workspace: WorkspaceId,
    owner: UserId,
) -> (ProjectId, MilestoneId) {
    let project = ProjectId(Uuid::new_v4());
    let milestone = MilestoneId(Uuid::new_v4());
    sqlx::query(
        "insert into projects (id, workspace_id, name, planned_budget_amount, currency, start_date, target_completion_date, created_by)
         values ($1, $2, 'Lekki Villa', 1250000.00, 'NGN', '2026-01-15', '2026-12-15', $3)",
    )
    .bind(project.0)
    .bind(workspace.0)
    .bind(owner.0)
    .execute(pool)
    .await
    .expect("a project");
    sqlx::query("insert into milestones (id, project_id, title, sequence_order) values ($1, $2, 'Foundation', 1)")
        .bind(milestone.0)
        .bind(project.0)
        .execute(pool)
        .await
        .expect("a milestone");
    (project, milestone)
}

fn ngn(minor_units: i64) -> Money {
    Money::new(minor_units, "NGN".parse().expect("a currency"))
}

fn day() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 3, 1).expect("a date")
}

fn transaction(
    workspace: WorkspaceId,
    creator: UserId,
    creator_role: Role,
    scope_id: ProjectId,
    milestone: Option<MilestoneId>,
    created_at: DateTime<Utc>,
) -> Transaction {
    Transaction {
        id: TransactionId(Uuid::new_v4()),
        workspace_id: workspace,
        scope_type: LedgerScopeType::Project,
        scope_id: ScopeId(scope_id.0),
        milestone_id: milestone,
        amount: ngn(50_000_000),
        direction: TransactionDirection::PaymentIn,
        payment_reference: "BANK-001".into(),
        description: "First payment".into(),
        paid_at: day(),
        proof: None,
        status: TransactionStatus::Pending,
        created_by_user_id: creator,
        created_by_role: creator_role,
        acknowledged_by_user_id: None,
        acknowledged_by_role: None,
        acknowledged_at: None,
        dispute_reason: None,
        created_at,
        updated_at: created_at,
    }
}

fn event(
    tx: &Transaction,
    kind: TransactionEventType,
    actor: UserId,
    role: Role,
    note: Option<String>,
    at: DateTime<Utc>,
) -> TransactionEvent {
    TransactionEvent {
        id: TransactionEventId(Uuid::new_v4()),
        transaction_id: tx.id,
        event_type: kind,
        actor_user_id: actor,
        actor_role: role,
        note,
        created_at: at,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn transactions_round_trip_with_their_events_and_optimistic_locking(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let (project, milestone) = project_with_milestone(&pool, workspace, owner).await;
    let t0 = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");
    let mut tx = transaction(workspace, owner, Role::Client, project, Some(milestone), t0);
    tx.proof = Some(ProofAttachment {
        storage_key: Uuid::new_v4().to_string(),
        file_name: "receipt.png".into(),
        content_type: "image/png".into(),
        file_size_bytes: 72,
    });
    let created = event(
        &tx,
        TransactionEventType::Created,
        owner,
        Role::Client,
        None,
        t0,
    );

    let mut ctx = postgres.begin().await.expect("begin");
    ctx.create_transaction(&tx, &created).await.expect("create");
    ctx.commit().await.expect("commit");

    let mut ctx = postgres.begin().await.expect("begin");
    let found = ctx
        .find_transaction(tx.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found.id, tx.id);
    assert_eq!(found.workspace_id, workspace);
    assert_eq!(found.scope_type, LedgerScopeType::Project);
    assert_eq!(found.scope_id, ScopeId(project.0));
    assert_eq!(found.milestone_id, Some(milestone));
    assert_eq!(found.amount, ngn(50_000_000));
    assert_eq!(found.direction, TransactionDirection::PaymentIn);
    assert_eq!(found.payment_reference, "BANK-001");
    assert_eq!(found.status, TransactionStatus::Pending);
    assert_eq!(found.created_by_user_id, owner);
    assert_eq!(found.created_by_role, Role::Client);
    assert_eq!(found.proof, tx.proof);
    assert_eq!(found.created_at, t0);
    let events = ctx.list_events(tx.id).await.expect("events");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].event_type, TransactionEventType::Created);
    assert_eq!(events[0].actor_user_id, owner);
    ctx.commit().await.expect("commit");

    let verified_at =
        DateTime::from_timestamp_micros(Utc::now().timestamp_micros()).expect("a date");
    let mut verified = tx.clone();
    verified.status = TransactionStatus::Verified;
    verified.acknowledged_by_user_id = Some(owner);
    verified.acknowledged_by_role = Some(Role::Developer);
    verified.acknowledged_at = Some(verified_at);
    verified.updated_at = verified_at;
    let verified_event = event(
        &verified,
        TransactionEventType::Verified,
        verified.acknowledged_by_user_id.expect("actor"),
        Role::Developer,
        None,
        verified_at,
    );
    let mut ctx = postgres.begin().await.expect("begin");
    ctx.update_transaction(&verified, TransactionStatus::Pending, &verified_event)
        .await
        .expect("update");
    ctx.commit().await.expect("commit");

    let mut ctx = postgres.begin().await.expect("begin");
    let found = ctx
        .find_transaction(tx.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found.status, TransactionStatus::Verified);
    assert_eq!(found.acknowledged_by_role, Some(Role::Developer));
    assert_eq!(found.acknowledged_at, Some(verified_at));
    let events = ctx.list_events(tx.id).await.expect("events");
    assert_eq!(
        events.iter().map(|e| e.event_type).collect::<Vec<_>>(),
        vec![
            TransactionEventType::Created,
            TransactionEventType::Verified
        ]
    );
    ctx.commit().await.expect("commit");

    // A stale expected status is a conflict and appends no event.
    let stale_event = event(
        &verified,
        TransactionEventType::Disputed,
        owner,
        Role::Client,
        None,
        Utc::now(),
    );
    let mut ctx = postgres.begin().await.expect("begin");
    let error = ctx
        .update_transaction(&verified, TransactionStatus::Pending, &stale_event)
        .await
        .expect_err("stale expected status");
    assert_eq!(error.parts().1, "conflict", "{error}");
    ctx.commit().await.expect("commit");
    let mut ctx = postgres.begin().await.expect("begin");
    assert_eq!(
        ctx.list_events(tx.id).await.expect("events").len(),
        2,
        "the conflict appended nothing"
    );
    // The database refuses an edit of a verified transaction even by raw SQL.
    let raw = sqlx::query("update transactions set payment_reference = 'X' where id = $1")
        .bind(tx.id.0)
        .execute(&pool)
        .await;
    assert!(raw.is_err(), "verified is terminal in the schema");
    ctx.commit().await.expect("commit");

    // A transaction whose write is dropped leaves nothing.
    let ghost = transaction(workspace, owner, Role::Client, project, None, t0);
    let ghost_event = event(
        &ghost,
        TransactionEventType::Created,
        owner,
        Role::Client,
        None,
        t0,
    );
    let mut ctx = postgres.begin().await.expect("begin");
    ctx.create_transaction(&ghost, &ghost_event)
        .await
        .expect("create in the dropped transaction");
    drop(ctx);
    let mut ctx = postgres.begin().await.expect("begin");
    assert!(
        ctx.find_transaction(ghost.id)
            .await
            .expect("find")
            .is_none()
    );
    assert!(ctx.list_events(ghost.id).await.expect("events").is_empty());
    ctx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_schema_enforces_the_ledger_invariants(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let (project, milestone) = project_with_milestone(&pool, workspace, owner).await;
    let t0 = Utc::now();
    let tx = transaction(workspace, owner, Role::Client, project, Some(milestone), t0);
    let created = event(
        &tx,
        TransactionEventType::Created,
        owner,
        Role::Client,
        None,
        t0,
    );
    let mut ctx = postgres.begin().await.expect("begin");
    ctx.create_transaction(&tx, &created).await.expect("create");
    ctx.commit().await.expect("commit");

    let raw_updates = [
        (
            "update transactions set amount = 0 where id = $1",
            "zero amount",
        ),
        (
            "update transactions set amount = -1 where id = $1",
            "negative amount",
        ),
        (
            "update transactions set currency = 'ngn' where id = $1",
            "lower-case currency",
        ),
        (
            "update transactions set created_by_role = 'tenant' where id = $1",
            "a non-ledger creator role",
        ),
        (
            "update transactions set proof_file_name = 'x.png' where id = $1",
            "a partial proof",
        ),
        (
            "update transactions set proof_storage_key = 'k', proof_file_name = 'x', proof_content_type = 'image/svg+xml', proof_file_size_bytes = 10 where id = $1",
            "a proof type outside the list",
        ),
        (
            "update transactions set proof_storage_key = 'k', proof_file_name = 'x', proof_content_type = 'image/png', proof_file_size_bytes = 0 where id = $1",
            "an empty proof size",
        ),
        (
            "update transactions set proof_storage_key = 'k', proof_file_name = 'x', proof_content_type = 'image/png', proof_file_size_bytes = 10485761 where id = $1",
            "a proof over the limit",
        ),
        (
            "update transactions set status = 'verified' where id = $1",
            "verified without acknowledgement",
        ),
        (
            "update transactions set status = 'disputed', dispute_reason = '   ' where id = $1",
            "a blank dispute reason",
        ),
        (
            "update transactions set status = 'paid' where id = $1",
            "an unknown status",
        ),
        (
            "update transactions set direction = 'refund' where id = $1",
            "an unknown direction",
        ),
        (
            "update transactions set scope_type = 'building' where id = $1",
            "an unknown scope type",
        ),
        (
            "update transactions set acknowledged_by_user_id = $2 where id = $1",
            "an acknowledgement on a pending entry",
        ),
    ];
    for (sql, label) in raw_updates {
        let result = if sql.contains("$2") {
            sqlx::query(sql)
                .bind(tx.id.0)
                .bind(owner.0)
                .execute(&pool)
                .await
        } else {
            sqlx::query(sql).bind(tx.id.0).execute(&pool).await
        };
        assert!(result.is_err(), "{label} must be rejected");
    }

    let bad_event =
        "insert into transaction_events (id, transaction_id, event_type, actor_user_id, actor_role)
                     values ($1, $2, 'created', $3, 'tenant')";
    assert!(
        sqlx::query(bad_event)
            .bind(Uuid::new_v4())
            .bind(tx.id.0)
            .bind(owner.0)
            .execute(&pool)
            .await
            .is_err(),
        "an event needs a ledger actor role"
    );
    let bad_event_type =
        "insert into transaction_events (id, transaction_id, event_type, actor_user_id, actor_role)
                          values ($1, $2, 'changed', $3, 'client')";
    assert!(
        sqlx::query(bad_event_type)
            .bind(Uuid::new_v4())
            .bind(tx.id.0)
            .bind(owner.0)
            .execute(&pool)
            .await
            .is_err(),
        "an event type outside the list must be rejected"
    );
    assert!(
        sqlx::query("update transaction_events set note = 'x' where transaction_id = $1")
            .bind(tx.id.0)
            .execute(&pool)
            .await
            .is_err(),
        "events are append-only"
    );
    assert!(
        sqlx::query("delete from transaction_events where transaction_id = $1")
            .bind(tx.id.0)
            .execute(&pool)
            .await
            .is_err(),
        "events cannot be deleted"
    );

    // Voided is terminal too, and a transaction with events cannot be deleted.
    let voided_at = Utc::now();
    let mut voided = tx.clone();
    voided.status = TransactionStatus::Voided;
    voided.updated_at = voided_at;
    let void_event = event(
        &voided,
        TransactionEventType::Voided,
        owner,
        Role::Client,
        None,
        voided_at,
    );
    let mut ctx = postgres.begin().await.expect("begin");
    ctx.update_transaction(&voided, TransactionStatus::Pending, &void_event)
        .await
        .expect("void");
    ctx.commit().await.expect("commit");
    assert!(
        sqlx::query("update transactions set payment_reference = 'X' where id = $1")
            .bind(tx.id.0)
            .execute(&pool)
            .await
            .is_err(),
        "a voided transaction cannot change"
    );
    assert!(
        sqlx::query("delete from transactions where id = $1")
            .bind(tx.id.0)
            .execute(&pool)
            .await
            .is_err(),
        "a voided transaction cannot be deleted"
    );

    // A foreign key that does not exist maps to not found.
    let mut ctx = postgres.begin().await.expect("begin");
    let orphan = transaction(
        WorkspaceId(Uuid::new_v4()),
        owner,
        Role::Client,
        project,
        None,
        t0,
    );
    let orphan_event = event(
        &orphan,
        TransactionEventType::Created,
        owner,
        Role::Client,
        None,
        t0,
    );
    let error = ctx
        .create_transaction(&orphan, &orphan_event)
        .await
        .expect_err("a missing workspace");
    assert_eq!(
        error.parts(),
        (404, "not_found", "referenced record not found".into())
    );
    let mut missing_milestone =
        transaction(workspace, owner, Role::Client, project, Some(milestone), t0);
    missing_milestone.milestone_id = Some(MilestoneId(Uuid::new_v4()));
    let missing_event = event(
        &missing_milestone,
        TransactionEventType::Created,
        owner,
        Role::Client,
        None,
        t0,
    );
    ctx.commit().await.expect("commit");
    let mut ctx = postgres.begin().await.expect("begin");
    let error = ctx
        .create_transaction(&missing_milestone, &missing_event)
        .await
        .expect_err("a missing milestone");
    assert_eq!(
        error.parts(),
        (404, "not_found", "referenced record not found".into())
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn listing_filters_scopes_and_pages_by_keyset(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let (other_owner, other_workspace) = owner_with_workspace(&pool).await;
    let (project, milestone) = project_with_milestone(&pool, workspace, owner).await;
    let (other_project, _) = project_with_milestone(&pool, workspace, owner).await;
    let base = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");

    let mut rows = Vec::new();
    for (index, (direction, milestone_id, status)) in [
        (
            TransactionDirection::PaymentIn,
            Some(milestone),
            TransactionStatus::Pending,
        ),
        (
            TransactionDirection::ExpenseOut,
            None,
            TransactionStatus::Pending,
        ),
        (
            TransactionDirection::PaymentIn,
            Some(milestone),
            TransactionStatus::Disputed,
        ),
        (
            TransactionDirection::PaymentIn,
            None,
            TransactionStatus::Pending,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut tx = transaction(
            workspace,
            owner,
            Role::Client,
            project,
            milestone_id,
            base + Duration::days(index as i64),
        );
        tx.direction = direction;
        let created = event(
            &tx,
            TransactionEventType::Created,
            owner,
            Role::Client,
            None,
            tx.created_at,
        );
        let mut ctx = postgres.begin().await.expect("begin");
        ctx.create_transaction(&tx, &created).await.expect("create");
        if status == TransactionStatus::Disputed {
            tx.status = TransactionStatus::Disputed;
            tx.dispute_reason = Some("wrong".into());
            let disputed = event(
                &tx,
                TransactionEventType::Disputed,
                owner,
                Role::Developer,
                Some("wrong".into()),
                tx.created_at,
            );
            ctx.update_transaction(&tx, TransactionStatus::Pending, &disputed)
                .await
                .expect("dispute");
        }
        ctx.commit().await.expect("commit");
        rows.push(tx);
    }
    // Another scope and another workspace do not appear.
    for (ws, scope, created_by) in [
        (workspace, other_project, owner),
        (other_workspace, other_project, other_owner),
    ] {
        let tx = transaction(ws, created_by, Role::Client, scope, None, base);
        let created = event(
            &tx,
            TransactionEventType::Created,
            created_by,
            Role::Client,
            None,
            base,
        );
        let mut ctx = postgres.begin().await.expect("begin");
        ctx.create_transaction(&tx, &created).await.expect("create");
        ctx.commit().await.expect("commit");
    }

    let query = |status, milestone_id, direction, before, limit| TransactionQuery {
        workspace_id: workspace,
        scope_type: LedgerScopeType::Project,
        scope_id: ScopeId(project.0),
        status,
        milestone_id,
        direction,
        before,
        limit,
    };
    let mut ctx = postgres.begin().await.expect("begin");
    let all = ctx
        .list_transactions(&query(None, None, None, None, 10))
        .await
        .expect("all");
    assert_eq!(
        all.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[3].id, rows[2].id, rows[1].id, rows[0].id]
    );
    let pending = ctx
        .list_transactions(&query(
            Some(TransactionStatus::Pending),
            None,
            None,
            None,
            10,
        ))
        .await
        .expect("pending");
    assert_eq!(
        pending.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[3].id, rows[1].id, rows[0].id]
    );
    let disputed = ctx
        .list_transactions(&query(
            Some(TransactionStatus::Disputed),
            None,
            None,
            None,
            10,
        ))
        .await
        .expect("disputed");
    assert_eq!(
        disputed.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[2].id]
    );
    let by_milestone = ctx
        .list_transactions(&query(None, Some(milestone), None, None, 10))
        .await
        .expect("milestone");
    assert_eq!(
        by_milestone.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[2].id, rows[0].id]
    );
    let expenses = ctx
        .list_transactions(&query(
            None,
            None,
            Some(TransactionDirection::ExpenseOut),
            None,
            10,
        ))
        .await
        .expect("expense");
    assert_eq!(
        expenses.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[1].id]
    );
    let first = ctx
        .list_transactions(&query(None, None, None, None, 2))
        .await
        .expect("first");
    assert_eq!(
        first.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[3].id, rows[2].id]
    );
    let last = &first[1];
    let second = ctx
        .list_transactions(&query(
            None,
            None,
            None,
            Some((last.created_at, last.id)),
            10,
        ))
        .await
        .expect("second");
    assert_eq!(
        second.iter().map(|tx| tx.id).collect::<Vec<_>>(),
        vec![rows[1].id, rows[0].id]
    );
    ctx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn aggregation_groups_exact_sums_and_events_load_in_one_batch(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let (project, milestone) = project_with_milestone(&pool, workspace, owner).await;
    let (other_project, _) = project_with_milestone(&pool, workspace, owner).await;
    let second_milestone = MilestoneId(Uuid::new_v4());
    sqlx::query("insert into milestones (id, project_id, title, sequence_order) values ($1, $2, 'Framing', 2)")
        .bind(second_milestone.0)
        .bind(project.0)
        .execute(&pool)
        .await
        .expect("a second milestone");
    let base = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");

    let mut entries = Vec::new();
    for (index, (scope, milestone_id, status, cents)) in [
        (project, Some(milestone), TransactionStatus::Pending, 1),
        (project, Some(milestone), TransactionStatus::Pending, 2),
        (project, Some(milestone), TransactionStatus::Verified, 750),
        (project, None, TransactionStatus::Disputed, 300),
        (
            project,
            Some(second_milestone),
            TransactionStatus::Voided,
            400,
        ),
        (
            other_project,
            Some(milestone),
            TransactionStatus::Pending,
            999,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut tx = transaction(
            workspace,
            owner,
            Role::Client,
            scope,
            milestone_id,
            base + Duration::seconds(index as i64),
        );
        tx.amount = ngn(cents);
        match status {
            TransactionStatus::Verified => {
                tx.status = TransactionStatus::Verified;
                tx.acknowledged_by_user_id = Some(owner);
                tx.acknowledged_by_role = Some(Role::Developer);
                tx.acknowledged_at = Some(base);
            }
            TransactionStatus::Disputed => {
                tx.status = TransactionStatus::Disputed;
                tx.dispute_reason = Some("wrong".into());
            }
            TransactionStatus::Voided => tx.status = TransactionStatus::Voided,
            TransactionStatus::Pending => {}
        }
        let created = event(
            &tx,
            TransactionEventType::Created,
            owner,
            Role::Client,
            None,
            tx.created_at,
        );
        let mut ctx = postgres.begin().await.expect("begin");
        ctx.create_transaction(&tx, &created).await.expect("create");
        ctx.commit().await.expect("commit");
        entries.push(tx.id);
    }

    let mut ctx = postgres.begin().await.expect("begin");
    let buckets = ctx
        .aggregate_scope(workspace, LedgerScopeType::Project, ScopeId(project.0))
        .await
        .expect("aggregate");
    let mut summaries: Vec<(&str, String, i64, i64)> = buckets
        .iter()
        .map(|bucket| {
            let label = match bucket.milestone_id {
                Some(id) if id == milestone => "foundation",
                Some(id) if id == second_milestone => "framing",
                Some(_) => "unknown",
                None => "none",
            };
            (
                label,
                bucket.status.as_str().to_owned(),
                bucket.total.minor_units,
                bucket.count,
            )
        })
        .collect();
    summaries.sort();
    assert_eq!(
        summaries,
        vec![
            ("foundation", "pending".into(), 3, 2),
            ("foundation", "verified".into(), 750, 1),
            ("framing", "voided".into(), 400, 1),
            ("none", "disputed".into(), 300, 1),
        ],
        "grouped by milestone and status, exact cents, other projects excluded"
    );

    let events = ctx
        .events_for_transactions(&entries[..3])
        .await
        .expect("events batch");
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|e| entries[..3].contains(&e.transaction_id))
    );
    assert!(
        ctx.events_for_transactions(&[])
            .await
            .expect("empty")
            .is_empty()
    );
    ctx.commit().await.expect("commit");
}
