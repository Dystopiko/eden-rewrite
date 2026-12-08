//! Inserting jobs into the PostgreSQL job table.

use diesel::PgConnection;
use eden_database::background_job::{self, NewBackgroundJob};
use error_stack::{Report, ResultExt};
use std::time::Duration;
use thiserror::Error;
use uuid::Uuid;

use crate::{BackgroundJob, job::job_key};

/// Enqueues `job` and returns its ID.
///
/// Pass the connection of an open transaction to commit the job together with the change that
/// caused it. If the transaction rolls back, the job disappears with it. Use [`Enqueue`] to set an
/// operation ID or a delay.
///
/// # Panics
///
/// Panics if the job's queue or type is not a valid job name.
pub fn enqueue<J>(conn: &mut PgConnection, job: &J) -> Result<Uuid, Report<EnqueueJobError>>
where
    J: BackgroundJob,
{
    let id = Enqueue::new(job).execute(conn)?;
    Ok(id.expect("a job without an operation ID is always inserted"))
}

/// Builder for enqueueing a job with an operation ID or a delay.
///
/// # Example
///
/// ```rust,no_run
/// # use diesel::{Connection, PgConnection};
/// # use eden_background_worker::{BackgroundJob, Enqueue};
/// # use erased_report::ErasedReport;
/// # use serde::{Deserialize, Serialize};
/// # use std::time::Duration;
/// # #[derive(Deserialize, Serialize)] struct ExpireChallenge;
/// # impl BackgroundJob for ExpireChallenge {
/// #     const TYPE: &str = "expire_challenge";
/// #     type Context = ();
/// #     async fn run(&self, _: ()) -> Result<(), ErasedReport> { Ok(()) }
/// # }
/// # fn example(conn: &mut PgConnection) -> Result<(), Box<dyn std::error::Error>> {
/// conn.transaction::<_, Box<dyn std::error::Error>, _>(|conn| {
///     // Insert the challenge row here, then schedule its expiration in the same transaction.
///     Enqueue::new(&ExpireChallenge)
///         .operation_id("challenge-42")
///         .delay(Duration::from_secs(300))
///         .execute(conn)?;
///     Ok(())
/// })?;
/// # Ok(()) }
/// ```
#[must_use = "this does not do anything unless it is executed"]
pub struct Enqueue<'a, J> {
    job: &'a J,
    operation_id: Option<&'a str>,
    delay: Duration,
}

impl<'a, J> Enqueue<'a, J>
where
    J: BackgroundJob,
{
    /// Starts enqueueing `job` with no operation ID and no delay.
    pub fn new(job: &'a J) -> Self {
        Self {
            job,
            operation_id: None,
            delay: Duration::ZERO,
        }
    }

    /// Identifies the operation this job belongs to, such as the ID of the record it acts on.
    ///
    /// Use it when the code that enqueues the job can run more than once for the same operation,
    /// such as an API request the client retries or an event that is delivered twice. Pass a value
    /// that is the same on every retry, for example `"challenge-42"` or the request's
    /// `Idempotency-Key`. A random value defeats the purpose.
    ///
    /// While a job with the same queue, job type, and operation ID is still in the table, whether
    /// pending, running, or failed, [`execute`](Enqueue::execute) inserts nothing and returns
    /// `None`. Retrying the request that enqueues the job therefore does not duplicate it.
    ///
    /// The check has these limits:
    ///
    /// - A job is deleted when it succeeds, so its operation ID can be used again after that. A
    ///   failed job stays in the table and keeps its ID reserved.
    /// - The job's data is not compared. A repeat with different data is dropped.
    /// - It only prevents duplicate enqueues. A job can still run twice after a lease expires, so
    ///   its `run` method must be idempotent.
    pub fn operation_id(mut self, operation_id: &'a str) -> Self {
        self.operation_id = Some(operation_id);
        self
    }

    /// Keeps workers from claiming the job until `delay` has passed on the database's clock.
    pub fn delay(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// Inserts the job.
    ///
    /// Returns `None` when a job with the same operation ID already exists.
    ///
    /// # Panics
    ///
    /// Panics if the job's queue or type is not a valid job name.
    pub fn execute(self, conn: &mut PgConnection) -> Result<Option<Uuid>, Report<EnqueueJobError>> {
        job_key(J::QUEUE, J::TYPE);

        let payload = serde_json::to_value(self.job).change_context(EnqueueJobError::Serialize)?;
        let new_job = NewBackgroundJob {
            id: Uuid::new_v4(),
            queue: J::QUEUE,
            job_type: J::TYPE,
            payload: &payload,
            operation_id: self.operation_id,
            priority: J::PRIORITY,
            delay: self.delay,
        };

        background_job::insert(conn, &new_job).change_context(EnqueueJobError::Database)
    }
}

/// Failure while enqueueing a background job.
#[derive(Debug, Error)]
pub enum EnqueueJobError {
    /// The job could not be serialized to JSON.
    #[error("failed to serialize the background job")]
    Serialize,

    /// The database rejected the insert.
    #[error("failed to insert the background job")]
    Database,
}
