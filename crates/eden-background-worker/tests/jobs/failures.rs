use eden_background_worker::BackgroundJob;
use eden_database::enums::BackgroundJobStatus;
use eden_model::background::NewBackgroundJob;
use eden_test_harness::database::TestDatabase;
use erased_report::ErasedReport;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{sync::Arc, time::Duration};

use crate::{IntendedError, Ping, Probe, abandon, drain, enqueue, find, pool, runner};

#[tokio::test]
async fn test_retry_failed_job() {
    #[derive(Deserialize, Serialize)]
    struct FailOnce;

    impl BackgroundJob for FailOnce {
        const TYPE: &'static str = "fails_once";
        const RETRY_DELAY: Duration = Duration::ZERO;

        type Context = Arc<Probe>;

        async fn run(&self, ctx: Arc<Probe>) -> Result<(), ErasedReport> {
            // TODO: find ways to reliably know whether it fails before.
            ctx.record_job();
            match ctx.recorded_jobs() {
                1 => Err(IntendedError.into()),
                _ => Ok(()),
            }
        }
    }

    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    let id = enqueue(&mut conn, &FailOnce).await;
    let probe = Probe::new(pool(&db));

    drain(runner(&probe).register::<FailOnce>()).await;
    assert_eq!(probe.recorded_jobs(), 2);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.attempts, 2);
    assert_eq!(job.last_error, None);
}

#[tokio::test]
async fn test_persistent_failing_job() {
    #[derive(Deserialize, Serialize)]
    struct AlwaysFail;

    impl BackgroundJob for AlwaysFail {
        const TYPE: &'static str = "always_fail";
        const RETRY_DELAY: Duration = Duration::ZERO;
        const MAX_RETRIES: Option<u16> = Some(2);

        type Context = Arc<Probe>;

        async fn run(&self, ctx: Arc<Probe>) -> Result<(), ErasedReport> {
            ctx.record_job();
            Err(IntendedError.into())
        }
    }

    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    let id = enqueue(&mut conn, &AlwaysFail).await;
    let probe = Probe::new(pool(&db));

    drain(runner(&probe).register::<AlwaysFail>()).await;
    assert_eq!(probe.recorded_jobs(), 3);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);
    assert_eq!(job.attempts, 3);
    assert!(job.last_error.is_some());
}

#[tokio::test]
async fn test_invalid_job_payload() {
    let db = TestDatabase::new_async().await;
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
        .expect("should insert a background job")
        .expect("should return back a job ID");

    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<Ping>()).await;
    assert_eq!(probe.recorded_jobs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);

    let last_error = job
        .last_error
        .expect("should provide back an error that caused the job to fail");

    assert!(last_error.starts_with("invalid payload"));
}

#[tokio::test]
async fn test_panicking_job() {
    #[derive(Deserialize, Serialize)]
    struct AlwaysPanic;

    impl BackgroundJob for AlwaysPanic {
        const TYPE: &'static str = "always_panic";
        const MAX_RETRIES: Option<u16> = Some(0);

        type Context = Arc<Probe>;

        async fn run(&self, _ctx: Arc<Probe>) -> Result<(), ErasedReport> {
            panic!("oh no!")
        }
    }

    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    let id = enqueue(&mut conn, &AlwaysPanic).await;
    let probe = Probe::new(pool(&db));

    // this should not crash the test case
    drain(runner(&probe).register::<AlwaysPanic>()).await;

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);

    let last_error = job
        .last_error
        .expect("should provide back an error that caused the job to fail");

    assert!(last_error.contains("panicked"));
}

#[tokio::test]
async fn test_abandoned_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let id = enqueue(&mut conn, &Ping).await;
    abandon(&mut conn, id, 1).await;

    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<Ping>()).await;
    assert_eq!(probe.recorded_jobs(), 1);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Completed);
    assert_eq!(job.attempts, 2);
}

#[tokio::test]
async fn test_slow_job() {
    #[derive(Deserialize, Serialize)]
    struct VerySlowJob;

    impl BackgroundJob for VerySlowJob {
        const TYPE: &str = "very_slow_job";
        const TIMEOUT: Duration = Duration::from_millis(50);
        const MAX_RETRIES: Option<u16> = Some(0);

        type Context = Arc<Probe>;

        async fn run(&self, context: Arc<Probe>) -> Result<(), ErasedReport> {
            tokio::time::sleep(Duration::from_secs(10)).await;
            context.record_job();
            Ok(())
        }
    }

    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let id = enqueue(&mut conn, &VerySlowJob).await;
    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<VerySlowJob>()).await;
    assert_eq!(probe.recorded_jobs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);

    let last_error = job
        .last_error
        .expect("should provide back an error that caused the job to fail");

    assert!(last_error.contains("timed out"));
}

#[tokio::test]
async fn test_worker_persistently_crashes() {
    #[derive(Deserialize, Serialize)]
    struct NoOpJob;

    impl BackgroundJob for NoOpJob {
        const TYPE: &str = "noop_job";
        const MAX_RETRIES: Option<u16> = Some(1);

        type Context = Arc<Probe>;

        async fn run(&self, context: Arc<Probe>) -> Result<(), ErasedReport> {
            context.record_job();
            Ok(())
        }
    }

    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    // Two claims that never recorded a result use up the first
    // attempt and its one retry.
    let id = enqueue(&mut conn, &NoOpJob).await;
    abandon(&mut conn, id, 2).await;

    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<NoOpJob>()).await;
    assert_eq!(probe.recorded_jobs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Failed);

    let last_error = job
        .last_error
        .expect("should provide back an error that caused the job to fail");

    assert!(last_error.contains("after abandoned attempts"));
}
