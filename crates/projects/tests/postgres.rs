// Adapter seam tests: every repository method against a real Postgres that
// the sqlx harness migrates from migrations/. Run them with `just test`.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use propty_core::{
    AppError, Currency, MediaAttachmentId, MilestoneId, MilestoneStatus, Money, ProgressUpdateId,
    ProjectId, ProjectStatus, UserId, WorkspaceId,
};
use propty_projects::adapters::postgres::Postgres;
use propty_projects::domain::*;
use propty_projects::ports::*;
use sqlx::PgPool;
use uuid::Uuid;

fn conflict() -> (u16, &'static str, String) {
    (
        409,
        "conflict",
        "a record with these values already exists".into(),
    )
}

fn missing() -> (u16, &'static str, String) {
    (404, "not_found", "referenced record not found".into())
}

fn day(month: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, 15).expect("a date")
}

fn ngn() -> Currency {
    "NGN".parse().expect("a currency")
}

/// A user and a workspace, committed; the identity tables the FKs need.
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

fn project(workspace: WorkspaceId, created_by: UserId, name: &str) -> Project {
    let now = Utc::now();
    Project {
        id: ProjectId(Uuid::new_v4()),
        workspace_id: workspace,
        name: name.into(),
        description: "A duplex".into(),
        location: Some("Plot 7, Lekki".into()),
        planned_budget: Money::new(125_000_000, ngn()),
        status: ProjectStatus::Planning,
        start_date: day(1),
        target_completion_date: day(12),
        created_by,
        created_at: now,
        updated_at: now,
    }
}

fn milestone(project: ProjectId, order: i32, created_at: DateTime<Utc>) -> Milestone {
    Milestone {
        id: MilestoneId(Uuid::new_v4()),
        project_id: project,
        title: format!("Milestone {order}"),
        description: String::new(),
        sequence_order: order,
        allocated_budget: None,
        target_date: None,
        status: MilestoneStatus::NotStarted,
        completed_at: None,
        created_at,
        updated_at: created_at,
    }
}

fn update(
    project: ProjectId,
    author: UserId,
    milestone: Option<MilestoneId>,
    recorded_at: DateTime<Utc>,
) -> ProgressUpdate {
    ProgressUpdate {
        id: ProgressUpdateId(Uuid::new_v4()),
        project_id: project,
        milestone_id: milestone,
        author_user_id: author,
        title: "Week 1".into(),
        body: "Cleared the site.".into(),
        recorded_at,
        created_at: recorded_at,
        updated_at: recorded_at,
    }
}

fn attachment(update: ProgressUpdateId, key: &str) -> MediaAttachment {
    MediaAttachment {
        id: MediaAttachmentId(Uuid::new_v4()),
        progress_update_id: update,
        storage_key: key.into(),
        file_name: "site.png".into(),
        content_type: "image/png".into(),
        file_size_bytes: 72,
        created_at: Utc::now(),
    }
}

/// Runs `body` in one transaction and commits it.
macro_rules! committed {
    ($postgres:expr, $tx:ident => $body:expr) => {{
        let mut $tx = $postgres.begin().await.expect("begin");
        async {
            $body;
            Ok::<(), AppError>(())
        }
        .await
        .expect("the writes");
        $tx.commit().await.expect("commit");
    }};
}

