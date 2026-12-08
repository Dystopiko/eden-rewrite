use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use diesel::sql_query;
use eden_test_harness::database::TestDatabase;
use serde_json::{Value, json};
use uuid::Uuid;

use super::*;

const LEASE: Duration = Duration::from_secs(60);

fn keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(ToString::to_string).collect()
}

fn new_job<'a>(payload: &'a Value, operation_id: Option<&'a str>) -> NewBackgroundJob<'a> {
    NewBackgroundJob {
        id: Uuid::new_v4(),
        queue: "default",
        job_type: "ping",
        payload,
        operation_id,
        priority: 0,
        delay: Duration::ZERO,
    }
}

fn insert_job(conn: &mut PgConnection, job: &NewBackgroundJob<'_>) -> Uuid {
    insert(conn, job).unwrap().expect("job should be inserted")
}

#[test]
fn insert_stores_a_pending_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();

    let payload = json!({ "name": "eden" });
    let id = insert_job(&mut conn, &new_job(&payload, None));

    let job = find(&mut conn, id).unwrap().unwrap();
    assert_eq!(job.payload, payload);
    assert_eq!(job.status, BackgroundJobStatus::Pending);
    assert_eq!(job.attempts, 0);
    assert_eq!(job.locked_until, None);
}

#[test]
fn insert_deduplicates_by_operation_id() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let first = insert(&mut conn, &new_job(&payload, Some("op-1"))).unwrap();
    let repeat = insert(&mut conn, &new_job(&payload, Some("op-1"))).unwrap();
    let other = insert(&mut conn, &new_job(&payload, Some("op-2"))).unwrap();

    assert!(first.is_some());
    assert!(repeat.is_none());
    assert!(other.is_some());
}

#[test]
fn insert_deduplicates_within_the_same_job_type_only() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let mut other_type = new_job(&payload, Some("op-1"));
    other_type.job_type = "pong";

    assert!(
        insert(&mut conn, &new_job(&payload, Some("op-1")))
            .unwrap()
            .is_some()
    );
    assert!(insert(&mut conn, &other_type).unwrap().is_some());
}

#[test]
fn insert_without_operation_id_never_conflicts() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    assert!(
        insert(&mut conn, &new_job(&payload, None))
            .unwrap()
            .is_some()
    );
    assert!(
        insert(&mut conn, &new_job(&payload, None))
            .unwrap()
            .is_some()
    );
}

#[test]
fn insert_allows_an_operation_id_again_after_completion() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let id = insert_job(&mut conn, &new_job(&payload, Some("op-1")));
    let job = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();
    assert!(complete(&mut conn, id, job.attempts).unwrap());

    assert!(
        insert(&mut conn, &new_job(&payload, Some("op-1")))
            .unwrap()
            .is_some()
    );
}

#[test]
fn insert_rolls_back_with_the_caller_transaction() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let result: QueryResult<()> = conn.transaction(|conn| {
        insert_job(conn, &new_job(&payload, None));
        Err(diesel::result::Error::RollbackTransaction)
    });
    assert!(result.is_err());

    let counts = counts(&mut conn, &keys(&["default.ping"])).unwrap();
    assert_eq!(counts, JobCounts::default());
}

#[test]
fn claim_takes_a_lease_and_counts_the_attempt() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    let id = insert_job(&mut conn, &new_job(&payload, None));

    let job = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();
    assert_eq!(job.id, id);
    assert_eq!(job.attempts, 1);
    assert!(job.locked_until.is_some());

    // The lease keeps the job from being claimed twice.
    assert!(
        claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
            .unwrap()
            .is_none()
    );
}

#[test]
fn claim_runs_higher_priority_first_then_oldest() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let first = insert_job(&mut conn, &new_job(&payload, None));
    let second = insert_job(&mut conn, &new_job(&payload, None));
    let mut urgent = new_job(&payload, None);
    urgent.priority = 10;
    let urgent = insert_job(&mut conn, &urgent);

    let mut claimed = Vec::new();
    while let Some(job) = claim_next(&mut conn, &keys(&["default.ping"]), LEASE).unwrap() {
        claimed.push(job.id);
    }
    assert_eq!(claimed, [urgent, first, second]);
}

#[test]
fn claim_only_takes_requested_keys() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    insert_job(&mut conn, &new_job(&payload, None));

    assert!(
        claim_next(&mut conn, &keys(&["default.pong", "other.ping"]), LEASE)
            .unwrap()
            .is_none()
    );
    assert!(claim_next(&mut conn, &[], LEASE).unwrap().is_none());
    assert!(
        claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
            .unwrap()
            .is_some()
    );
}

