use chrono::TimeDelta;
use diesel::QueryDsl;
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use eden_background_worker::CanEnqueue;
use eden_database::schema::background_jobs;
use eden_model::Timestamp;
use eden_test_harness::database::TestDatabase;
use std::time::Duration;
use tokio::time::timeout;
use uuid::Uuid;

use crate::{Ping, Probe, drain, enqueue, pool, runner};

#[tokio::test]
async fn test_enqueue_job() {
    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    // Unlike `test_enqueue_delayed_job`, we have to run this job as soon as possible.
    Ping.enqueue()
        .run_at(Timestamp::now())
        .execute(&mut conn)
        .await
        .expect("should enqueue a delayed job");

    let probe = Probe::new(pool(&db));
    let handle = runner(&probe)
        .register::<Ping>()
        // keep the 100 millisecond poll to run the job as soon as possible
        // and it should perform it within a second
        .poll_interval(Duration::from_millis(100))
        .start();

    let counts = handle.status().await.expect("should fetch job aggregates");
    assert_eq!(counts.scheduled, 0);

    if probe.recorded_jobs() == 1 {
        return;
    }

    // maybe it didn't, so wait for the job to run itself automatically
    assert_eq!(counts.pending, 1);
    timeout(Duration::from_secs(1), handle.wait_until_empty())
        .await
        .expect("delayed job should run before a second timeout")
        .unwrap();

    assert_eq!(probe.recorded_jobs(), 1);
}

#[tokio::test]
async fn test_enqueue_delayed_job() {
    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    // We target to run this around 500 milliseconds, so it feels
    // fast while running all test cases.
    //
    // TODO: Increase the duration to 1 second if all Eden system's test
    //       cases take more than 3 seconds to complete.
    Ping.enqueue()
        .run_at(Timestamp::now() + TimeDelta::milliseconds(500))
        .execute(&mut conn)
        .await
        .expect("should enqueue a delayed job");

    let probe = Probe::new(pool(&db));
    let handle = runner(&probe)
        .register::<Ping>()
        .poll_interval(Duration::from_millis(100))
        .start();

    let counts = handle.status().await.expect("should fetch job aggregates");
    assert_eq!(counts.scheduled, 1);
    assert_eq!(counts.pending, 0);
    assert_eq!(probe.recorded_jobs(), 0);

    timeout(Duration::from_secs(1), handle.wait_until_empty())
        .await
        .expect("delayed job should run before a second timeout")
        .unwrap();

    assert_eq!(probe.recorded_jobs(), 1);
}

#[tokio::test]
async fn test_enqueue_on_rollback() {
    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    let _ = conn
        .transaction::<(), diesel::result::Error, _>(async |conn| {
            enqueue(conn, &Ping).await;
            Err(diesel::result::Error::RollbackTransaction)
        })
        .await;

    let rows: i64 = background_jobs::table
        .count()
        .get_result(&mut conn)
        .await
        .unwrap();

    assert_eq!(rows, 0);
}

#[tokio::test]
async fn test_duplicated_operation_ids() {
    async fn once(conn: &mut AsyncPgConnection, operation_id: &str) -> Option<Uuid> {
        Ping.enqueue()
            .operation_id(operation_id)
            .execute(conn)
            .await
            .unwrap()
    }

    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    assert!(once(&mut conn, "user-42").await.is_some());
    assert!(once(&mut conn, "user-42").await.is_none());
    assert!(once(&mut conn, "user-43").await.is_some());

    let probe = Probe::new(pool(&db));
    let runner = runner(&probe).register::<Ping>();
    drain(runner).await;

    assert_eq!(probe.recorded_jobs(), 2);

    // This should not push a job with an existing operation ID.
    assert!(once(&mut conn, "user-42").await.is_none());
}
