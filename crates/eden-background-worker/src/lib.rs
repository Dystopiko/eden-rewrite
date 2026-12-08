//! This crate runs background jobs over NATS JetStream with at-least-once delivery. Each job has a
//! `TYPE` and belongs to a `QUEUE`, which defaults to `default`. Jobs are published to the NATS
//! subject `eden.jobs.<queue>.<type>`. Queue names let you split workloads or run focused tests
//! without unrelated jobs getting picked up.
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
//! ## Enqueueing jobs
//!
//! `JobQueue` is a lightweight publishing handle around a JetStream context. Every queue shares the
//! same stream and routes messages by subject (`eden.jobs.<queue>.<type>`). Both the queue and type
//! names must be single, non-empty NATS subject tokens: dots, `*`, `>`, and whitespace are rejected
//! because they change or broaden subject routing.
//!
//! `JobQueue::enqueue` always publishes a new message. `JobQueue::enqueue_once` attaches a
//! caller-provided operation ID (namespaced by queue and job type) so JetStream deduplicates
//! repeated publishes within the stream's configured duplicate window. A successful publish
//! acknowledgement only means JetStream stored the job. A worker may not have run it yet.
//!
//! ```rust,no_run
//! # use async_nats::jetstream;
//! # use eden_background_worker::{BackgroundJob, JobQueue};
//! # use erased_report::ErasedReport;
//! # use serde::{Deserialize, Serialize};
//! # #[derive(Deserialize, Serialize)] struct SendEmail;
//! # impl BackgroundJob for SendEmail {
//! #     const TYPE: &str = "send_email";
//! #     const QUEUE: &str = "email";
//! #     type Context = ();
//! #     async fn run(&self, _: ()) -> Result<(), ErasedReport> { Ok(()) }
//! # }
//! # async fn example(jetstream: jetstream::Context) -> Result<(), Box<dyn std::error::Error>> {
//! let queue = JobQueue::new(jetstream);
//! queue.enqueue(&SendEmail).await?;
//! queue.enqueue_once("welcome:user-42", &SendEmail).await?;
//! # Ok(()) }
//! ```
//!
//! ## Running workers
//!
//! `Runner` is the standard entry point for a worker service. On startup, it creates or opens the
//! stream (default `EDEN_JOBS`), sets up a durable pull consumer (default `eden-workers`), and spawns
//! your worker tasks (default `1`).
//!
//! By default, a runner consumes every queue under `eden.jobs.>`. Call
//! `.queues(["email", "notifications"])` to restrict it to specific queues. All workers in a runner
//! share the same durable consumer, so JetStream distributes jobs across them.
//!
//! ```rust,no_run
//! # use async_nats::jetstream;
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
//! # async fn example(context: AppContext, jetstream: jetstream::Context) -> Result<(), Box<dyn std::error::Error>> {
//! let handle = Runner::new(context, jetstream)
//!     .register::<SendEmail>()
//!     .workers(4)
//!     .start()
//!     .await?;
//!
//! // After the application receives its shutdown signal:
//! handle.shutdown().await?;
//! # Ok(()) }
//! ```
//!
//! Hold on to the `RunHandle` returned by `start`. Dropping it detaches the worker tasks instead of
//! stopping them. Call `handle.shutdown().await` to stop intake, wait for active jobs to finish, and
//! join all worker tasks.
//!
//! ## Worker behavior and idempotency
//!
//! Each `JobWorker` pulls one job at a time from its consumer and looks up the `<queue>.<type>`
//! subject in its `JobRegistry`:
//!
//! - Successful jobs are acknowledged.
//! - Failed jobs are negatively acknowledged with their configured retry delay until they exhaust
//!   retries, at which point they are terminated.
//! - Invalid payloads and unregistered job types are terminated immediately, because retrying them
//!   cannot make them valid.
//!
//! Every attempt runs with panic isolation and the job's configured timeout. While a job is running,
//! the worker sends periodic progress acknowledgements so JetStream does not redeliver slow work just
//! because the normal acknowledgement deadline elapsed. When `ShutdownSignal` fires, the worker stops
//! pulling new jobs and lets any in-flight attempt finish its normal acknowledgement path.
//!
//! Because delivery is at least once, a worker can finish external work and crash before
//! acknowledging the message, and JetStream then delivers the job again. Write your jobs to be
//! idempotent, for example by enforcing an operation ID or state transition inside the same
//! PostgreSQL transaction as their database changes.
//!
//! ## Testing one queue
//!
//! For tests, give test jobs a dedicated queue name, enqueue all required jobs first, and select
//! that queue with `Runner::queues`. Jobs on other queues stay pending and will not interfere.
//! `Runner::run_until_empty` starts the workers, processes the selected queues, and shuts down as
//! soon as the consumer reports zero pending and zero unacknowledged jobs:
//!
//! ```rust,no_run
//! # use eden_background_worker::Runner;
//! # async fn example<C: Clone + Send + Sync + 'static>(runner: Runner<C>) -> Result<(), Box<dyn std::error::Error>> {
//! runner.run_until_empty().await?;
//! # Ok(()) }
//! ```
//!
//! Enqueue everything before calling `run_until_empty`, because a concurrent publisher can add a
//! new job right after the final empty check. If you need to inspect queue state directly,
//! `RunHandle::status` returns a server-side snapshot for the runner's selected queues with
//! `pending`, `in_flight`, `remaining()`, and `is_empty()`.
//!
//! Use unique stream and durable consumer names in parallel tests so they do not share state.
//! JetStream work-queue streams reject overlapping consumer filters, so do not attach an
//! all-queues consumer and a queue-specific consumer to the same stream.
//!
//! ## Low-level setup
//!
//! `Runner` handles stream and consumer setup for normal services. If you already manage your own
//! compatible JetStream pull consumer, you can wire up `stream_config`, `JobRegistry`, and
//! `JobWorker` directly:
//!
//! ```rust,no_run
//! use async_nats::jetstream;
//! use eden_background_worker::{JobRegistry, stream_config};
//! # use eden_background_worker::BackgroundJob;
//! # use erased_report::ErasedReport;
//! # use serde::{Deserialize, Serialize};
//! # #[derive(Deserialize, Serialize)] struct SendEmail;
//! # #[derive(Clone)]
//! # struct AppContext;
//! # impl BackgroundJob for SendEmail {
//! #     const TYPE: &str = "send_email";
//! #     const QUEUE: &str = "email";
//! #     type Context = AppContext;
//! #     async fn run(&self, _: AppContext) -> Result<(), ErasedReport> { Ok(()) }
//! # }
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let client = async_nats::connect("nats://localhost:4222").await?;
//! let jetstream = jetstream::new(client);
//! let stream = jetstream.create_stream(stream_config("EDEN_JOBS")).await?;
//! let registry = JobRegistry::new().register::<SendEmail>();
//! # let _ = (stream, registry);
//! # Ok(()) }
//! ```

mod queue;
mod runner;
mod worker;

pub mod job;
pub use self::job::{BackgroundJob, JobRegistry};
pub use self::queue::{EnqueueJobError, JobQueue, stream_config};
pub use self::runner::Runner;
pub use self::worker::{JobQueueStatus, JobWorker};
