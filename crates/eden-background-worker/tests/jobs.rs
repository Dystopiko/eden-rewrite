//! Integration tests that run jobs through a real PostgreSQL database.
//!
//! Every test owns an isolated schema from `eden-test-harness`, so tests never see each other's
//! jobs. Run them with `cargo xtask test eden-background-worker`.

use diesel::prelude::*;
use diesel::r2d2::{ConnectionManager, Pool};
use diesel::sql_query;
use eden_background_worker::{BackgroundJob, Enqueue, PgPool, Runner, enqueue};
use eden_database::background_job::{self, BackgroundJob as JobRow, NewBackgroundJob};
use eden_database::enums::BackgroundJobStatus;
use eden_database::schema::background_jobs;
use eden_test_harness::database::TestDatabase;
use erased_report::ErasedReport;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use thiserror::Error;
use tokio::time::{sleep, timeout};
use uuid::Uuid;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Debug, Error)]
#[error("job failed on purpose")]
struct Boom;

#[derive(Clone, Default)]
struct Probe {
    runs: Arc<AtomicUsize>,
    order: Arc<Mutex<Vec<&'static str>>>,
}

impl Probe {
    /// Records one execution and returns how many ran before it.
    fn record(&self) -> usize {
        self.runs.fetch_add(1, Ordering::SeqCst)
    }

    fn record_named(&self, name: &'static str) {
        self.order.lock().unwrap().push(name);
        self.record();
    }

    fn runs(&self) -> usize {
        self.runs.load(Ordering::SeqCst)
    }

    fn order(&self) -> Vec<&'static str> {
        self.order.lock().unwrap().clone()
    }
}

fn pool(db: &TestDatabase) -> PgPool {
    Pool::builder()
        .max_size(8)
        .build(ConnectionManager::<PgConnection>::new(db.url()))
        .expect("the test database should accept connections")
}

fn runner(probe: &Probe, db: &TestDatabase) -> Runner<Probe> {
    Runner::new(probe.clone(), pool(db)).poll_interval(POLL_INTERVAL)
}

async fn drain(runner: Runner<Probe>) {
    timeout(TEST_TIMEOUT, runner.run_until_empty())
        .await
        .expect("the queue should empty before the test timeout")
        .expect("the runner should finish cleanly");
}

fn only_row(conn: &mut PgConnection) -> JobRow {
    background_jobs::table
        .first(conn)
        .expect("the job table should contain exactly one row")
}

/// Pretends that a worker claimed the job and then died, leaving an expired lease behind.
fn abandon(conn: &mut PgConnection, id: Uuid, attempts: i32) {
    sql_query(format!(
        "UPDATE background_jobs
        SET attempts = {attempts}, locked_until = now() - interval '1 second'
        WHERE id = '{id}'"
    ))
    .execute(conn)
    .unwrap();
}

#[derive(Deserialize, Serialize)]
struct Ping;

impl BackgroundJob for Ping {
    const TYPE: &str = "ping";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn runs_every_enqueued_job_and_deletes_it() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    for _ in 0..3 {
        enqueue(&mut conn, &Ping).unwrap();
    }

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;

    assert_eq!(probe.runs(), 3);
    let keys = ["default.ping".to_string()];
    assert_eq!(
        background_job::counts(&mut conn, &keys).unwrap(),
        Default::default()
    );
}

#[derive(Deserialize, Serialize)]
struct Burst;

impl BackgroundJob for Burst {
    const TYPE: &str = "burst";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        sleep(Duration::from_millis(10)).await;
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spreads_jobs_across_workers() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    for _ in 0..20 {
        enqueue(&mut conn, &Burst).unwrap();
    }

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Burst>().workers(4)).await;

    assert_eq!(probe.runs(), 20);
}

#[derive(Deserialize, Serialize)]
struct Welcome;

impl BackgroundJob for Welcome {
    const TYPE: &str = "welcome";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn operation_ids_deduplicate_until_the_job_is_deleted() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let once = |conn: &mut PgConnection, id: &str| {
        Enqueue::new(&Welcome)
            .operation_id(id)
            .execute(conn)
            .unwrap()
    };

