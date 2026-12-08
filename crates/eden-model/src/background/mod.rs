// #![expect(
//     clippy::redundant_field_names,
//     reason = "QueryableByName emitted redundant field names"
// )]

// use bon::Builder;
// use diesel::dsl::{count, now};
// use diesel::prelude::*;
// use diesel::sql_types::Timestamptz;
// use diesel::{PgConnection, QueryResult};
// use eden_database::enums::BackgroundJobStatus;
// use eden_database::functions::interval_secs;
// use eden_database::schema::background_jobs;
// use std::time::Duration;
// use uuid::Uuid;

// use crate::timestamp::Timestamp;

// /// A row of the `background_jobs` table.
// #[derive(Clone, Debug, PartialEq, Queryable, QueryableByName, Selectable)]
// #[diesel(table_name = background_jobs)]
// #[diesel(check_for_backend(diesel::pg::Pg))]
// pub struct BackgroundJob {
//     pub id: Uuid,
//     pub queue: String,
//     pub job_type: String,
//     pub payload: serde_json::Value,

//     /// Identifies the logical operation the job belongs to, as given to [`insert`].
//     ///
//     /// It is null for jobs enqueued without one.
//     pub operation_id: Option<String>,
//     pub status: BackgroundJobStatus,
//     pub priority: i16,

//     /// Number of times a worker has claimed this job, including the current attempt.
//     pub attempts: i32,

//     /// Earliest time a worker may claim the job.
//     pub run_at: Timestamp,

//     /// End of the current worker's lease. It is null when no worker holds the job.
//     pub locked_until: Option<Timestamp>,

//     /// Error of the most recent failed attempt.
//     pub last_error: Option<String>,

//     pub created_at: Timestamp,
//     pub updated_at: Option<Timestamp>,
// }

// impl BackgroundJob {
//     /// Counts the jobs of the `"<queue>.<job_type>"` keys in `keys` by state.
//     pub fn counts(conn: &mut PgConnection, keys: &[&str]) -> QueryResult<JobCounts> {
//         let is_pending = background_jobs::status.eq(BackgroundJobStatus::Pending);
//         let is_due = background_jobs::run_at.le(now);
//         let is_scheduled = background_jobs::run_at.gt(now);

//         // `aggregate_filter` only accepts a non-nullable boolean. A null comparison filters the
//         // row out, which is what the `FILTER` clause does with it anyway.
//         let is_unlocked = background_jobs::locked_until
//             .is_null()
//             .or(background_jobs::locked_until.le(now))
//             .assume_not_null();

//         let is_locked = background_jobs::locked_until.gt(now).assume_not_null();
//         background_jobs::table
//             .filter(job_key().eq_any(keys.iter().copied()))
//             .select((
//                 count(background_jobs::id)
//                     .aggregate_filter(is_pending.clone().and(is_due).and(is_unlocked)),
//                 count(background_jobs::id)
//                     .aggregate_filter(is_pending.clone().and(is_scheduled).and(is_unlocked)),
//                 count(background_jobs::id).aggregate_filter(is_pending.and(is_locked)),
//                 count(background_jobs::id)
//                     .aggregate_filter(background_jobs::status.eq(BackgroundJobStatus::Failed)),
//             ))
//             .get_result(conn)
//     }

//     /// Marks a job as failed so no worker claims it again.
//     ///
//     /// Returns `false` when the job was not updated, as described in [`complete`].
//     pub fn fail(
//         conn: &mut PgConnection,
//         id: Uuid,
//         attempts: i32,
//         error: &str,
//     ) -> QueryResult<bool> {
//         let filter = background_jobs::id
//             .eq(id)
//             .and(background_jobs::attempts.eq(attempts));

//         diesel::update(background_jobs::table)
//             .filter(filter)
//             .set((
//                 background_jobs::status.eq(BackgroundJobStatus::Failed),
//                 background_jobs::locked_until.eq(None::<Timestamp>),
//                 background_jobs::last_error.eq(error),
//                 background_jobs::updated_at.eq(now),
//             ))
//             .execute(conn)
//             .map(|rows| rows == 1)
//     }

