//! Queries for the `background_jobs` table, which backs `eden-background-worker`.
//!
//! A worker claims a job by taking a lease on it (`locked_until`) and incrementing `attempts`.
//! [`complete`], [`retry`], and [`fail`] only touch a row whose `attempts` still equals the value
//! returned by [`claim_next`]. When the lease expires and another worker claims the job, the
//! earlier worker's result is dropped instead of overwriting the newer attempt.
//!
//! Every timestamp comes from the database clock (`now()`), so clock drift between workers does not
//! affect scheduling. [`insert`] takes a plain connection, so it can run inside the caller's
//! transaction and the job commits or rolls back together with the change that caused it.

#![expect(
    clippy::redundant_field_names,
    reason = "QueryableByName emitted redundant field names"
)]

use std::time::Duration;

use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel::sql_types::{
    Array, BigInt, Double, Int2, Int4, Jsonb, Nullable, Text, Uuid as SqlUuid,
};
use diesel::{PgConnection, QueryResult, sql_query};
use uuid::Uuid;

use crate::enums::BackgroundJobStatus;
use crate::schema::background_jobs;

/// A row of the `background_jobs` table.
#[derive(Clone, Debug, PartialEq, Queryable, QueryableByName, Selectable)]
#[diesel(table_name = background_jobs)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub struct BackgroundJob {
    pub id: Uuid,
    pub queue: String,
    pub job_type: String,
    pub payload: serde_json::Value,

    /// Identifies the logical operation the job belongs to, as given to [`insert`].
    ///
    /// It is null for jobs enqueued without one.
    pub operation_id: Option<String>,
    pub status: BackgroundJobStatus,
    pub priority: i16,

    /// Number of times a worker has claimed this job, including the current attempt.
    pub attempts: i32,

    /// Earliest time a worker may claim the job.
    pub run_at: DateTime<Utc>,

    /// End of the current worker's lease. It is null when no worker holds the job.
    pub locked_until: Option<DateTime<Utc>>,

    /// Error of the most recent failed attempt.
    pub last_error: Option<String>,

    pub created_at: DateTime<Utc>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// A job to insert with [`insert`].
#[derive(Clone, Debug)]
pub struct NewBackgroundJob<'a> {
    pub id: Uuid,
    pub queue: &'a str,
    pub job_type: &'a str,
    pub payload: &'a serde_json::Value,

    /// Identifies the logical operation behind this job, so a retry of that operation does not
    /// enqueue the job again.
    ///
    /// Use a value that is stable across retries and unique to the operation, such as the ID of
    /// the record the job acts on (`"challenge-42"`) or a client's `Idempotency-Key`. A random
    /// value defeats the purpose, because each retry would generate a new one. Use `None` when
    /// running the job twice is harmless.
    ///
    /// The value is limited to 255 bytes by the `operation_id` column. [`insert`] describes how
    /// the ID deduplicates and where that stops.
    pub operation_id: Option<&'a str>,

    /// Jobs with a higher priority are claimed first.
    pub priority: i16,

    /// How long after the database's current time the job becomes claimable.
    pub delay: Duration,
}

/// Number of jobs in each state for a set of job types, as of one query.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, QueryableByName)]
pub struct JobCounts {
    /// Jobs a worker can claim now, including jobs whose lease expired.
    #[diesel(sql_type = BigInt)]
    pub pending: i64,

    /// Jobs waiting for their `run_at`, such as delayed jobs and jobs in retry backoff.
    #[diesel(sql_type = BigInt)]
    pub scheduled: i64,

    /// Jobs held under an unexpired lease.
    #[diesel(sql_type = BigInt)]
    pub running: i64,

    /// Jobs that gave up and stay in the table for inspection.
    #[diesel(sql_type = BigInt)]
    pub failed: i64,
}

#[derive(QueryableByName)]
struct InsertedId {
    #[diesel(sql_type = SqlUuid)]
    id: Uuid,
}

/// Inserts a job and returns its ID.
///
/// Returns `None` without inserting when a job with the same queue, job type, and operation ID is
/// still in the table, whatever its status. This is how a retried request avoids enqueueing its
/// job twice: the first attempt inserts the job, and each repeat gets `None`. If the first
/// attempt's transaction rolled back, its job never existed, so the retry inserts it.
///
/// The deduplication is a unique constraint on `(queue, job_type, operation_id)`, so it also holds
/// between concurrent callers. It has these limits:
///
/// - Jobs without an operation ID never conflict, because null values are distinct in a unique
///   constraint.
/// - A job is deleted when it succeeds, so its operation ID can be used again afterwards. A failed
///   job stays in the table and keeps its operation ID reserved.
/// - The payload is not compared. A repeat with different data is dropped, and the stored job
///   keeps its original payload.
/// - It does not stop a job from running twice. Delivery is at least once, so jobs still have to
///   be idempotent.
///
/// `None` carries no information about the existing job. Use [`find`] with the original ID if you
/// need its state.
pub fn insert(conn: &mut PgConnection, job: &NewBackgroundJob<'_>) -> QueryResult<Option<Uuid>> {
    sql_query(
        "INSERT INTO background_jobs (id, queue, job_type, payload, operation_id, priority, run_at)
        VALUES ($1, $2, $3, $4, $5, $6, now() + make_interval(secs => $7))
        ON CONFLICT (queue, job_type, operation_id) DO NOTHING
        RETURNING id",
    )
    .bind::<SqlUuid, _>(job.id)
    .bind::<Text, _>(job.queue)
    .bind::<Text, _>(job.job_type)
    .bind::<Jsonb, _>(job.payload)
    .bind::<Nullable<Text>, _>(job.operation_id)
    .bind::<Int2, _>(job.priority)
    .bind::<Double, _>(job.delay.as_secs_f64())
    .get_result::<InsertedId>(conn)
    .optional()
    .map(|row| row.map(|row| row.id))
}

