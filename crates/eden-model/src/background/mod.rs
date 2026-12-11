#![expect(
    clippy::redundant_field_names,
    reason = "QueryableByName emitted redundant field names"
)]

use bon::Builder;
use diesel::{
    dsl::{count, now},
    prelude::*,
    sql_types::Timestamptz,
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use eden_database::functions::interval_secs;
use eden_database::schema::background_jobs;
use eden_database::{enums::BackgroundJobStatus, functions::coalesce};
use std::time::Duration;
use uuid::Uuid;

use crate::timestamp::Timestamp;

/// A row of the `background_jobs` table.
#[derive(Clone, Debug, PartialEq, Queryable, QueryableByName, Selectable)]
#[diesel(table_name = background_jobs)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub struct BackgroundJob {
    pub id: Uuid,
    pub queue: String,
    pub job_type: String,
    pub payload: serde_json::Value,

    /// Identifies the logical operation the job belongs to.
    ///
    /// It is null for jobs enqueued without one.
    pub operation_id: Option<String>,
    pub status: BackgroundJobStatus,
    pub priority: i16,

    /// Number of times a worker has claimed this job, including the current attempt.
    pub attempts: i32,

    /// When a background worker can claim the job.
    pub run_at: Timestamp,

    /// Error of the most recent failed attempt.
    pub last_error: Option<String>,

    /// Latest time by which a `job_type` must finish. If this time has passed and the Eden
    /// system has not responded to the job properly, the job is considered hung and must be
    /// queued again.
    pub expected_finish_time: Option<Timestamp>,

    pub created_at: Timestamp,
    pub updated_at: Option<Timestamp>,
}

/// Number of jobs in each state, counted over a queue's list of job types.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Queryable)]
pub struct QueueAggregates {
    /// Number of jobs a worker can claim now.
    pub pending: i64,

    /// Jobs waiting to run at their `run_at`, including delayed and backed-off jobs.
    pub scheduled: i64,

    /// Number of jobs running right now, including hung ones.
    pub running: i64,

    /// Jobs that were given up on and stay in the table for inspection.
    pub failed: i64,

    /// Number of jobs considered hung.
    pub hanged: i64,
}

impl BackgroundJob {
    /// Finds a job by its own `id` (or UUID).
    ///
    /// Returns [`None`], if it does not exist in the database.
    pub async fn find(conn: &mut AsyncPgConnection, id: Uuid) -> QueryResult<Option<Self>> {
        background_jobs::table
            .filter(background_jobs::id.eq(id))
            .select(BackgroundJob::as_returning())
            .get_result(conn)
            .await
            .optional()
    }

    /// Claims the next due or hung job whose `<queue>.<job_type>` key is in `keys`.
    ///
    /// A job is due when it is scheduled and its `run_at` has passed. A job is hung when it is
    /// running and its `expected_finish_time` has passed, and claiming it again recovers it from
    /// a worker that crashed or stalled. Both kinds are claimed in order of priority, then
    /// `run_at`, so a hung job keeps the place in line it had when it was first claimed.
    ///
    /// The claim marks the job running, increments `attempts`, and sets `expected_finish_time` to
    /// `timeout` from the database's current time. Rows locked by a concurrent claim are skipped,
    /// so two workers never claim the same job at once.
    pub async fn claim_next<S>(
        conn: &mut AsyncPgConnection,
        keys: &[S],
        timeout: Duration,
    ) -> QueryResult<Option<Self>>
    where
        S: AsRef<str>,
    {
        let expected_finish_time = compute_run_at_from_now!(timeout.as_secs_f64());
        let next_job = diesel::alias!(background_jobs as next_job);

        let is_due = next_job
            .field(background_jobs::status)
            .eq(BackgroundJobStatus::Scheduled)
            .and(next_job.field(background_jobs::run_at).le(now));

        let is_hung = next_job
            .field(background_jobs::status)
            .eq(BackgroundJobStatus::Running)
            .and(
                next_job
                    .field(background_jobs::expected_finish_time)
                    .assume_not_null()
                    .le(now),
            );

        let within_the_queue = next_job
            .field(background_jobs::queue)
            .concat(".")
            .concat(next_job.field(background_jobs::job_type))
            .eq_any(keys.iter().map(AsRef::as_ref));

        let next_id = next_job
            .select(next_job.field(background_jobs::id))
            .filter(is_due.or(is_hung))
            .filter(within_the_queue)
            .order((
                next_job.field(background_jobs::priority).desc(),
                next_job.field(background_jobs::run_at).asc(),
                next_job.field(background_jobs::created_at).asc(),
            ))
            .limit(1)
            .for_update()
            .skip_locked()
            .single_value();

        diesel::update(background_jobs::table)
            .filter(background_jobs::id.nullable().eq(next_id))
            .set((
                background_jobs::status.eq(BackgroundJobStatus::Running),
                background_jobs::attempts.eq(background_jobs::attempts + 1),
                background_jobs::expected_finish_time.eq(expected_finish_time.nullable()),
                background_jobs::updated_at.eq(now),
            ))
            .returning(BackgroundJob::as_returning())
            .get_result(conn)
            .await
            .optional()
    }