//     /// Releases a failed attempt and schedules the next one `delay` from the database's current time.
//     ///
//     /// Returns `false` when the job was not updated, as described in [`complete`].
//     pub fn retry(
//         conn: &mut PgConnection,
//         id: Uuid,
//         attempts: i32,
//         delay: Duration,
//         error: &str,
//     ) -> QueryResult<bool> {
//         let computed_run_at = compute_run_at_from_now!(delay.as_secs_f64());
//         let filter = background_jobs::id
//             .eq(id)
//             .and(background_jobs::attempts.eq(attempts));

//         diesel::update(background_jobs::table)
//             .filter(filter)
//             .set((
//                 background_jobs::run_at.eq(computed_run_at),
//                 background_jobs::locked_until.eq(None::<Timestamp>),
//                 background_jobs::last_error.eq(error),
//                 background_jobs::updated_at.eq(now),
//             ))
//             .execute(conn)
//             .map(|rows| rows == 1)
//     }

//     /// Marks a job completed by status.
//     ///
//     /// Returns `false` when the job is already marked completed.
//     pub fn complete(conn: &mut PgConnection, id: Uuid, attempts: i32) -> QueryResult<bool> {
//         let condition = background_jobs::id
//             .eq(id)
//             .and(background_jobs::attempts.eq(attempts))
//             .and(background_jobs::status.eq());

//         diesel::update(background_jobs::table)
//             .filter(condition)
//             .set()

//         // diesel::delete(background_jobs::table)
//         //     .filter(condition)
//         //     .execute(conn)
//         //     .map(|rows| rows == 1)
//     }

//     /// Claims the next due job whose `"<queue>.<job_type>"` key is in `keys`.
//     ///
//     /// The claim increments `attempts` and holds the job for `lease`. Jobs run in order of priority,
//     /// then `run_at`. A job whose lease expired is claimable again, which is how jobs abandoned by a
//     /// crashed worker get recovered. Rows locked by a concurrent claim are skipped, so two workers
//     /// never receive the same job.
//     pub fn claim_next(
//         conn: &mut PgConnection,
//         keys: &[&str],
//         lease: Duration,
//     ) -> QueryResult<Option<BackgroundJob>> {
//         // The subquery is a scalar (`id = (SELECT ...)`) so that Postgres evaluates it once.
//         // `FOR UPDATE SKIP LOCKED` makes concurrent claims pick different rows. It selects from
//         // an alias because Diesel does not accept a subquery on the table being updated.
//         let next_job = diesel::alias!(background_jobs as next_job);
//         let next_id = next_job
//             .select(next_job.field(background_jobs::id))
//             .filter(
//                 next_job
//                     .field(background_jobs::status)
//                     .eq(BackgroundJobStatus::Pending),
//             )
//             .filter(next_job.field(background_jobs::run_at).le(now))
//             .filter(
//                 next_job
//                     .field(background_jobs::locked_until)
//                     .is_null()
//                     .or(next_job.field(background_jobs::locked_until).le(now)),
//             )
//             .filter(
//                 next_job
//                     .field(background_jobs::queue)
//                     .concat(".")
//                     .concat(next_job.field(background_jobs::job_type))
//                     .eq_any(keys.iter().copied()),
//             )
//             .order((
//                 next_job.field(background_jobs::priority).desc(),
//                 next_job.field(background_jobs::run_at).asc(),
//                 next_job.field(background_jobs::created_at).asc(),
//             ))
//             .limit(1)
//             .for_update()
//             .skip_locked()
//             .single_value();

//         diesel::update(background_jobs::table)
//             .filter(background_jobs::id.nullable().eq(next_id))
//             .set((
//                 background_jobs::attempts.eq(background_jobs::attempts + 1),
//                 background_jobs::locked_until
//                     .eq(compute_run_at_from_now!(lease.as_secs_f64()).nullable()),
//                 background_jobs::updated_at.eq(now),
//             ))
//             .returning(BackgroundJob::as_returning())
//             .get_result(conn)
//             .optional()
//     }
// }