/// Claims the next due job whose `"<queue>.<job_type>"` key is in `keys`.
///
/// The claim increments `attempts` and holds the job for `lease`. Jobs run in order of priority,
/// then `run_at`. A job whose lease expired is claimable again, which is how jobs abandoned by a
/// crashed worker get recovered. Rows locked by a concurrent claim are skipped, so two workers
/// never receive the same job.
pub fn claim_next(
    conn: &mut PgConnection,
    keys: &[String],
    lease: Duration,
) -> QueryResult<Option<BackgroundJob>> {
    sql_query(
        "UPDATE background_jobs AS job
        SET attempts = job.attempts + 1,
            locked_until = now() + make_interval(secs => $2),
            updated_at = now()
        WHERE job.id = (
            SELECT id FROM background_jobs
            WHERE status = 'pending'
              AND run_at <= now()
              AND (locked_until IS NULL OR locked_until <= now())
              AND (queue || '.' || job_type) = ANY($1)
            ORDER BY priority DESC, run_at, created_at
            FOR UPDATE SKIP LOCKED
            LIMIT 1
        )
        RETURNING job.*",
    )
    .bind::<Array<Text>, _>(keys)
    .bind::<Double, _>(lease.as_secs_f64())
    .get_result(conn)
    .optional()
}

/// Deletes a job that succeeded.
///
/// Returns `false` when the job was not deleted because another worker has claimed it since
/// `attempts` was read, or it no longer exists.
pub fn complete(conn: &mut PgConnection, id: Uuid, attempts: i32) -> QueryResult<bool> {
    sql_query("DELETE FROM background_jobs WHERE id = $1 AND attempts = $2")
        .bind::<SqlUuid, _>(id)
        .bind::<Int4, _>(attempts)
        .execute(conn)
        .map(|rows| rows == 1)
}

/// Releases a failed attempt and schedules the next one `delay` from the database's current time.
///
/// Returns `false` when the job was not updated, as described in [`complete`].
pub fn retry(
    conn: &mut PgConnection,
    id: Uuid,
    attempts: i32,
    delay: Duration,
    error: &str,
) -> QueryResult<bool> {
    sql_query(
        "UPDATE background_jobs
        SET run_at = now() + make_interval(secs => $3),
            locked_until = NULL,
            last_error = $4,
            updated_at = now()
        WHERE id = $1 AND attempts = $2",
    )
    .bind::<SqlUuid, _>(id)
    .bind::<Int4, _>(attempts)
    .bind::<Double, _>(delay.as_secs_f64())
    .bind::<Text, _>(error)
    .execute(conn)
    .map(|rows| rows == 1)
}

/// Marks a job as failed so no worker claims it again.
///
/// Returns `false` when the job was not updated, as described in [`complete`].
pub fn fail(conn: &mut PgConnection, id: Uuid, attempts: i32, error: &str) -> QueryResult<bool> {
    sql_query(
        "UPDATE background_jobs
        SET status = 'failed',
            locked_until = NULL,
            last_error = $3,
            updated_at = now()
        WHERE id = $1 AND attempts = $2",
    )
    .bind::<SqlUuid, _>(id)
    .bind::<Int4, _>(attempts)
    .bind::<Text, _>(error)
    .execute(conn)
    .map(|rows| rows == 1)
}

/// Counts the jobs of the `"<queue>.<job_type>"` keys in `keys` by state.
pub fn counts(conn: &mut PgConnection, keys: &[String]) -> QueryResult<JobCounts> {
    sql_query(
        "SELECT
            count(*) FILTER (WHERE status = 'pending' AND run_at <= now()
                AND (locked_until IS NULL OR locked_until <= now())) AS pending,
            count(*) FILTER (WHERE status = 'pending' AND run_at > now()
                AND (locked_until IS NULL OR locked_until <= now())) AS scheduled,
            count(*) FILTER (WHERE status = 'pending' AND locked_until > now()) AS running,
            count(*) FILTER (WHERE status = 'failed') AS failed
        FROM background_jobs
        WHERE (queue || '.' || job_type) = ANY($1)",
    )
    .bind::<Array<Text>, _>(keys)
    .get_result(conn)
}

/// Finds a job by ID.
pub fn find(conn: &mut PgConnection, id: Uuid) -> QueryResult<Option<BackgroundJob>> {
    background_jobs::table.find(id).first(conn).optional()
}

#[cfg(test)]
mod tests;