    /// Marks a job as completed by status.
    ///
    /// `attempts` must be the value [`BackgroundJob::claim_next`] returned with the job. A hung job
    /// can be claimed again while its first worker is still running it, and the attempt number
    /// keeps that first worker from completing the newer attempt.
    ///
    /// Returns `false` if the job is already marked completed, not running, past
    /// its expected finish time, claimed again since `attempts`, or does not exist.
    pub async fn complete(
        conn: &mut AsyncPgConnection,
        id: Uuid,
        attempts: i32,
    ) -> QueryResult<bool> {
        let condition = background_jobs::status
            .eq(BackgroundJobStatus::Running)
            .and(background_jobs::id.eq(id))
            .and(background_jobs::attempts.eq(attempts))
            .and(background_jobs::expected_finish_time.gt(now));

        diesel::update(background_jobs::table)
            .filter(condition)
            .set((
                background_jobs::status.eq(BackgroundJobStatus::Completed),
                background_jobs::expected_finish_time.eq(None::<Timestamp>),
                background_jobs::last_error.eq(None::<String>),
                background_jobs::updated_at.eq(now),
            ))
            .execute(conn)
            .await
            .map(|rows| rows == 1)
    }

    /// Schedules a running job to be attempted again after `delay`.
    ///
    /// `attempts` must be the value [`BackgroundJob::claim_next`] returned with the job, for the
    /// same reason as in [`BackgroundJob::complete`].
    ///
    /// Returns `false` if the job is not running, claimed again since `attempts`, or does not
    /// exist.
    pub async fn retry(
        conn: &mut AsyncPgConnection,
        id: Uuid,
        attempts: i32,
        delay: Duration,
        error: &str,
    ) -> QueryResult<bool> {
        let run_at = compute_run_at_from_now!(delay.as_secs_f64());
        let condition = background_jobs::status
            .eq(BackgroundJobStatus::Running)
            .and(background_jobs::id.eq(id))
            .and(background_jobs::attempts.eq(attempts));

        diesel::update(background_jobs::table)
            .filter(condition)
            .set((
                background_jobs::status.eq(BackgroundJobStatus::Scheduled),
                background_jobs::run_at.eq(run_at),
                background_jobs::expected_finish_time.eq(None::<Timestamp>),
                background_jobs::last_error.eq(error),
                background_jobs::updated_at.eq(now),
            ))
            .execute(conn)
            .await
            .map(|rows| rows == 1)
    }

    /// Marks a job as failed by status, so no worker can claim it again.
    ///
    /// `attempts` must be the value [`BackgroundJob::claim_next`] returned with the job, for the
    /// same reason as in [`BackgroundJob::complete`].
    ///
    /// Returns `false` if the job is not running, claimed again since `attempts`, or does not
    /// exist.
    pub async fn fail(
        conn: &mut AsyncPgConnection,
        id: Uuid,
        attempts: i32,
        error: &str,
    ) -> QueryResult<bool> {
        let condition = background_jobs::status
            .eq(BackgroundJobStatus::Running)
            .and(background_jobs::id.eq(id))
            .and(background_jobs::attempts.eq(attempts));

        diesel::update(background_jobs::table)
            .filter(condition)
            .set((
                background_jobs::status.eq(BackgroundJobStatus::Failed),
                background_jobs::expected_finish_time.eq(None::<Timestamp>),
                background_jobs::last_error.eq(error),
                background_jobs::updated_at.eq(now),
            ))
            .execute(conn)
            .await
            .map(|rows| rows == 1)
    }