// /// A job to insert with [`insert`].
// #[derive(Builder, Clone, Debug)]
// pub struct NewBackgroundJob<'a> {
//     pub id: Uuid,
//     pub queue: &'a str,
//     pub job_type: &'a str,
//     pub payload: &'a serde_json::Value,

//     /// It allows for identification of which logical operation was done for the job,
//     /// so that a retry of the same operation will not enqueue the job again.
//     ///
//     /// Use a value that is stable if retries are expected to an operation, such as the ID of
//     /// the record the job acts on (`"challenge-42"`) or a client's `Idempotency-Key`.
//     ///
//     /// Avoid using random values as each retry would generate a new one. Use `None` if running
//     /// the job twice is harmless.
//     ///
//     /// The value is limited to 255 bytes by the `operation_id` column.
//     pub operation_id: Option<&'a str>,

//     /// Jobs with a higher priority are claimed first.
//     pub priority: i16,

//     /// How long after the database's current time the job becomes claimable.
//     pub delay: Duration,
// }

// impl<'a> NewBackgroundJob<'a> {
//     /// Inserts a job and returns its ID.
//     ///
//     /// Returns `None` without inserting if a job with the same queue, job type, and operation ID is
//     /// still in the table, regardless of its status. This is how a retried request avoids enqueueing
//     /// its job twice: the first attempt inserts the job, and each repeat gets `None`. If the first
//     /// attempt's transaction rolled back, its job never existed, so the retry inserts it.
//     ///
//     /// The deduplication is a unique constraint on `(queue, job_type, operation_id)`, so it also holds
//     /// between concurrent callers. It has these limits:
//     ///
//     /// - Jobs without an operation ID never conflict, because null values are distinct in a unique
//     ///   constraint.
//     /// - A job is deleted when it succeeds, so its operation ID can be used again afterwards. A failed
//     ///   job stays in the table and keeps its operation ID reserved.
//     /// - The payload is not compared. A repeat with different data is dropped, and the stored job
//     ///   keeps its original payload.
//     /// - It does not stop a job from running twice. Delivery is at least once, so jobs still have to
//     ///   be idempotent.
//     ///
//     /// `None` carries no information about the existing job. Use [`BackgroundJob::find`] with the
//     /// original ID if you need to get its state.
//     pub fn execute(&self, conn: &mut PgConnection) -> QueryResult<Option<Uuid>> {
//         let computed_run_at = compute_run_at_from_now!(self.delay.as_secs_f64());
//         diesel::insert_into(background_jobs::table)
//             .values((
//                 background_jobs::id.eq(self.id),
//                 background_jobs::queue.eq(self.queue),
//                 background_jobs::job_type.eq(self.job_type),
//                 background_jobs::payload.eq(self.payload),
//                 background_jobs::operation_id.eq(self.operation_id),
//                 background_jobs::priority.eq(self.priority),
//                 background_jobs::run_at.eq(computed_run_at),
//             ))
//             .on_conflict((
//                 background_jobs::queue,
//                 background_jobs::job_type,
//                 background_jobs::operation_id,
//             ))
//             .do_nothing()
//             .returning(background_jobs::id)
//             .get_result::<Uuid>(conn)
//             .optional()
//     }
// }

// /// Number of jobs in each state for a set of job types, as of one query.
// #[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Queryable)]
// pub struct JobCounts {
//     /// Jobs a worker can claim now, including jobs whose lease expired.
//     pub pending: i64,

//     /// Jobs waiting for their `run_at`, such as delayed jobs and jobs in retry backoff.
//     pub scheduled: i64,

//     /// Jobs held under an unexpired lease.
//     pub running: i64,

//     /// Jobs that gave up and stay in the table for inspection.
//     pub failed: i64,
// }

// /// The `"<queue>.<job_type>"` key that registries and runners use to select job types.
// #[diesel::dsl::auto_type]
// fn job_key() -> _ {
//     background_jobs::queue
//         .concat(".")
//         .concat(background_jobs::job_type)
// }

// macro_rules! compute_run_at_from_now {
//     ($delay:expr) => {
//         now.into_sql::<Timestamptz>() + interval_secs($delay)
//     };
// }
// use compute_run_at_from_now;
