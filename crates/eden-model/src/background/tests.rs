use chrono::{TimeDelta, Utc};
use diesel::prelude::*;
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

#[test]
fn test_insert_fresh_job() {
    let db = TestDatabase::new();

    let mut conn = db.connect();
    let payload = json!({ "hello": "world" });
    let id = new_job(&payload, None)
        .execute(&mut conn)
        .unwrap()
        .expect("job should be inserted");

    let job = BackgroundJob::find(&mut conn, id)
        .unwrap()
        .expect("job should be inserted");

    assert_eq!(job.payload, payload);
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
    assert_eq!(job.attempts, 0);
    assert_eq!(job.expected_finish_time, None);
}

#[test]
fn test_insert_skips_repeated_operation_id() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!({});

    let first = new_job(&payload, Some("challenge-42"))
        .execute(&mut conn)
        .unwrap();

    let repeat = new_job(&payload, Some("challenge-42"))
        .execute(&mut conn)
        .unwrap();

    assert!(first.is_some());
    assert_eq!(repeat, None);
}

#[test]
fn test_insert_never_skips_jobs_without_operation_id() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!({});

    let first = new_job(&payload, None).execute(&mut conn).unwrap();
    let second = new_job(&payload, None).execute(&mut conn).unwrap();

    assert!(first.is_some());
    assert!(second.is_some());
}

#[test]
fn test_claim_next_marks_due_job_running() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let id = insert(&mut conn, "ping", 0, None);

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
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

#[test]
fn test_claim_next_skips_delayed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, Some(from_now(TimeDelta::hours(1))));

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap();
    assert_eq!(job, None);
}

#[test]
fn test_claim_next_skips_unselected_job_types() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "pong", 0, None);

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap();
    assert_eq!(job, None);
}

#[test]
fn test_claim_next_orders_by_priority_then_run_at() {
    let db = TestDatabase::new();
    let mut conn = db.connect();

    let older = insert(&mut conn, "ping", 0, Some(from_now(-TimeDelta::minutes(2))));
    let newer = insert(&mut conn, "ping", 0, Some(from_now(-TimeDelta::minutes(1))));
    let urgent = insert(&mut conn, "ping", 5, Some(from_now(-TimeDelta::seconds(1))));

    let claimed =
        std::iter::from_fn(|| BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap())
            .map(|job| job.id)
            .collect::<Vec<_>>();

    assert_eq!(claimed, [urgent, older, newer]);
}

#[test]
fn test_claim_next_skips_running_job_before_its_deadline() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);

    BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap();
    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap();

    assert_eq!(job, None);
}

#[test]
fn test_claim_next_reclaims_hung_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let id = insert(&mut conn, "ping", 0, None);

    BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap();
    set_deadline(&mut conn, id, from_now(-TimeDelta::seconds(1)));

    let job = BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT)
        .unwrap()
        .expect("hung job should be claimed again");

    assert_eq!(job.id, id);
    assert_eq!(job.status, BackgroundJobStatus::Running);
    assert_eq!(job.attempts, 2);
    assert!(job.expected_finish_time.unwrap() > Timestamp::now());
}

#[test]
fn test_claim_next_skips_job_locked_by_another_claim() {
    let db = TestDatabase::new();
    let mut first = db.connect();
    let mut second = db.connect();
    insert(&mut first, "ping", 0, None);

    first
        .transaction::<_, diesel::result::Error, _>(|first| {
            let claimed = BackgroundJob::claim_next(first, KEYS, TIMEOUT)?;
            assert!(claimed.is_some());

            let concurrent = BackgroundJob::claim_next(&mut second, KEYS, TIMEOUT)?;
            assert_eq!(concurrent, None);
            Ok(())
        })
        .unwrap();
}

#[test]
fn test_complete_marks_running_job_completed() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);
    let job = claim(&mut conn);

    assert!(BackgroundJob::complete(&mut conn, job.id, job.attempts).unwrap());
    assert!(!BackgroundJob::complete(&mut conn, job.id, job.attempts).unwrap());

    let job = BackgroundJob::find(&mut conn, job.id).unwrap().unwrap();
    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.expected_finish_time, None);
    assert_eq!(job.last_error, None);
}

#[test]
fn test_complete_rejects_unclaimed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let id = insert(&mut conn, "ping", 0, None);

    assert!(!BackgroundJob::complete(&mut conn, id, 0).unwrap());
    assert!(!BackgroundJob::complete(&mut conn, Uuid::new_v4(), 0).unwrap());
}