    assert!(once(&mut conn, "user-42").is_some());
    assert!(once(&mut conn, "user-42").is_none());
    assert!(once(&mut conn, "user-43").is_some());

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Welcome>()).await;
    assert_eq!(probe.runs(), 2);

    // The finished jobs were deleted, so their operation IDs are free again.
    assert!(once(&mut conn, "user-42").is_some());
}

#[tokio::test]
async fn enqueue_rolls_back_with_the_caller_transaction() {
    use diesel::Connection;

    let db = TestDatabase::new();
    let mut conn = db.connect();

    let result = conn.transaction::<(), diesel::result::Error, _>(|conn| {
        enqueue(conn, &Ping).unwrap();
        Err(diesel::result::Error::RollbackTransaction)
    });
    assert!(result.is_err());

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 0);
}

#[derive(Deserialize, Serialize)]
struct FailsOnce;

impl BackgroundJob for FailsOnce {
    const TYPE: &str = "fails_once";
    const RETRY_DELAY: Duration = Duration::from_millis(20);
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        match context.record() {
            0 => Err(Boom.into()),
            _ => Ok(()),
        }
    }
}

#[tokio::test]
async fn retries_a_failed_job() {
    let db = TestDatabase::new();
    enqueue(&mut db.connect(), &FailsOnce).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<FailsOnce>()).await;

    assert_eq!(probe.runs(), 2);
}

#[derive(Deserialize, Serialize)]
struct AlwaysFails;

impl BackgroundJob for AlwaysFails {
    const TYPE: &str = "always_fails";
    const MAX_RETRIES: Option<u16> = Some(1);
    const RETRY_DELAY: Duration = Duration::from_millis(20);
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Err(Boom.into())
    }
}

#[tokio::test]
async fn keeps_a_job_that_exhausted_its_retries_as_failed() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &AlwaysFails).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<AlwaysFails>()).await;

    // The first attempt plus one retry.
    assert_eq!(probe.runs(), 2);

    let job = only_row(&mut conn);
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.attempts, 2);
    assert!(job.last_error.unwrap().contains("job failed on purpose"));
}

#[derive(Deserialize, Serialize)]
struct Typed {
    amount: u32,
}

impl BackgroundJob for Typed {
    const TYPE: &str = "typed";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn fails_invalid_payloads_without_running_them() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let payload = json!({ "amount": "not a number" });
    background_job::insert(
        &mut conn,
        &NewBackgroundJob {
            id: Uuid::new_v4(),
            queue: "default",
            job_type: "typed",
            payload: &payload,
            operation_id: None,
            priority: 0,
            delay: Duration::ZERO,
        },
    )
    .unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Typed>()).await;

    assert_eq!(probe.runs(), 0);
    let job = only_row(&mut conn);
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().contains("invalid payload"));
}

#[derive(Deserialize, Serialize)]
struct Unregistered;

impl BackgroundJob for Unregistered {
    const TYPE: &str = "unregistered";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn leaves_unregistered_job_types_pending() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &Unregistered).unwrap();
    enqueue(&mut conn, &Ping).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 1);

    let job = only_row(&mut conn);
    assert_eq!(job.job_type, "unregistered");
    assert_eq!(job.status, BackgroundJobStatus::Pending);
    assert_eq!(job.attempts, 0);

    // A runner that registered the type picks it up afterwards.
    drain(runner(&probe, &db).register::<Unregistered>()).await;
    assert_eq!(probe.runs(), 2);
}

#[derive(Deserialize, Serialize)]
struct Panics;

impl BackgroundJob for Panics {
    const TYPE: &str = "panics";
    const MAX_RETRIES: Option<u16> = Some(0);
    type Context = Probe;

    async fn run(&self, _: Probe) -> Result<(), ErasedReport> {
        panic!("job panicked on purpose");
    }
}

#[tokio::test]
async fn keeps_working_after_a_job_panics() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &Panics).unwrap();
    enqueue(&mut conn, &Ping).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Panics>().register::<Ping>()).await;

    assert_eq!(probe.runs(), 1);
    let keys = ["default.panics".to_string()];
    assert_eq!(background_job::counts(&mut conn, &keys).unwrap().failed, 1);
}

#[derive(Deserialize, Serialize)]
struct Hangs;

