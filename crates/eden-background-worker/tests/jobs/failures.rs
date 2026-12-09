use eden_model::background::NewBackgroundJob;
use serde_json::json;
use tokio::time::sleep;

use super::*;

#[derive(Deserialize, Serialize)]
struct FailsOnce;

impl BackgroundJob for FailsOnce {
    const TYPE: &str = "fails_once";
    const RETRY_DELAY: Duration = Duration::ZERO;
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
    let mut conn = db.connect_async().await;
    let id = enqueue(&mut conn, &FailsOnce).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<FailsOnce>()).await;
    assert_eq!(probe.runs(), 2);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.attempts, 2);
    assert_eq!(job.last_error, None);
}

#[derive(Deserialize, Serialize)]
struct AlwaysFails;

impl BackgroundJob for AlwaysFails {
    const TYPE: &str = "always_fails";
    const MAX_RETRIES: Option<u16> = Some(2);
    const RETRY_DELAY: Duration = Duration::ZERO;
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Err(Boom.into())
    }
}

#[tokio::test]
async fn keeps_a_job_that_exhausted_its_retries_as_failed() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let id = enqueue(&mut conn, &AlwaysFails).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<AlwaysFails>()).await;
    assert_eq!(probe.runs(), 3);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.attempts, 3);
    assert!(job.last_error.unwrap().contains("job failed on purpose"));
}

#[tokio::test]
async fn fails_invalid_payloads_without_running_them() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let payload = json!(42);
    let id = NewBackgroundJob::builder()
        .queue(Ping::QUEUE)
        .job_type(Ping::TYPE)
        .payload(&payload)
        .priority(0)
        .build()
        .execute(&mut conn)
        .await
        .unwrap()
        .unwrap();

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().starts_with("invalid payload"));
}

#[derive(Deserialize, Serialize)]
struct Panics;

impl BackgroundJob for Panics {
    const TYPE: &str = "panics";
    const MAX_RETRIES: Option<u16> = Some(0);
    type Context = Probe;

    async fn run(&self, _context: Probe) -> Result<(), ErasedReport> {
        panic!("kaboom");
    }
}

#[tokio::test]
async fn keeps_working_after_a_job_panics() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let panicking = enqueue(&mut conn, &Panics).await;
    enqueue(&mut conn, &Ping).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Panics>().register::<Ping>()).await;
    assert_eq!(probe.order(), ["ping"]);

    let job = find(&mut conn, panicking).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().contains("background job panicked"));
}

#[derive(Deserialize, Serialize)]
struct Sleepy;

impl BackgroundJob for Sleepy {
    const TYPE: &str = "sleepy";
    const TIMEOUT: Duration = Duration::from_millis(50);
    const MAX_RETRIES: Option<u16> = Some(0);
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        sleep(Duration::from_secs(10)).await;
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn gives_up_on_jobs_that_exceed_their_timeout() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let id = enqueue(&mut conn, &Sleepy).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Sleepy>()).await;
    assert_eq!(probe.runs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert!(job.last_error.unwrap().contains("background job timed out"));
}

#[tokio::test]
async fn recovers_a_job_abandoned_by_a_crashed_worker() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let id = enqueue(&mut conn, &Ping).await;
    abandon(&mut conn, id, 1).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 1);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.attempts, 2);
}

#[derive(Deserialize, Serialize)]
struct Fragile;

impl BackgroundJob for Fragile {
    const TYPE: &str = "fragile";
    const MAX_RETRIES: Option<u16> = Some(1);
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record();
        Ok(())
    }
}

#[tokio::test]
async fn fails_a_job_that_keeps_crashing_its_workers() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let id = enqueue(&mut conn, &Fragile).await;

    // Two claims that never recorded a result use up the first attempt and its one retry.
    abandon(&mut conn, id, 2).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Fragile>()).await;
    assert_eq!(probe.runs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(
        job.last_error.as_deref(),
        Some("exceeded its retries after abandoned attempts")
    );
}
