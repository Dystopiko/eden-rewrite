use chrono::{TimeDelta, Utc};
use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::{AsyncConnection, AsyncPgConnection};
use eden_database::enums::BackgroundJobStatus;
use eden_database::schema::background_jobs;
use eden_test_harness::database::TestDatabase;
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

use crate::background::{BackgroundJob, NewBackgroundJob};
use crate::timestamp::Timestamp;

const KEYS: &[&str] = &["default.ping"];
const TIMEOUT: Duration = Duration::from_secs(60);

#[tokio::test]
async fn test_insert_fresh_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let payload = json!({ "hello": "world" });
    let id = new_job(&payload, None)
        .execute(&mut conn)
        .await
        .unwrap()
        .expect("job should be inserted");

    let job = BackgroundJob::find(&mut conn, id)
        .await
        .unwrap()
        .expect("job should be inserted");

    assert_eq!(job.payload, payload);
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
    assert_eq!(job.attempts, 0);
    assert_eq!(job.expected_finish_time, None);
}

#[tokio::test]
async fn test_insert_skips_repeated_operation_id() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let payload = json!({});

    let first = new_job(&payload, Some("challenge-42"))
        .execute(&mut conn)
        .await
        .unwrap();

    let repeat = new_job(&payload, Some("challenge-42"))
        .execute(&mut conn)
        .await
        .unwrap();

    assert!(first.is_some());
    assert_eq!(repeat, None);
}

#[tokio::test]
async fn test_insert_never_skips_jobs_without_operation_id() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let payload = json!({});

    let first = new_job(&payload, None).execute(&mut conn).await.unwrap();
    let second = new_job(&payload, None).execute(&mut conn).await.unwrap();

    assert!(first.is_some());
    assert!(second.is_some());
}

#[tokio::test]
async fn test_claim_next_marks_due_job_running() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let id = insert(&mut conn, "ping", 0, None).await;

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap()
        .expect("due job should be claimed");

    assert_eq!(job.id, id);
    assert_eq!(job.status, BackgroundJobStatus::Running);
    assert_eq!(job.attempts, 1);

    let deadline = job
        .expected_finish_time
        .expect("claim should set a deadline");

    assert!(deadline > Timestamp::now());
}

#[tokio::test]
async fn test_claim_next_skips_delayed_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, Some(from_now(TimeDelta::hours(1)))).await;

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    assert_eq!(job, None);
}

#[tokio::test]
async fn test_claim_next_skips_unselected_job_types() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    insert(&mut conn, "pong", 0, None).await;

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    assert_eq!(job, None);
}

#[tokio::test]
async fn test_claim_next_orders_by_priority_then_run_at() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let older = insert(&mut conn, "ping", 0, Some(from_now(-TimeDelta::minutes(2)))).await;
    let newer = insert(&mut conn, "ping", 0, Some(from_now(-TimeDelta::minutes(1)))).await;
    let urgent = insert(&mut conn, "ping", 5, Some(from_now(-TimeDelta::seconds(1)))).await;

    let mut claimed = Vec::new();
    while let Some(job) = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap()
    {
        claimed.push(job.id);
    }

    assert_eq!(claimed, [urgent, older, newer]);
}

#[tokio::test]
async fn test_claim_next_skips_running_job_before_its_deadline() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;

    BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    assert_eq!(job, None);
}

#[tokio::test]
async fn test_claim_next_reclaims_hung_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let id = insert(&mut conn, "ping", 0, None).await;

    BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    set_deadline(&mut conn, id, from_now(-TimeDelta::seconds(1))).await;

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap()
        .expect("hung job should be claimed again");

    assert_eq!(job.id, id);
    assert_eq!(job.status, BackgroundJobStatus::Running);
    assert_eq!(job.attempts, 2);
    assert!(job.expected_finish_time.unwrap() > Timestamp::now());
}

