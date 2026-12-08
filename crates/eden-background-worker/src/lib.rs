//! This crate runs background jobs from a PostgreSQL table with at-least-once delivery. Each job
//! has a `TYPE` and belongs to a `QUEUE`, which defaults to `default`. Queue names let you split
//! workloads or run focused tests without unrelated jobs getting picked up.
//!
//! The job table is `background_jobs`, created by the migrations in `migrations/`. Because jobs
//! live in the same database as the rest of Eden's data, a job can be committed in the same
//! transaction as the change that needs it.
//!
//! To define a job, implement `BackgroundJob` on a serializable type:
//!
//! ```rust
//! use eden_background_worker::BackgroundJob;
//! use erased_report::ErasedReport;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Deserialize, Serialize)]
//! struct SendEmail {
//!     recipient: String,
//! }
//!
//! impl BackgroundJob for SendEmail {
//!     const TYPE: &str = "send_email";
//!     const QUEUE: &str = "email";
//!     type Context = AppContext;
//!
//!     async fn run(&self, context: Self::Context) -> Result<(), ErasedReport> {
//!         context.send_email(&self.recipient).await
//!     }
//! }
//!
//! # #[derive(Clone)]
//! # struct AppContext;
//! # impl AppContext {
//! #     async fn send_email(&self, _: &str) -> Result<(), ErasedReport> { Ok(()) }
//! # }
//! ```
//!
//! Queue and job type names are 1 to 64 bytes of lowercase ASCII letters, digits, and
//! underscores. Registering or enqueueing a job with any other name panics.
//!
//! ## Enqueueing Jobs
//!
//! `enqueue` and `Enqueue` insert a job through a Diesel `PgConnection`. Pass the connection of an
//! open transaction to make the job part of it. If the transaction rolls back, the job is never
//! stored, and a committed job cannot be lost if the process dies right after the commit.
//!
//! ```rust,no_run
//! # use diesel::{Connection, PgConnection};
//! # use eden_background_worker::{BackgroundJob, Enqueue, enqueue};
//! # use erased_report::ErasedReport;
//! # use serde::{Deserialize, Serialize};
//! # use std::time::Duration;
//! # #[derive(Deserialize, Serialize)] struct SendEmail;
//! # impl BackgroundJob for SendEmail {
//! #     const TYPE: &str = "send_email";
//! #     type Context = ();
//! #     async fn run(&self, _: ()) -> Result<(), ErasedReport> { Ok(()) }
//! # }
//! # fn example(conn: &mut PgConnection) -> Result<(), Box<dyn std::error::Error>> {
//! conn.transaction::<_, Box<dyn std::error::Error>, _>(|conn| {
//!     // Write the rows that need the email here.
//!     enqueue(conn, &SendEmail)?;
//!     Ok(())
//! })?;
//!
//! // Skipped when a welcome job for this user is still in the table, and run in an hour.
//! Enqueue::new(&SendEmail)
//!     .operation_id("welcome:user-42")
//!     .delay(Duration::from_secs(3600))
//!     .execute(conn)?;
//! # Ok(()) }
//! ```
//!
//! An operation ID makes a retried request enqueue its job once. The ID is scoped to the queue and
//! job type, and it only deduplicates while the job still exists in the table. A job is deleted
//! after it succeeds, so enqueueing the same ID again afterwards creates a new job. A job that
//! failed for good stays in the table and keeps its ID reserved.
//!
//! A job is claimable when its delay has passed on the database's clock. All scheduling uses
//! database time, so clock drift between workers does not matter.
//!
//! ## Running Workers
//!
//! `Runner` is the standard entry point for a worker service. It takes a Diesel `r2d2` connection
//! pool and spawns your worker tasks (default `1`). Size the pool for at least one connection per
//! worker.
//!
//! By default, a runner consumes every registered job type. Call `.queues(["email",
//! "notifications"])` to restrict it to specific queues. A runner only claims job types it has
//! registered. Jobs of other types stay in the table until a runner that registered them claims
//! them, so a worker running older code does not discard jobs added in a newer release.
//!
//! ```rust,no_run
//! # use diesel::PgConnection;
//! # use diesel::r2d2::{ConnectionManager, Pool};
//! # use eden_background_worker::{BackgroundJob, Runner};
//! # use erased_report::ErasedReport;
//! # use serde::{Deserialize, Serialize};
//! # #[derive(Deserialize, Serialize)] struct SendEmail;
//! # #[derive(Clone)] struct AppContext;
//! # impl BackgroundJob for SendEmail {
//! #     const TYPE: &str = "send_email";
//! #     const QUEUE: &str = "email";
//! #     type Context = AppContext;
//! #     async fn run(&self, _: AppContext) -> Result<(), ErasedReport> { Ok(()) }
//! # }
//! # async fn example(context: AppContext) -> Result<(), Box<dyn std::error::Error>> {
//! let manager = ConnectionManager::<PgConnection>::new("postgres://eden:eden@localhost/eden");
//! let pool = Pool::builder().max_size(4).build(manager)?;
//!
//! let handle = Runner::new(context, pool)
//!     .register::<SendEmail>()
//!     .workers(4)
//!     .start();
//!
//! // After the application receives its shutdown signal:
//! handle.shutdown().await?;
//! # Ok(()) }
//! ```
//!
//! Hold on to the `RunHandle` returned by `start`. Dropping it detaches the worker tasks instead of
//! stopping them. Call `handle.shutdown().await` to stop claiming jobs, wait for active jobs to
//! finish, and join all worker tasks.
//!
//! Workers poll the table. An idle worker checks again after the poll interval (default one
//! second, set with `Runner::poll_interval`), and a worker that just finished a job checks again
//! immediately.
//!
//! ## Worker Behavior and Idempotency
//!
//! Each worker claims one due job at a time, highest `PRIORITY` first and then the oldest. The
//! claim adds one to the job's attempt count and gives the worker a lease on the job. The lease
//! lasts as long as the longest timeout among the runner's job types plus 30 seconds. Then the
//! worker runs the job with panic isolation and the job's own timeout and records the result:
//!
//! - A successful job is deleted.
//! - A failed job is scheduled for another attempt after `RETRY_DELAY`, which doubles with every
//!   failure up to one hour, until it exhausts `MAX_RETRIES`. After that it is marked `failed` and
//!   stays in the table with the error of its last attempt in `last_error`.
//! - A job with a payload that no longer deserializes is marked `failed` immediately, because
//!   retrying cannot make it valid.
//!
//! If a worker dies while it holds a job, nobody records a result. When the lease expires, another
//! worker claims the job again, and the attempt that died still counts toward `MAX_RETRIES`. A
//! worker that outlives its lease cannot overwrite the newer attempt, because results are only
//! recorded while the attempt count is unchanged. Its result is dropped with a warning.
//!
//! Because delivery is at least once, a worker can finish external work and lose its lease before
//! it records success, and the job then runs again. Write your jobs to be idempotent, for example
//! by enforcing an operation ID or state transition inside the same PostgreSQL transaction as
//! their database changes.
//!
//! ## Testing One Queue
//!
//! For tests, give test jobs a dedicated queue name, enqueue all required jobs first, and select
//! that queue with `Runner::queues`. Jobs on other queues stay in the table and will not interfere.
//! `Runner::run_until_empty` starts the workers, processes the selected queues, and shuts down as
//! soon as no job in them is pending, scheduled, or running:
//!
//! ```rust,no_run
//! # use eden_background_worker::Runner;
//! # async fn example<C: Clone + Send + Sync + 'static>(runner: Runner<C>) -> Result<(), Box<dyn std::error::Error>> {
//! runner.run_until_empty().await?;
//! # Ok(()) }
//! ```
//!
//! A job waiting out its retry delay is scheduled, so `run_until_empty` waits for it. Use a short
//! `RETRY_DELAY` in tests that exercise retries. Jobs that failed for good don't keep it waiting,
//! and a job delayed by an hour makes it wait for an hour, so test delayed jobs with `start` and
//! `RunHandle::status` instead.
//!
//! Enqueue everything before calling `run_until_empty`, because a concurrent publisher can add a
//! new job right after the final empty check. `RunHandle::status` returns a snapshot of
//! `JobCounts` for the runner's job types.
//!
//! Tests with `eden-test-harness` get a separate database schema each, so they do not share rows.

mod db;
mod enqueue;
mod runner;
mod worker;

pub mod job;
pub use self::db::PgPool;
pub use self::enqueue::{Enqueue, EnqueueJobError, enqueue};
pub use self::job::{BackgroundJob, JobRegistry};
pub use self::runner::{JobCounts, RunHandle, Runner, RunnerError};
