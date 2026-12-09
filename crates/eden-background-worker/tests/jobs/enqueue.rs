use diesel::QueryDsl;
use diesel_async::AsyncConnection;

use super::*;

#[tokio::test]
async fn operation_ids_deduplicate_while_the_job_stays_in_the_table() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    async fn once(conn: &mut AsyncPgConnection, operation_id: &str) -> Option<Uuid> {
        Ping.enqueue()
            .operation_id(operation_id)
            .execute(conn)
            .await
            .unwrap()
    }

    assert!(once(&mut conn, "user-42").await.is_some());
    assert!(once(&mut conn, "user-42").await.is_none());
    assert!(once(&mut conn, "user-43").await.is_some());

    let probe = Probe::default();
    drain(runner(&probe, &db).register::<Ping>()).await;
    assert_eq!(probe.runs(), 2);

    // Completed jobs keep their row, so their operation IDs stay taken.
    assert!(once(&mut conn, "user-42").await.is_none());
}

#[tokio::test]
async fn enqueue_rolls_back_with_the_caller_transaction() {
    use diesel_async::RunQueryDsl;

    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let result = conn
        .transaction::<(), diesel::result::Error, _>(async |conn| {
            enqueue(conn, &Ping).await;
            Err(diesel::result::Error::RollbackTransaction)
        })
        .await;
    assert!(result.is_err());

    let rows: i64 = background_jobs::table
        .count()
        .get_result(&mut conn)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

#[tokio::test]
async fn waits_for_a_delayed_job() {
    let db = TestDatabase::new();
    let mut conn = db.connect_async().await;

    let run_at = Timestamp::from_secs(Timestamp::now().timestamp() + 2).unwrap();
    Ping.enqueue()
        .run_at(run_at)
        .execute(&mut conn)
        .await
        .unwrap();

    let probe = Probe::default();
    let handle = runner(&probe, &db).register::<Ping>().start();

    let counts = handle.status().await.unwrap();
    assert_eq!(counts.scheduled, 1);
    assert_eq!(counts.pending, 0);
    assert_eq!(probe.runs(), 0);

    timeout(TEST_TIMEOUT, handle.wait_until_empty())
        .await
        .expect("the delayed job should run before the test timeout")
        .unwrap();
    assert_eq!(probe.runs(), 1);
}