#[sqlx::test(migrations = "../../migrations")]
async fn projects_round_trip_and_keep_their_constraints(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let (_, elsewhere) = owner_with_workspace(&pool).await;

    let first = project(workspace, owner, "Lekki Villa");
    committed!(&postgres, tx => {
        tx.create_project(&first).await.expect("create");
    });

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_project(first.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(
        (found.id, found.workspace_id, found.created_by),
        (first.id, workspace, owner)
    );
    assert_eq!(found.name, "Lekki Villa");
    assert_eq!(found.description, "A duplex");
    assert_eq!(found.location.as_deref(), Some("Plot 7, Lekki"));
    assert_eq!(
        found.planned_budget,
        Money::new(125_000_000, ngn()),
        "money crosses as text and comes back exact"
    );
    assert_eq!(found.status, ProjectStatus::Planning);
    assert_eq!(
        (found.start_date, found.target_completion_date),
        (day(1), day(12))
    );
    assert!(found.created_at <= Utc::now() && found.updated_at >= found.created_at);
    assert!(
        tx.find_project(ProjectId(Uuid::new_v4()))
            .await
            .expect("find")
            .is_none()
    );
    tx.commit().await.expect("commit");

    let second = project(workspace, owner, "Ikoyi Towers");
    let elsewhere_project = project(elsewhere, owner, "Theirs");
    committed!(&postgres, tx => {
        tx.create_project(&second).await.expect("create");
        tx.create_project(&elsewhere_project).await.expect("create");
    });

    let mut tx = postgres.begin().await.expect("begin");
    let listed = tx.list_workspace_projects(workspace).await.expect("list");
    assert_eq!(
        listed.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Lekki Villa", "Ikoyi Towers"],
        "oldest first"
    );
    tx.commit().await.expect("commit");

    let mut next = first.clone();
    next.name = "Lekki Villas".into();
    next.location = None;
    next.planned_budget = Money::new(1, ngn());
    next.status = ProjectStatus::Completed;
    committed!(&postgres, tx => {
        tx.update_project(&next).await.expect("update");
    });
    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_project(first.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found.name, "Lekki Villas");
    assert_eq!(
        found.location, None,
        "a cleared nullable field stays cleared"
    );
    assert_eq!(found.planned_budget, Money::new(1, ngn()));
    assert_eq!(found.status, ProjectStatus::Completed);
    assert!(
        found.updated_at > first.updated_at,
        "the trigger moves updated_at"
    );
    let counts = tx
        .project_milestone_counts(&[first.id, second.id])
        .await
        .expect("counts");
    assert!(counts.is_empty(), "no milestones yet: {counts:?}");
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_project(&project(WorkspaceId(Uuid::new_v4()), owner, "Dangling"))
        .await
        .expect_err("a missing workspace");
    assert_eq!(error.parts(), missing(), "{error}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_schema_refuses_what_the_domain_refuses(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let base = project(workspace, owner, "Base");
    committed!(&postgres, tx => {
        tx.create_project(&base).await.expect("create");
    });

    let mut negative = project(workspace, owner, "Negative");
    negative.planned_budget = Money::new(-1, ngn());
    let mut inverted = project(workspace, owner, "Inverted");
    inverted.start_date = day(12);
    inverted.target_completion_date = day(1);
    for (label, bad) in [
        ("a negative budget", negative),
        ("a target before the start", inverted),
    ] {
        let mut tx = postgres.begin().await.expect("begin");
        let error = tx.create_project(&bad).await.expect_err(label);
        assert_eq!(
            error.parts().0,
            500,
            "{label}: the domain refuses it first; the schema is the backstop: {error}"
        );
    }

    for (sql, label) in [
        (
            "update projects set currency = 'ngn' where id = $1",
            "a lower-case currency",
        ),
        (
            "update projects set status = 'done' where id = $1",
            "an unknown status",
        ),
    ] {
        assert!(
            sqlx::query(sql)
                .bind(base.id.0)
                .execute(&pool)
                .await
                .is_err(),
            "{label} must be rejected"
        );
    }

    let id = Uuid::new_v4();
    let created_by = owner.0;
    let insert = "insert into projects (id, workspace_id, name, planned_budget_amount, currency, start_date, target_completion_date, created_by)
                  values ($1, $2, 'Raw', $3::numeric(15,2), 'NGN', '2026-01-15', '2026-12-31', $4)";
    assert!(
        sqlx::query(insert)
            .bind(id)
            .bind(workspace.0)
            .bind("-0.01")
            .bind(created_by)
            .execute(&pool)
            .await
            .is_err(),
        "the schema refuses a negative amount"
    );
    assert!(
        sqlx::query(insert)
            .bind(id)
            .bind(workspace.0)
            .bind("9999999999999.99")
            .bind(created_by)
            .execute(&pool)
            .await
            .is_ok(),
        "the schema holds the largest amount"
    );
    let largest: String =
        sqlx::query_scalar("select planned_budget_amount::text from projects where id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .expect("read back");
    assert_eq!(largest, "9999999999999.99");
    assert_eq!(
        Money::parse_minor_units(&largest),
        Ok(Money::MAX_MINOR_UNITS)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn milestones_round_trip_in_order_with_their_stamp(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let base = project(workspace, owner, "Base");
    committed!(&postgres, tx => {
        tx.create_project(&base).await.expect("create");
        assert_eq!(tx.next_sequence_order(base.id).await.expect("next"), 1, "the first position");
    });

    let t0 = Utc::now();
    let second = milestone(base.id, 2, t0);
    let first = milestone(base.id, 1, t0);
    let also_first = milestone(base.id, 1, t0 + Duration::seconds(1));
    let mut budgeted = milestone(base.id, 3, t0 + Duration::seconds(2));
    budgeted.allocated_budget = Some(Money::new(25_000_000, ngn()));
    budgeted.target_date = Some(day(6));
    committed!(&postgres, tx => {
        tx.create_milestone(&second).await.expect("create");
        tx.create_milestone(&first).await.expect("create");
        tx.create_milestone(&also_first).await.expect("create");
        tx.create_milestone(&budgeted).await.expect("create");
        assert_eq!(tx.next_sequence_order(base.id).await.expect("next"), 4);
    });

    let mut tx = postgres.begin().await.expect("begin");
    let listed = tx.list_project_milestones(base.id).await.expect("list");
    let ids: Vec<MilestoneId> = listed.iter().map(|m| m.id).collect();
    assert_eq!(
        ids,
        vec![first.id, also_first.id, second.id, budgeted.id],
        "by position, then age"
    );
    assert_eq!(
        listed[3].allocated_budget,
        Some(Money::new(25_000_000, ngn()))
    );
    assert_eq!(listed[3].target_date, Some(day(6)));
    assert!(
        listed
            .iter()
            .all(|m| m.status == MilestoneStatus::NotStarted && m.completed_at.is_none())
    );
    let found = tx
        .find_milestone(budgeted.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(found.title, "Milestone 3");
    assert!(
        tx.find_milestone(MilestoneId(Uuid::new_v4()))
            .await
            .expect("find")
            .is_none()
    );
    let counts = tx
        .project_milestone_counts(&[base.id])
        .await
        .expect("counts");
    assert_eq!(counts.len(), 1);
    assert_eq!(
        (counts[0].project_id, counts[0].total, counts[0].completed),
        (base.id, 4, 0)
    );
    tx.commit().await.expect("commit");

    let mut done = first.clone();
    done.status = MilestoneStatus::Completed;
    done.completed_at = Some(t0 + Duration::hours(1));
    committed!(&postgres, tx => {
        tx.update_milestone(&done).await.expect("complete");
    });
    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_milestone(first.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(
        found.completed_at.expect("stamped").timestamp_micros(),
        done.completed_at.expect("stamped").timestamp_micros(),
        "the stamp is exact at the store's precision"
    );
    let counts = tx
        .project_milestone_counts(&[base.id])
        .await
        .expect("counts");
    assert_eq!((counts[0].total, counts[0].completed), (4, 1));
    tx.commit().await.expect("commit");

    let mut reopened = done.clone();
    reopened.status = MilestoneStatus::InProgress;
    reopened.completed_at = None;
    committed!(&postgres, tx => {
        tx.update_milestone(&reopened).await.expect("reopen");
    });

    for (sql, label) in [
        (
            "update milestones set status = 'completed', completed_at = null where id = $1",
            "completed without a stamp",
        ),
        (
            "update milestones set status = 'in_progress', completed_at = now() where id = $1",
            "a stamp without being completed",
        ),
    ] {
        assert!(
            sqlx::query(sql)
                .bind(first.id.0)
                .execute(&pool)
                .await
                .is_err(),
            "{label} must be rejected"
        );
    }
    for (sql, label) in [
        (
            "update milestones set sequence_order = 0 where id = $1",
            "position zero",
        ),
        (
            "update milestones set allocated_budget_amount = -1 where id = $1",
            "a negative budget",
        ),
    ] {
        assert!(
            sqlx::query(sql)
                .bind(first.id.0)
                .execute(&pool)
                .await
                .is_err(),
            "{label} must be rejected"
        );
    }
    assert!(
        sqlx::query("update milestones set allocated_budget_amount = 500000.00 where id = $1")
            .bind(first.id.0)
            .execute(&pool)
            .await
            .is_ok(),
        "a budget is fine"
    );

    // The order is the whole list, and it moves only the milestones of that project.
    let elsewhere = project(workspace, owner, "Elsewhere");
    committed!(&postgres, tx => {
        tx.create_project(&elsewhere).await.expect("create");
        tx.create_milestone(&milestone(elsewhere.id, 1, t0))
            .await
            .expect("create");
    });
    committed!(&postgres, tx => {
        tx.reorder_milestones(
            base.id,
            &[budgeted.id, second.id, also_first.id, first.id],
        )
        .await
        .expect("reorder");
    });
    let mut tx = postgres.begin().await.expect("begin");
    let listed = tx.list_project_milestones(base.id).await.expect("list");
    assert_eq!(
        listed
            .iter()
            .map(|m| (m.id, m.sequence_order))
            .collect::<Vec<_>>(),
        vec![
            (budgeted.id, 1),
            (second.id, 2),
            (also_first.id, 3),
            (first.id, 4)
        ],
        "positions follow the given order"
    );
    let theirs = tx
        .list_project_milestones(elsewhere.id)
        .await
        .expect("list");
    assert_eq!(
        theirs[0].sequence_order, 1,
        "another project is not touched"
    );
    assert_eq!(tx.next_sequence_order(base.id).await.expect("next"), 5);
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn updates_page_newest_first_by_keyset(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let base = project(workspace, owner, "Base");
    let t0 = DateTime::from_timestamp_micros(1_767_225_600_123_456).expect("a date");
    committed!(&postgres, tx => {
        tx.create_project(&base).await.expect("create");
    });
    let foundation = milestone(base.id, 1, t0);
    committed!(&postgres, tx => {
        tx.create_milestone(&foundation).await.expect("create");
        for (index, (milestone, at)) in [
            (Some(foundation.id), t0 + Duration::days(1)),
            (None, t0 + Duration::days(2)),
            (Some(foundation.id), t0 + Duration::days(3)),
            (None, t0 + Duration::days(3)),
            (Some(foundation.id), t0 + Duration::days(4)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut row = update(base.id, owner, milestone, at);
            row.title = format!("Update {index}");
            // Rows 2 and 3 share a day; fixed ids make the tie-break rule
            // under test instead of a coin toss.
            row.id = ProgressUpdateId(match index {
                2 => Uuid::parse_str("00000000-0000-4000-8000-00000000000a").expect("uuid"),
                3 => Uuid::parse_str("00000000-0000-4000-8000-00000000000b").expect("uuid"),
                _ => Uuid::new_v4(),
            });
            tx.create_update(&row).await.expect("create");
        }
    });

    let mut tx = postgres.begin().await.expect("begin");
    let all = tx
        .list_project_updates(
            base.id,
            &UpdateQuery {
                milestone_id: None,
                before: None,
                limit: 10,
            },
        )
        .await
        .expect("list");
    let titles: Vec<&str> = all.iter().map(|u| u.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Update 4", "Update 3", "Update 2", "Update 1", "Update 0"],
        "newest first; the tie on day 3 breaks on the id, descending, by the database's own order"
    );

    let page = tx
        .list_project_updates(
            base.id,
            &UpdateQuery {
                milestone_id: None,
                before: None,
                limit: 2,
            },
        )
        .await
        .expect("page one");
    assert_eq!(page.len(), 2);
    let last = &page[1];
    let rest = tx
        .list_project_updates(
            base.id,
            &UpdateQuery {
                milestone_id: None,
                before: Some((last.recorded_at, last.id)),
                limit: 10,
            },
        )
        .await
        .expect("the rest");
    assert_eq!(rest.len(), 3, "the cursor row is not repeated");
    assert_eq!(
        rest[0].title, all[2].title,
        "and the order continues where the page stopped"
    );
    assert_eq!(rest.last().expect("last").title, "Update 0");

    let filtered = tx
        .list_project_updates(
            base.id,
            &UpdateQuery {
                milestone_id: Some(foundation.id),
                before: None,
                limit: 10,
            },
        )
        .await
        .expect("filtered");
    assert_eq!(
        filtered
            .iter()
            .map(|u| u.title.as_str())
            .collect::<Vec<_>>(),
        ["Update 4", "Update 2", "Update 0"]
    );

    let found = tx
        .find_update(all[0].id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(
        (
            found.title.as_str(),
            found.author_user_id,
            found.milestone_id
        ),
        ("Update 4", owner, Some(foundation.id))
    );
    assert_eq!(found.recorded_at, all[0].recorded_at);
    assert!(
        tx.find_update(ProgressUpdateId(Uuid::new_v4()))
            .await
            .expect("find")
            .is_none()
    );
    assert!(
        tx.list_project_updates(
            ProjectId(Uuid::new_v4()),
            &UpdateQuery {
                milestone_id: None,
                before: None,
                limit: 10
            }
        )
        .await
        .expect("list")
        .is_empty()
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let mut dangling = update(base.id, owner, Some(MilestoneId(Uuid::new_v4())), t0);
    dangling.title = "Dangling".into();
    let error = tx
        .create_update(&dangling)
        .await
        .expect_err("a milestone that does not exist");
    assert_eq!(error.parts(), missing(), "{error:?}");
    drop(tx);

    dangling.milestone_id = None;
    dangling.project_id = ProjectId(Uuid::new_v4());
    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_update(&dangling)
        .await
        .expect_err("a project that does not exist");
    assert_eq!(error.parts(), missing(), "{error:?}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn media_round_trip_and_load_for_many_updates_in_one_query(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let base = project(workspace, owner, "Base");
    committed!(&postgres, tx => {
        tx.create_project(&base).await.expect("create");
    });
    let a = update(base.id, owner, None, Utc::now());
    let b = update(base.id, owner, None, Utc::now());
    committed!(&postgres, tx => {
        tx.create_update(&a).await.expect("create");
        tx.create_update(&b).await.expect("create");
    });
    let photo = attachment(a.id, &Uuid::new_v4().to_string());
    let mut plan = attachment(a.id, &Uuid::new_v4().to_string());
    plan.content_type = "application/pdf".into();
    plan.file_name = "plan.pdf".into();
    plan.file_size_bytes = 10_485_760;
    let mut drawing = attachment(b.id, &Uuid::new_v4().to_string());
    drawing.file_size_bytes = 1;
    committed!(&postgres, tx => {
        tx.create_attachment(&photo).await.expect("create");
        tx.create_attachment(&plan).await.expect("create");
        tx.create_attachment(&drawing).await.expect("create");
    });

    let mut tx = postgres.begin().await.expect("begin");
    let found = tx
        .find_attachment(photo.id)
        .await
        .expect("find")
        .expect("found");
    assert_eq!(
        (
            found.storage_key.as_str(),
            found.file_name.as_str(),
            found.content_type.as_str(),
            found.file_size_bytes
        ),
        (photo.storage_key.as_str(), "site.png", "image/png", 72)
    );
    assert!(
        tx.find_attachment(MediaAttachmentId(Uuid::new_v4()))
            .await
            .expect("find")
            .is_none()
    );
    let loaded = tx
        .attachments_for_updates(&[a.id, b.id])
        .await
        .expect("load");
    assert_eq!(loaded.len(), 3, "one query for both updates");
    let for_a: Vec<&MediaAttachment> = loaded
        .iter()
        .filter(|m| m.progress_update_id == a.id)
        .collect();
    assert_eq!(
        for_a
            .iter()
            .map(|m| m.file_name.as_str())
            .collect::<Vec<_>>(),
        ["site.png", "plan.pdf"],
        "oldest first"
    );
    assert!(
        tx.attachments_for_updates(&[])
            .await
            .expect("none")
            .is_empty()
    );
    tx.commit().await.expect("commit");

    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_attachment(&photo)
        .await
        .expect_err("the same storage key twice");
    assert_eq!(error.parts(), conflict(), "{error}");
    let mut tx = postgres.begin().await.expect("begin");
    let error = tx
        .create_attachment(&attachment(ProgressUpdateId(Uuid::new_v4()), "x"))
        .await
        .expect_err("a missing update");
    assert_eq!(error.parts(), missing(), "{error}");

    for (size, label) in [(0, "an empty file"), (10_485_761, "a file over the limit")] {
        let sql = "insert into media_attachments (id, progress_update_id, storage_key, file_name, content_type, file_size_bytes)
                   values ($1, $2, $3, 'x', 'image/png', $4)";
        assert!(
            sqlx::query(sql)
                .bind(Uuid::new_v4())
                .bind(a.id.0)
                .bind(Uuid::new_v4().to_string())
                .bind(size)
                .execute(&pool)
                .await
                .is_err(),
            "{label} must be rejected"
        );
    }
    assert!(
        sqlx::query("update media_attachments set content_type = 'image/svg+xml' where id = $1")
            .bind(photo.id.0)
            .execute(&pool)
            .await
            .is_err(),
        "a type outside the list must be rejected"
    );

    committed!(&postgres, tx => {
        tx.delete_attachment(photo.id).await.expect("delete");
    });
    let mut tx = postgres.begin().await.expect("begin");
    assert!(
        tx.find_attachment(photo.id).await.expect("find").is_none(),
        "the row is gone"
    );
    let loaded = tx
        .attachments_for_updates(&[a.id, b.id])
        .await
        .expect("load");
    assert_eq!(
        loaded.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![plan.id, drawing.id],
        "the others stay"
    );
    let error = tx.delete_attachment(photo.id).await.expect_err("twice");
    assert_eq!(
        error.parts(),
        (404, "not_found", "attachment not found".into()),
        "{error}"
    );
    tx.commit().await.expect("commit");

    // Deleting an update takes its attachments with it; the schema keeps them in step.
    sqlx::query("delete from progress_updates where id = $1")
        .bind(a.id.0)
        .execute(&pool)
        .await
        .expect("delete the update");
    let mut tx = postgres.begin().await.expect("begin");
    assert!(
        tx.find_attachment(plan.id).await.expect("find").is_none(),
        "gone with its update"
    );
    assert!(
        tx.find_attachment(drawing.id)
            .await
            .expect("find")
            .is_some(),
        "the other update keeps its attachment"
    );
    tx.commit().await.expect("commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_transaction_that_is_dropped_writes_nothing(pool: PgPool) {
    let postgres = Postgres::new(pool.clone());
    let (owner, workspace) = owner_with_workspace(&pool).await;
    let ghost = project(workspace, owner, "Ghost");

    let mut tx = postgres.begin().await.expect("begin");
    tx.create_project(&ghost)
        .await
        .expect("create inside the transaction");
    drop(tx);

    let mut tx = postgres.begin().await.expect("begin");
    assert!(
        tx.find_project(ghost.id).await.expect("find").is_none(),
        "the rollback discarded the write"
    );
    tx.commit().await.expect("commit");
}