#[tokio::test]
async fn test_claim_next_skips_job_locked_by_another_claim() {
    let db = TestDatabase::new();

    let mut first = db.connect_async().await;
    let mut second = db.connect_async().await;
    insert(&mut first, "ping", 0, None).await;

    first
        .transaction::<_, diesel::result::Error, _>(async |first| {
            let claimed = BackgroundJob::claim_next(first, KEYS, TIMEOUT).await?;
            assert!(claimed.is_some());

            let concurrent = BackgroundJob::claim_next(&mut second, KEYS, TIMEOUT).await?;
            assert_eq!(concurrent, None);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn test_complete_marks_running_job_completed() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;
    let job = claim(&mut conn).await;

    let marked_as_complete = BackgroundJob::complete(&mut conn, job.id, job.attempts)
        .await
        .unwrap();

    assert!(marked_as_complete);

    let marked_as_complete = BackgroundJob::complete(&mut conn, job.id, job.attempts)
        .await
        .unwrap();

    assert!(!marked_as_complete);

    let job = BackgroundJob::find(&mut conn, job.id)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.expected_finish_time, None);
    assert_eq!(job.last_error, None);
}

#[tokio::test]
async fn test_complete_rejects_unclaimed_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let id = insert(&mut conn, "ping", 0, None).await;

    let marked_as_complete = BackgroundJob::complete(&mut conn, id, 0).await.unwrap();
    assert!(!marked_as_complete);

    let marked_as_complete = BackgroundJob::complete(&mut conn, Uuid::new_v4(), 0)
        .await
        .unwrap();

    assert!(!marked_as_complete);
}

#[tokio::test]
async fn test_complete_rejects_job_past_its_deadline() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;

    let job = claim(&mut conn).await;
    set_deadline(&mut conn, job.id, from_now(-TimeDelta::seconds(1))).await;

    let marked_as_complete = BackgroundJob::complete(&mut conn, job.id, job.attempts)
        .await
        .unwrap();

    assert!(!marked_as_complete);

    let job = BackgroundJob::find(&mut conn, job.id)
        .await
        .unwrap()
        .expect("should find an existing job");

    assert_eq!(job.status, BackgroundJobStatus::Running);
}

#[tokio::test]
async fn test_complete_rejects_stale_attempt_of_reclaimed_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;

    let stale = claim(&mut conn).await;
    set_deadline(&mut conn, stale.id, from_now(-TimeDelta::seconds(1))).await;

    let current = claim(&mut conn).await;
    let marked_as_completed = BackgroundJob::complete(&mut conn, stale.id, stale.attempts)
        .await
        .unwrap();

    assert!(!marked_as_completed);

    let marked_as_failed = BackgroundJob::fail(&mut conn, stale.id, stale.attempts, "late")
        .await
        .unwrap();

    assert!(!marked_as_failed);

    let marked_as_completed = BackgroundJob::complete(&mut conn, current.id, current.attempts)
        .await
        .unwrap();

    assert!(marked_as_completed);
}

#[tokio::test]
async fn test_fail_keeps_job_from_being_claimed() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;

    let job = claim(&mut conn).await;
    let marked_as_failed = BackgroundJob::fail(&mut conn, job.id, job.attempts, "boom")
        .await
        .unwrap();

    assert!(marked_as_failed);

    let job = BackgroundJob::find(&mut conn, job.id)
        .await
        .unwrap()
        .expect("should find an exact existing job");

    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.expected_finish_time, None);
    assert_eq!(job.last_error.as_deref(), Some("boom"));

    set_deadline(&mut conn, job.id, from_now(-TimeDelta::seconds(1))).await;

    let next_job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    assert_eq!(next_job, None);
}

#[tokio::test]
async fn test_retry_reschedules_running_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;
    let job = claim(&mut conn).await;

    let rescheduled = BackgroundJob::retry(
        &mut conn,
        job.id,
        job.attempts,
        Duration::from_secs(3600),
        "boom",
    )
    .await
    .unwrap();

    assert!(rescheduled);

    let job = BackgroundJob::find(&mut conn, job.id)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
    assert_eq!(job.attempts, 1);
    assert_eq!(job.expected_finish_time, None);
    assert_eq!(job.last_error.as_deref(), Some("boom"));
    assert!(job.run_at > from_now(TimeDelta::minutes(59)));

    let next_job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .await
        .unwrap();

    assert_eq!(next_job, None, "a job in backoff should not be claimable");
}

#[tokio::test]
async fn test_retry_rejects_stale_attempt_of_reclaimed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;

    let stale = claim(&mut conn).await;
    set_deadline(&mut conn, stale.id, from_now(-TimeDelta::seconds(1))).await;
    let current = claim(&mut conn).await;

    let rescheduled =
        BackgroundJob::retry(&mut conn, stale.id, stale.attempts, Duration::ZERO, "late")
            .await
            .unwrap();

    assert!(!rescheduled);

    let job = BackgroundJob::find(&mut conn, current.id)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(job.status, BackgroundJobStatus::Running);
}