#[test]
fn test_complete_rejects_job_past_its_deadline() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);
    let job = claim(&mut conn);
    set_deadline(&mut conn, job.id, from_now(-TimeDelta::seconds(1)));

    assert!(!BackgroundJob::complete(&mut conn, job.id, job.attempts).unwrap());

    let job = BackgroundJob::find(&mut conn, job.id).unwrap().unwrap();
    assert_eq!(job.status, BackgroundJobStatus::Running);
}

#[test]
fn test_complete_rejects_stale_attempt_of_reclaimed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);

    let stale = claim(&mut conn);
    set_deadline(&mut conn, stale.id, from_now(-TimeDelta::seconds(1)));
    let current = claim(&mut conn);

    assert!(!BackgroundJob::complete(&mut conn, stale.id, stale.attempts).unwrap());
    assert!(!BackgroundJob::fail(&mut conn, stale.id, stale.attempts, "late").unwrap());
    assert!(BackgroundJob::complete(&mut conn, current.id, current.attempts).unwrap());
}

#[test]
fn test_fail_keeps_job_from_being_claimed() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);
    let job = claim(&mut conn);

    assert!(BackgroundJob::fail(&mut conn, job.id, job.attempts, "boom").unwrap());

    let job = BackgroundJob::find(&mut conn, job.id).unwrap().unwrap();
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.expected_finish_time, None);
    assert_eq!(job.last_error.as_deref(), Some("boom"));

    set_deadline(&mut conn, job.id, from_now(-TimeDelta::seconds(1)));
    assert_eq!(
        BackgroundJob::claim_next(&mut conn, KEYS, TIMEOUT).unwrap(),
        None
    );
}

#[test]
fn test_fail_rejects_job_that_is_not_running() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    insert(&mut conn, "ping", 0, None);
    let job = claim(&mut conn);
    BackgroundJob::complete(&mut conn, job.id, job.attempts).unwrap();

    let unclaimed = insert(&mut conn, "ping", 0, None);

    assert!(!BackgroundJob::fail(&mut conn, job.id, job.attempts, "boom").unwrap());
    assert!(!BackgroundJob::fail(&mut conn, unclaimed, 0, "boom").unwrap());
    assert!(!BackgroundJob::fail(&mut conn, Uuid::new_v4(), 0, "boom").unwrap());

    let job = BackgroundJob::find(&mut conn, job.id).unwrap().unwrap();
    assert_eq!(job.status, BackgroundJobStatus::Completed);
}

#[test]
fn test_aggregates_counts_jobs_by_state() {
    let db = TestDatabase::new();
    let mut conn = db.connect();

    insert(&mut conn, "ping", 0, None);
    insert(&mut conn, "ping", 0, Some(from_now(TimeDelta::hours(1))));

    insert(&mut conn, "ping", 10, None);
    claim(&mut conn);

    insert(&mut conn, "ping", 10, None);
    let hung = claim(&mut conn);

    insert(&mut conn, "ping", 10, None);
    let failed = claim(&mut conn);
    BackgroundJob::fail(&mut conn, failed.id, failed.attempts, "boom").unwrap();

    insert(&mut conn, "ping", 10, None);
    let completed = claim(&mut conn);
    BackgroundJob::complete(&mut conn, completed.id, completed.attempts).unwrap();

    // Expired last, because any claim after this would recover the hung job.
    set_deadline(&mut conn, hung.id, from_now(-TimeDelta::seconds(1)));
    insert(&mut conn, "pong", 0, None);

    let counts = BackgroundJob::aggregates(&mut conn, KEYS).unwrap();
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

fn insert(
    conn: &mut PgConnection,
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
        .unwrap()
        .expect("job should be inserted")
}

fn claim(conn: &mut PgConnection) -> BackgroundJob {
    BackgroundJob::claim_next(conn, KEYS, TIMEOUT)
        .unwrap()
        .expect("a job should be claimable")
}

/// Moves a job's deadline, such as into the past to make a running job hung.
fn set_deadline(conn: &mut PgConnection, id: Uuid, deadline: Timestamp) {
    diesel::update(background_jobs::table.filter(background_jobs::id.eq(id)))
        .set(background_jobs::expected_finish_time.eq(Some(deadline)))
        .execute(conn)
        .unwrap();
}

fn from_now(delta: TimeDelta) -> Timestamp {
    (Utc::now() + delta).into()
}
