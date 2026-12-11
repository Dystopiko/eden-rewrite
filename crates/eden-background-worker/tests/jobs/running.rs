use super::*;
use eden_model::background::NewBackgroundJob;
use serde_json::json;

#[tokio::test]
async fn runs_every_enqueued_job_and_marks_it_completed() {
    let db = TestDatabase::new();

    let mut conn = db.connect_async().await;
    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(enqueue(&mut conn, &Ping).await);
    }

    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<Ping>()).await;
    assert_eq!(probe.recorded_jobs(), 3);

    for id in ids {
        let job = find(&mut conn, id).await;
        assert_eq!(job.status, BackgroundJobStatus::Completed);
        assert_eq!(job.attempts, 1);
        assert_eq!(job.expected_finish_time, None);
    }
}

#[tokio::test]
async fn runs_higher_priority_jobs_first() {
    #[derive(Deserialize, Serialize)]
    struct Urgent;

    impl BackgroundJob for Urgent {
        const TYPE: &str = "urgent";
        const PRIORITY: i16 = 10;
        type Context = Arc<Probe>;

        async fn run(&self, context: Arc<Probe>) -> Result<(), ErasedReport> {
            context.record_named_job("urgent").await;
            Ok(())
        }
    }

    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    enqueue(&mut conn, &Ping).await;
    enqueue(&mut conn, &Urgent).await;

    let probe = Probe::new(pool(&db));
    drain(runner(&probe).register::<Ping>().register::<Urgent>()).await;

    assert_eq!(&*probe.executed_jobs().await, &["urgent", "ping"]);
}

#[tokio::test]
async fn test_unregistered_job_type() {
    let db = TestDatabase::new_async().await;
    let mut conn = db.connect_async().await;

    let payload = json!(42);
    let id = NewBackgroundJob::builder()
        .queue(Ping::QUEUE)
        .job_type("pong")
        .payload(&payload)
        .priority(0)
        .build()
        .execute(&mut conn)
        .await
        .expect("should insert a background job")
        .expect("should return back a job ID");

    let probe = Probe::new(pool(&db));
    drain(runner(&probe)).await;
    assert_eq!(probe.recorded_jobs(), 0);

    let job = find(&mut conn, id).await;
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
}

#[tokio::test]
async fn test_filtered_queues_for_worker() {
    #[derive(Deserialize, Serialize)]
    struct OtherPing;

    impl BackgroundJob for OtherPing {
        const TYPE: &str = "ping";
        const QUEUE: &str = "other";
        type Context = Arc<Probe>;

        async fn run(&self, context: Arc<Probe>) -> Result<(), ErasedReport> {
            context.record_named_job("other.ping").await;
            Ok(())
        }
    }

    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let default_ping = enqueue(&mut conn, &Ping).await;
    enqueue(&mut conn, &OtherPing).await;

    let probe = Probe::new(pool(&db));
    let runner = runner(&probe)
        .register::<Ping>()
        .register::<OtherPing>()
        .queues(["other"]);

    drain(runner).await;
    assert_eq!(&*probe.executed_jobs().await, &["other.ping"]);

    let job = find(&mut conn, default_ping).await;
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
}

#[tokio::test]
#[should_panic(expected = "job queue \"missing\" has no registered job types")]
async fn test_selecting_queue_without_related_jobs() {
    let db = TestDatabase::new();
    let probe = Probe::new(pool(&db));
    _ = runner(&probe)
        .register::<Ping>()
        .queues(["missing"])
        .start();
}