#[tokio::test]
async fn test_fail_rejects_job_that_is_not_running() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    insert(&mut conn, "ping", 0, None).await;
    let job = claim(&mut conn).await;
    BackgroundJob::complete(&mut conn, job.id, job.attempts)
        .await
        .unwrap();

    let unclaimed = insert(&mut conn, "ping", 0, None).await;

    let did_mark = BackgroundJob::fail(&mut conn, job.id, job.attempts, "boom")
        .await
        .unwrap();

    assert!(!did_mark);

    let did_mark = BackgroundJob::fail(&mut conn, unclaimed, 0, "boom")
        .await
        .unwrap();

    assert!(!did_mark);

    let did_mark = BackgroundJob::fail(&mut conn, Uuid::new_v4(), 0, "boom")
        .await
        .unwrap();

    assert!(!did_mark);

    let job = BackgroundJob::find(&mut conn, job.id)
        .await
        .unwrap()
        .unwrap();

    assert_eq!(job.status, BackgroundJobStatus::Completed);
}

#[tokio::test]
async fn test_aggregates_counts_jobs_by_state() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    insert(&mut conn, "ping", 0, None).await;
    insert(&mut conn, "ping", 0, Some(from_now(TimeDelta::hours(1)))).await;

    insert(&mut conn, "ping", 10, None).await;
    claim(&mut conn).await;

    insert(&mut conn, "ping", 10, None).await;
    let hung = claim(&mut conn).await;

    insert(&mut conn, "ping", 10, None).await;

    let failed = claim(&mut conn).await;
    BackgroundJob::fail(&mut conn, failed.id, failed.attempts, "boom")
        .await
        .unwrap();

    insert(&mut conn, "ping", 10, None).await;

    let completed = claim(&mut conn).await;
    BackgroundJob::complete(&mut conn, completed.id, completed.attempts)
        .await
        .unwrap();

    // Expired last, because any claim after this would recover the hung job.
    set_deadline(&mut conn, hung.id, from_now(-TimeDelta::seconds(1))).await;
    insert(&mut conn, "pong", 0, None).await;

    let counts = BackgroundJob::aggregates(&mut conn, KEYS).await.unwrap();
    assert_eq!(counts.pending, 1);
    assert_eq!(counts.scheduled, 1);
    assert_eq!(counts.running, 2, "a hung job also counts as running");
    assert_eq!(counts.failed, 1);
    assert_eq!(counts.hanged, 1);
}

fn new_job<'a>(payload: &'a Value, operation_id: Option<&'a str>) -> NewBackgroundJob<'a> {
    NewBackgroundJob::builder()
        .id(Uuid::new_v4())
        .queue("default")
        .job_type("ping")
        .payload(payload)
        .maybe_operation_id(operation_id)
        .priority(0)
        .build()
}

async fn insert(
    conn: &mut AsyncPgConnection,
    job_type: &str,
    priority: i16,
    run_at: Option<Timestamp>,
) -> Uuid {
    NewBackgroundJob::builder()
        .id(Uuid::new_v4())
        .queue("default")
        .job_type(job_type)
        .payload(&json!({}))
        .maybe_run_at(run_at)
        .priority(priority)
        .build()
        .execute(conn)
        .await
        .unwrap()
        .expect("job should be inserted")
}

async fn claim(conn: &mut AsyncPgConnection) -> BackgroundJob {
    BackgroundJob::claim_next(conn, KEYS, TIMEOUT)
        .await
        .unwrap()
        .expect("a job should be claimable")
}

/// Moves a job's deadline, such as into the past to make a running job hung.
async fn set_deadline(conn: &mut AsyncPgConnection, id: Uuid, deadline: Timestamp) {
    use diesel_async::RunQueryDsl;

    diesel::update(background_jobs::table.filter(background_jobs::id.eq(id)))
        .set(background_jobs::expected_finish_time.eq(Some(deadline)))
        .execute(conn)
        .await
        .unwrap();
}

fn from_now(delta: TimeDelta) -> Timestamp {
    (Utc::now() + delta).into()
}
