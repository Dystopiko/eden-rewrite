//! Worker-pool orchestration.
//!
//! [`Runner`] owns configuration and job registration. [`RunHandle`] owns the running tasks and
//! provides job counts, test draining, and graceful shutdown.

use eden_database::PgPool;
use eden_model::background::{BackgroundJob as JobRow, QueueAggregates};
use eden_signals::ShutdownSignal;
use error_stack::{Report, ResultExt};
use std::{sync::Arc, time::Duration};
use thiserror::Error;
use tokio::task::JoinHandle;
use tracing::{Instrument, debug, info_span};

use crate::{BackgroundJob, JobRegistry, worker::JobWorker};

const DEFAULT_WORKERS: usize = 1;
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(1);
const STATUS_INTERVAL: Duration = Duration::from_millis(10);

/// Configures and starts a pool of background workers
/// sharing one connection pool.
///
/// The runner consumes every queue by default. Use [`Runner::queues`] to
/// restrict it. Each registered job must use `C` as its [`BackgroundJob::Context`].
///
/// The runner only claims job types that were registered with it. Jobs
/// of other types stay in the table for a runner that knows them.
#[must_use = "runners do not process jobs until they are started"]
pub struct Runner<C> {
    context: C,
    poll_interval: Duration,
    pool: PgPool,
    queues: Option<Vec<String>>,
    registry: JobRegistry<C>,
    workers: usize,
}

impl<C> Runner<C>
where
    C: Clone + Send + Sync + 'static,
{
    /// Creates an all-queues, single-worker runner that polls every second.
    ///
    /// The pool needs at least as many connections as the runner has workers, or workers wait for
    /// each other's connections.
    pub fn new(context: C, pool: PgPool) -> Self {
        Self {
            context,
            poll_interval: DEFAULT_POLL_INTERVAL,
            pool,
            queues: None,
            registry: JobRegistry::new(),
            workers: DEFAULT_WORKERS,
        }
    }

    /// Sets how long an idle worker waits before it looks for a job again.
    ///
    /// A worker that just finished a job looks again immediately.
    pub fn poll_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self
    }

    /// Restricts every worker in this runner to the selected queues.
    ///
    /// # Panics
    ///
    /// Panics when `queues` is empty.
    pub fn queues<I, S>(mut self, queues: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let queues = queues.into_iter().map(Into::into).collect::<Vec<_>>();
        assert!(!queues.is_empty(), "at least one job queue is required");

        self.queues = Some(queues);
        self
    }

    /// Registers a job type that this runner can deserialize and execute.
    ///
    /// Registration does not select the job's queue. Use [`Runner::queues`]
    /// when this runner should consume only part of the registry.
    ///
    /// # Panics
    ///
    /// Panics if the same queue and job type were already registered.
    pub fn register<J>(mut self) -> Self
    where
        J: BackgroundJob<Context = C>,
    {
        self.registry = self.registry.register::<J>();
        self
    }

    /// Sets the number of worker tasks.
    ///
    /// A single worker executes jobs sequentially.
    ///
    /// # Panics
    ///
    /// Panics when `workers` is zero.
    pub fn workers(mut self, workers: usize) -> Self {
        self.workers = worker_count(workers);
        self
    }

    /// Spawns the worker pool.
    ///
    /// Keep the returned [`RunHandle`] and shut it down explicitly,
    /// because dropping it detaches the spawned tasks.
    ///
    /// Call this from within a Tokio runtime.
    ///
    /// # Panics
    ///
    /// Panics if a selected queue has no registered job type, because
    /// its jobs would never run.
    pub fn start(self) -> RunHandle {
        if let Some(queues) = &self.queues {
            for queue in queues {
                let selected = std::slice::from_ref(queue);
                assert!(
                    !self.registry.keys(Some(selected)).is_empty(),
                    "job queue {queue:?} has no registered job types"
                );
            }
        }

        // i prefer using Arc<...> over Vec<...> to reduce memory footprint
        let keys: Arc<[String]> = Arc::from(self.registry.keys(self.queues.as_deref()));
        let shutdown = ShutdownSignal::new();

        let handles = (0..self.workers)
            .map(|id| {
                let worker = JobWorker::new(
                    self.context.clone(),
                    self.pool.clone(),
                    self.registry.clone(),
                    keys.clone(),
                    self.poll_interval,
                    shutdown.clone(),
                );
                debug!(worker.id = id, "starting background worker");

                let span = info_span!("background.worker", worker.id = id);
                tokio::spawn(worker.run().instrument(span))
            })
            .collect();

        RunHandle {
            handles,
            keys,
            pool: self.pool,
            shutdown,
        }
    }

    /// Starts workers and returns once no pending, scheduled, or running jobs remain in the
    /// selected queues.
    ///
    /// This is a shortcut for `start().wait_until_empty().await`, intended for tests. Enqueue all
    /// jobs before calling it, and do not enqueue from other tasks while it runs, because a job
    /// enqueued after the final check is left unprocessed.
    pub async fn run_until_empty(self) -> Result<(), Report<RunnerError>> {
        self.start().wait_until_empty().await
    }
}

