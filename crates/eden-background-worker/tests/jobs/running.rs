use tokio::time::sleep;

use super::*;

#[tokio::test]
async fn runs_every_enqueued_job_and_marks_it_completed() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let mut ids = Vec::new();
    for _ in 0..3 {
        ids.push(enqueue(&mut conn, &Ping).await);
    }

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 3);

    for id in ids {
        let job = find(&mut conn, id).await;
        assert_eq!(job.status, BackgroundJobStatus::Completed);
        assert_eq!(job.attempts, 1);
        assert_eq!(job.expected_finish_time, None);
    }
}

#[derive(Deserialize, Serialize)]
struct Burst;

impl BackgroundJob for Burst {
    const TYPE: &str = "burst";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        let in_flight = context.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        context
            .peak_in_flight
            .fetch_max(in_flight, Ordering::SeqCst);

        sleep(Duration::from_millis(50)).await;

        context.in_flight.fetch_sub(1, Ordering::SeqCst);
        context.record();
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spreads_jobs_across_workers() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    for _ in 0..8 {
        enqueue(&mut conn, &Burst).await;
    }

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Burst>().workers(4)).await;

    assert_eq!(probe.runs(), 8);
    assert!(probe.peak_in_flight.load(Ordering::SeqCst) > 1);
}

#[derive(Deserialize, Serialize)]
struct Urgent;

impl BackgroundJob for Urgent {
    const TYPE: &str = "urgent";
    const PRIORITY: i16 = 10;
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("urgent");
        Ok(())
    }
}

#[tokio::test]
async fn runs_higher_priority_jobs_first() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    enqueue(&mut conn, &Ping).await;
    enqueue(&mut conn, &Urgent).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>().register::<Urgent>()).await;

    assert_eq!(probe.order(), ["urgent", "ping"]);
}

#[derive(Deserialize, Serialize)]
struct Unregistered;

impl BackgroundJob for Unregistered {
    const TYPE: &str = "unregistered";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("unregistered");
        Ok(())
    }
}

#[tokio::test]
async fn leaves_unregistered_job_types_scheduled() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    enqueue(&mut conn, &Ping).await;
    let unregistered = enqueue(&mut conn, &Unregistered).await;

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;

    assert_eq!(probe.order(), ["ping"]);
    let job = find(&mut conn, unregistered).await;
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
    assert_eq!(job.attempts, 0);
}

#[derive(Deserialize, Serialize)]
struct OtherPing;

impl BackgroundJob for OtherPing {
    const TYPE: &str = "ping";
    const QUEUE: &str = "other";
    type Context = Probe;

    async fn run(&self, context: Probe) -> Result<(), ErasedReport> {
        context.record_named("other.ping");
        Ok(())
    }
}

#[tokio::test]
async fn leaves_jobs_of_unselected_queues_scheduled() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;
    let default_ping = enqueue(&mut conn, &Ping).await;
    enqueue(&mut conn, &OtherPing).await;

    let probe = Probe::default();
    let runner = runner(&probe, &db)
        .register::<Ping>()
        .register::<OtherPing>()
        .queues(["other"]);
    drain(runner).await;

    assert_eq!(probe.order(), ["other.ping"]);
    let job = find(&mut conn, default_ping).await;
    assert_eq!(job.status, BackgroundJobStatus::Scheduled);
}

#[tokio::test]
#[should_panic(expected = "job queue \"missing\" has no registered job types")]
async fn rejects_a_queue_without_registered_jobs() {
    let db = TestDatabase::new();
    let probe = Probe::default();

    _ = runner(&probe, &db)
        .register::<Ping>()
        .queues(["missing"])
        .start();
}