#[test]
fn claim_skips_jobs_that_are_not_due() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let mut delayed = new_job(&payload, None);
    delayed.delay = Duration::from_secs(3600);
    insert_job(&mut conn, &delayed);

    assert!(
        claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
            .unwrap()
            .is_none()
    );
    let counts = counts(&mut conn, &keys(&["default.ping"])).unwrap();
    assert_eq!((counts.pending, counts.scheduled), (0, 1));
}

#[test]
fn claim_recovers_a_job_with_an_expired_lease() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    let id = insert_job(&mut conn, &new_job(&payload, None));

    claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();
    sql_query("UPDATE background_jobs SET locked_until = now() - interval '1 second'")
        .execute(&mut conn)
        .unwrap();

    let job = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();
    assert_eq!(job.id, id);
    assert_eq!(job.attempts, 2);
}

#[test]
fn claim_never_returns_the_same_job_to_concurrent_workers() {
    const JOBS: usize = 40;

    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    for _ in 0..JOBS {
        insert_job(&mut conn, &new_job(&payload, None));
    }

    let workers = (0..4).map(|_| {
        let mut conn = db.connect();
        thread::spawn(move || {
            let mut claimed = Vec::new();
            while let Some(job) = claim_next(&mut conn, &keys(&["default.ping"]), LEASE).unwrap() {
                claimed.push(job.id);
            }
            claimed
        })
    });

    let claimed = workers
        .flat_map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(claimed.len(), JOBS);
    assert_eq!(claimed.iter().collect::<HashSet<_>>().len(), JOBS);
}

#[test]
fn stale_attempt_cannot_change_a_reclaimed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    let id = insert_job(&mut conn, &new_job(&payload, None));

    let stale = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();
    sql_query("UPDATE background_jobs SET locked_until = now() - interval '1 second'")
        .execute(&mut conn)
        .unwrap();
    let current = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();

    assert!(!complete(&mut conn, id, stale.attempts).unwrap());
    assert!(!retry(&mut conn, id, stale.attempts, Duration::ZERO, "stale").unwrap());
    assert!(!fail(&mut conn, id, stale.attempts, "stale").unwrap());

    let job = find(&mut conn, id).unwrap().unwrap();
    assert_eq!(job.attempts, current.attempts);
    assert_eq!(job.status, BackgroundJobStatus::Pending);
    assert_eq!(job.last_error, None);

    assert!(complete(&mut conn, id, current.attempts).unwrap());
    assert!(find(&mut conn, id).unwrap().is_none());
}

#[test]
fn retry_releases_the_lease_and_schedules_the_next_attempt() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    let id = insert_job(&mut conn, &new_job(&payload, None));
    let job = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();

    assert!(
        retry(
            &mut conn,
            id,
            job.attempts,
            Duration::from_secs(3600),
            "boom"
        )
        .unwrap()
    );

    let job = find(&mut conn, id).unwrap().unwrap();
    assert_eq!(job.locked_until, None);
    assert_eq!(job.last_error.as_deref(), Some("boom"));
    assert!(
        claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
            .unwrap()
            .is_none()
    );

    let counts = counts(&mut conn, &keys(&["default.ping"])).unwrap();
    assert_eq!(
        (counts.pending, counts.scheduled, counts.running),
        (0, 1, 0)
    );
}

#[test]
fn fail_keeps_the_job_but_stops_claims() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);
    let id = insert_job(&mut conn, &new_job(&payload, None));
    let job = claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();

    assert!(fail(&mut conn, id, job.attempts, "gave up").unwrap());

    let job = find(&mut conn, id).unwrap().unwrap();
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.last_error.as_deref(), Some("gave up"));
    assert!(
        claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
            .unwrap()
            .is_none()
    );

    let counts = counts(&mut conn, &keys(&["default.ping"])).unwrap();
    assert_eq!((counts.pending, counts.failed), (0, 1));
}

#[test]
fn counts_separate_states_and_ignore_other_keys() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!(null);

    let mut other = new_job(&payload, None);
    other.job_type = "pong";
    insert_job(&mut conn, &other);

    let mut delayed = new_job(&payload, None);
    delayed.delay = Duration::from_secs(3600);
    insert_job(&mut conn, &delayed);

    insert_job(&mut conn, &new_job(&payload, None));
    insert_job(&mut conn, &new_job(&payload, None));
    claim_next(&mut conn, &keys(&["default.ping"]), LEASE)
        .unwrap()
        .unwrap();

    let counts = counts(&mut conn, &keys(&["default.ping"])).unwrap();
    assert_eq!(
        counts,
        JobCounts {
            pending: 1,
            scheduled: 1,
            running: 1,
            failed: 0,
        }
    );
}
