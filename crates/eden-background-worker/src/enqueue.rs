use diesel_async::AsyncPgConnection;
use eden_model::{Timestamp, background::NewBackgroundJob};
use error_stack::{Report, ResultExt};
use thiserror::Error;
use uuid::Uuid;

use crate::{BackgroundJob, job::compute_job_key};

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
    run_at: Option<Timestamp>,
}

impl<'a, J: BackgroundJob> Enqueue<'a, J> {
    /// Identifies the operation this job belongs to, such as the ID of the record it acts on.
    ///
    /// While a job with the same queue, job type, and operation ID is still in the table, whether
    /// pending, running, or failed, [`execute`](Self::execute) inserts nothing. Retrying the
    /// request that enqueues the job therefore does not duplicate it. A job is deleted when it
    /// succeeds, so its operation ID can be used again after that.
    pub fn operation_id(mut self, id: &'a str) -> Self {
        self.operation_id = Some(id);
        self
    }

    /// Sets the earliest time a worker can claim the job.
    ///
    /// Without it, the job can run as soon as it is inserted.
    pub fn run_at(mut self, timestamp: Timestamp) -> Self {
        self.run_at = Some(timestamp);
        self
    }

    /// Inserts the job and returns its ID.
    ///
    /// Returns `None` without inserting when a job with the same queue, job type, and operation
    /// ID already exists.
    ///
    /// # Errors
    ///
    /// Returns [`EnqueueJobError::Serialize`] if the job cannot be serialized to JSON, and
    /// [`EnqueueJobError::Database`] if the insert fails.
    ///
    /// # Panics
    ///
    /// Panics if the job's queue or type is not a valid job name.
    pub async fn execute(
        self,
        conn: &mut AsyncPgConnection,
    ) -> Result<Option<Uuid>, Report<EnqueueJobError>> {
        // this line asserts that J's properties are in valid values.
        compute_job_key(J::QUEUE, J::TYPE);

        let payload = serde_json::to_value(self.job).change_context(EnqueueJobError::Serialize)?;
        NewBackgroundJob::builder()
            .queue(J::QUEUE)
            .job_type(J::TYPE)
            .payload(&payload)
            .maybe_operation_id(self.operation_id)
            .priority(J::PRIORITY)
            .maybe_run_at(self.run_at)
            .build()
            .execute(conn)
            .await
            .change_context(EnqueueJobError::Database)
    }
}

/// Starts enqueueing a [`BackgroundJob`].
///
/// It is implemented for every job type and cannot be implemented outside this crate.
pub trait CanEnqueue: BackgroundJob + Sealed {
    /// Returns an [`Enqueue`] builder for this job. Call [`Enqueue::execute`] to insert it.
    fn enqueue<'a>(&'a self) -> Enqueue<'a, Self>;
}

impl<J: BackgroundJob> CanEnqueue for J {
    fn enqueue<'a>(&'a self) -> Enqueue<'a, Self> {
        Enqueue {
            job: self,
            operation_id: None,
            run_at: None,
        }
    }
}

impl<J: BackgroundJob> Sealed for J {}

mod sealed {
    pub trait Sealed {}
}
use self::sealed::Sealed;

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