/// Number of jobs in each state, for the job types a runner claims.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct JobAggregates {
    /// Jobs a worker can claim now.
    pub pending: u64,

    /// Jobs waiting for their scheduled time, such as delayed jobs and jobs in retry backoff.
    pub scheduled: u64,

    /// Jobs a worker is running, including hung jobs whose `expected_finish_time` has passed and
    /// that a worker can claim again.
    pub running: u64,

    /// Jobs that failed for good and stay in the table for inspection.
    pub failed: u64,
}

impl JobAggregates {
    /// Returns whether no job is pending, scheduled, or running.
    ///
    /// Failed jobs do not count, because no worker will pick them up again.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.pending == 0 && self.scheduled == 0 && self.running == 0
    }
}

impl From<QueueAggregates> for JobAggregates {
    fn from(counts: QueueAggregates) -> Self {
        Self {
            pending: counts.pending.cast_unsigned(),
            scheduled: counts.scheduled.cast_unsigned(),
            running: counts.running.cast_unsigned(),
            failed: counts.failed.cast_unsigned(),
        }
    }
}

/// Owns a running worker pool.
///
/// Use [`RunHandle::shutdown`] for long-running services or [`RunHandle::wait_until_empty`] for
/// finite test workloads.
#[must_use = "dropping the handle detaches its running background workers"]
pub struct RunHandle {
    handles: Vec<JoinHandle<()>>,
    keys: Arc<[String]>,
    pool: PgPool,
    shutdown: ShutdownSignal,
}

impl RunHandle {
    /// Reads the current job counts from the database.
    ///
    /// The counts cover exactly the job types this runner claims,
    /// as they were when the query ran.
    pub async fn status(&self) -> Result<JobAggregates, Report<RunnerError>> {
        let keys = self.keys.iter().map(String::as_str).collect::<Vec<_>>();

        let mut conn = self.pool.get().await.change_context(RunnerError::Inspect)?;
        JobRow::aggregates(&mut conn, &keys)
            .await
            .map(JobAggregates::from)
            .change_context(RunnerError::Inspect)
    }

    /// Waits until no job is pending, scheduled, or running,
    /// then gracefully stops all workers.
    ///
    /// This is intended for tests where nothing else enqueues jobs,
    /// because a job enqueued right after the final status check
    /// is left unprocessed.
    pub async fn wait_until_empty(self) -> Result<(), Report<RunnerError>> {
        let mut interval = tokio::time::interval(STATUS_INTERVAL);
        loop {
            interval.tick().await;
            match self.status().await {
                Ok(status) if status.is_empty() => return self.shutdown().await,
                Ok(_) => {}
                Err(error) => {
                    // The status error explains why we stopped.
                    // A join failure here would only hide it.
                    _ = self.shutdown().await;
                    return Err(error);
                }
            }
        }
    }

    /// Stops claiming new jobs and waits for active jobs to finish.
    ///
    /// Every worker is joined even if another worker panicked.
    ///
    /// # Errors
    ///
    /// Returns [`RunnerError::JoinWorker`] for the first worker that panicked or was cancelled.
    pub async fn shutdown(self) -> Result<(), Report<RunnerError>> {
        self.shutdown.initiate();

        let mut failure = None;
        for handle in self.handles {
            if let Err(error) = handle.await {
                failure.get_or_insert_with(|| {
                    Report::new(RunnerError::JoinWorker).attach(error.to_string())
                });
            }
        }

        failure.map_or(Ok(()), Err)
    }
}

fn worker_count(workers: usize) -> usize {
    assert!(workers > 0, "at least one background worker is required");
    workers
}

/// Failure while monitoring or stopping a runner.
#[derive(Debug, Error)]
pub enum RunnerError {
    /// Job counts could not be read from the database.
    #[error("failed to inspect the background job table")]
    Inspect,

    /// A spawned worker task panicked or was cancelled.
    #[error("failed to join a background worker")]
    JoinWorker,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "at least one background worker is required")]
    fn rejects_empty_worker_pool() {
        _ = worker_count(0);
    }

    #[test]
    fn scheduled_jobs_keep_a_runner_busy_but_failed_jobs_do_not() {
        let scheduled = JobAggregates {
            scheduled: 1,
            ..JobAggregates::default()
        };
        let failed = JobAggregates {
            failed: 1,
            ..JobAggregates::default()
        };

        assert!(!scheduled.is_empty());
        assert!(failed.is_empty());
    }
}