impl BackgroundJob for Hangs {
    const TYPE: &str = "hangs";
    const TIMEOUT: Duration = Duration::from_millis(50);
    const MAX_RETRIES: Option<u16> = Some(0);
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        sleep(Duration::from_secs(3600)).await;
        Ok(())
    }
}

#[tokio::test]
async fn gives_up_on_jobs_that_exceed_their_timeout() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &Hangs).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Hangs>()).await;

    assert_eq!(probe.runs(), 1);
    let job = only_row(&mut conn);
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().contains("timed out"));
}

#[derive(Deserialize, Serialize)]
struct Left;

impl BackgroundJob for Left {
    const TYPE: &str = "left";
    const QUEUE: &str = "left_queue";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
struct Right;

impl BackgroundJob for Right {
    const TYPE: &str = "right";
    const QUEUE: &str = "right_queue";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn leaves_jobs_of_unselected_queues_pending() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &Left).unwrap();
    enqueue(&mut conn, &Right).unwrap();

    let left = Probe::default();
    let selected = runner(&left, &db)
        .register::<Left>()
        .register::<Right>()
        .queues(["left_queue"]);
    drain(selected).await;
    assert_eq!(left.runs(), 1);
    assert_eq!(only_row(&mut conn).queue, "right_queue");

    let right = Probe::default();
    drain(runner(&right, &db).register::<Right>()).await;
    assert_eq!(right.runs(), 1);
}

#[tokio::test]
#[should_panic(expected = "job queue \"right_queue\" has no registered job types")]
async fn rejects_a_queue_without_registered_jobs() {
    let db = TestDatabase::new();
    let probe = Probe::default();

    _ = runner(&probe, &db)
        .register::<Left>()
        .queues(["right_queue"])
        .start();
}

#[derive(Deserialize, Serialize)]
struct Low;

impl BackgroundJob for Low {
    const TYPE: &str = "low";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("low");
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
struct High;

impl BackgroundJob for High {
    const TYPE: &str = "high";
    const PRIORITY: i16 = 5;
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("high");
        Ok(())
    }
}

#[tokio::test]
async fn runs_higher_priority_jobs_first() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    enqueue(&mut conn, &Low).unwrap();
    enqueue(&mut conn, &High).unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Low>().register::<High>()).await;

    assert_eq!(probe.order(), ["high", "low"]);
}

#[tokio::test]
async fn recovers_a_job_abandoned_by_a_crashed_worker() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let id = enqueue(&mut conn, &Ping).unwrap();
    abandon(&mut conn, id, 1);

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;

    assert_eq!(probe.runs(), 1);
    assert!(background_job::find(&mut conn, id).unwrap().is_none());
}

#[tokio::test]
async fn fails_a_job_that_keeps_crashing_its_workers() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    let id = enqueue(&mut conn, &AlwaysFails).unwrap();

    // AlwaysFails allows two attempts, and both were claimed without recording a result.
    abandon(&mut conn, id, 2);

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<AlwaysFails>()).await;

    assert_eq!(probe.runs(), 0);
    let job = only_row(&mut conn);
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().contains("abandoned attempts"));
}

#[derive(Deserialize, Serialize)]
struct Later;

impl BackgroundJob for Later {
    const TYPE: &str = "later";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn waits_for_a_delayed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect();
    Enqueue::new(&Later)
        .delay(Duration::from_secs(3600))
        .execute(&mut conn)
        .unwrap();

    let probe = Probe::default();
    let handle = runner(&probe, &db).register::<Later>().start();
    sleep(Duration::from_millis(200)).await;

    let status = handle.status().await.unwrap();
    assert_eq!((status.pending, status.scheduled), (0, 1));
    assert!(!status.is_empty());
    assert_eq!(probe.runs(), 0);

    handle.shutdown().await.unwrap();
}

#[tokio::test]
async fn reports_status_until_the_queue_is_empty() {
    let db = TestDatabase::new();
    enqueue(&mut db.connect(), &Ping).unwrap();

    let probe = Probe::default();
    let handle = runner(&probe, &db).register::<Ping>().start();

    timeout(TEST_TIMEOUT, async {
        while !handle.status().await.unwrap().is_empty() {
            sleep(POLL_INTERVAL).await;
        }
    })
    .await
    .expect("the queue should empty before the test timeout");

    assert_eq!(probe.runs(), 1);
    handle.shutdown().await.unwrap();
}