    /// Counts the jobs in each state for the job types listed in `keys`.
    ///
    /// Each key has the form `<queue>.<job_type>`, the same form `queue_job_key` builds.
    /// Jobs whose queue and type match no key are left out of every count.
    pub async fn aggregates(
        conn: &mut AsyncPgConnection,
        keys: &[&str],
    ) -> QueryResult<QueueAggregates> {
        let is_pending = background_jobs::status
            .eq(BackgroundJobStatus::Scheduled)
            .and(background_jobs::run_at.le(now));

        let is_scheduled = background_jobs::status
            .eq(BackgroundJobStatus::Scheduled)
            .and(background_jobs::run_at.gt(now));

        let is_running = background_jobs::status.eq(BackgroundJobStatus::Running);
        let is_failed = background_jobs::status.eq(BackgroundJobStatus::Failed);
        let is_hanged = background_jobs::expected_finish_time
            .assume_not_null()
            .lt(now)
            .and(background_jobs::status.eq(BackgroundJobStatus::Running));

        background_jobs::table
            .filter(queue_job_key().eq_any(keys.iter().copied()))
            .select((
                count(background_jobs::id).aggregate_filter(is_pending),
                count(background_jobs::id).aggregate_filter(is_scheduled),
                count(background_jobs::id).aggregate_filter(is_running),
                count(background_jobs::id).aggregate_filter(is_failed),
                count(background_jobs::id).aggregate_filter(is_hanged),
            ))
            .get_result(conn)
            .await
    }
}

/// A job to [`insert`].
///
/// [`insert`]: NewBackgroundJob::execute
#[derive(Builder, Clone, Debug)]
pub struct NewBackgroundJob<'a> {
    #[builder(default = Uuid::new_v4())]
    pub id: Uuid,
    pub queue: &'a str,
    pub job_type: &'a str,
    pub payload: &'a serde_json::Value,

    /// When the job should run. It defaults to database's [`now`] if not set.
    pub run_at: Option<Timestamp>,

    /// It allows for identification of which logical operation was done for the job,
    /// so that a retry of the same operation will not enqueue the job again.
    ///
    /// Use a value that is stable if retries are expected to an operation, such as the ID of
    /// the record the job acts on (`"challenge-42"`) or a client's `Idempotency-Key`.
    ///
    /// Avoid using random values as each retry would generate a new one. Use `None` if running
    /// the job twice is harmless.
    ///
    /// The value is limited to 255 bytes by the `operation_id` column.
    pub operation_id: Option<&'a str>,

    /// Jobs with a higher priority are claimed first.
    pub priority: i16,
}

impl<'a> NewBackgroundJob<'a> {
    /// Inserts a job and returns its ID.
    ///
    /// Returns `None` without inserting if a job with the same queue, job type, and operation ID is
    /// still in the table, regardless of its status. This is how a retried request avoids enqueueing
    /// its job twice: the first attempt inserts the job, and each repeat gets `None`. If the first
    /// attempt's transaction rolled back, its job never existed, so the retry inserts it.
    ///
    /// `None` carries no information about the existing job. Use [`BackgroundJob::find`] with the
    /// original ID if you need to get its current state.
    pub async fn execute(&self, conn: &mut AsyncPgConnection) -> QueryResult<Option<Uuid>> {
        let run_at = coalesce(self.run_at, now);
        diesel::insert_into(background_jobs::table)
            .values((
                background_jobs::id.eq(self.id),
                background_jobs::queue.eq(self.queue),
                background_jobs::job_type.eq(self.job_type),
                background_jobs::payload.eq(self.payload),
                background_jobs::operation_id.eq(self.operation_id),
                background_jobs::priority.eq(self.priority),
                background_jobs::run_at.eq(run_at),
            ))
            .on_conflict((
                background_jobs::queue,
                background_jobs::job_type,
                background_jobs::operation_id,
            ))
            .do_nothing()
            .returning(background_jobs::id)
            .get_result::<Uuid>(conn)
            .await
            .optional()
    }
}

/// Computes a job's key in the form `<queue>.<job_type>` as an SQL expression.
///
/// Comparing the key with a list of keys lets [`BackgroundJob`] queries select specific job
/// types from specific queues, as [`BackgroundJob::aggregates`] does.
#[diesel::dsl::auto_type]
fn queue_job_key() -> _ {
    background_jobs::queue
        .concat(".")
        .concat(background_jobs::job_type)
}

macro_rules! compute_run_at_from_now {
    ($delay:expr) => {
        now.into_sql::<Timestamptz>() + interval_secs($delay)
    };
}
use compute_run_at_from_now;

#[cfg(test)]
mod tests;
