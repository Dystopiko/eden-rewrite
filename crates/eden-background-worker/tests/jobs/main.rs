//! Integration tests that run jobs through a real PostgreSQL database.
//!
//! Every test owns an isolated schema from `eden-test-harness`, so tests never see each other's
//! jobs. Run them with `cargo xtask test eden-background-worker`.

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::{
    AsyncPgConnection,
    pooled_connection::{AsyncDieselConnectionManager, deadpool::Pool},
};
use eden_background_worker::{BackgroundJob, CanEnqueue, Runner};
use eden_database::{PgPool, enums::BackgroundJobStatus, schema::background_jobs};
use eden_model::{Timestamp, background::BackgroundJob as JobRow};
use eden_test_harness::database::TestDatabase;
use erased_report::ErasedReport;
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use thiserror::Error;
use tokio::time::timeout;
use uuid::Uuid;

mod enqueue;
mod failures;
mod running;

const TEST_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Shared context that lets a test see which jobs ran, in what order, and how many at once.
#[derive(Clone, Default)]
struct Probe {
    runs: Arc<AtomicUsize>,
    order: Arc<Mutex<Vec<&'static str>>>,
    in_flight: Arc<AtomicUsize>,
    peak_in_flight: Arc<AtomicUsize>,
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

#[derive(Debug, Error)]
#[error("job failed on purpose")]
struct Boom;

#[derive(Deserialize, Serialize)]
struct Ping;

impl BackgroundJob for Ping {
    const TYPE: &str = "ping";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("ping");
        Ok(())
    }
}

fn pool(db: &TestDatabase) -> PgPool {
    let manager = AsyncDieselConnectionManager::<AsyncPgConnection>::new(db.url());
    Pool::builder(manager)
        .max_size(8)
        .build()
        .expect("the test database pool should build")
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

async fn enqueue<J: BackgroundJob>(conn: &mut AsyncPgConnection, job: &J) -> Uuid {
    job.enqueue()
        .execute(conn)
        .await
        .unwrap()
        .expect("the job should be inserted")
}

async fn find(conn: &mut AsyncPgConnection, id: Uuid) -> JobRow {
    JobRow::find(conn, id)
        .await
        .unwrap()
        .expect("the job should still be in the table")
}

/// Pretends that a worker claimed the job `attempts` times and then died while running it.
async fn abandon(conn: &mut AsyncPgConnection, id: Uuid, attempts: i32) {
    use diesel_async::RunQueryDsl;

    let expired = Timestamp::from_secs(Timestamp::now().timestamp() - 1).unwrap();

    diesel::update(background_jobs::table.filter(background_jobs::id.eq(id)))
        .set((
            background_jobs::status.eq(BackgroundJobStatus::Running),
            background_jobs::attempts.eq(attempts),
            background_jobs::expected_finish_time.eq(Some(expired)),
        ))
        .execute(conn)
        .await
        .unwrap();
}
