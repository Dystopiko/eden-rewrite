//! Background-job execution.
//!
//! A [`JobWorker`] claims one due job at a time from PostgreSQL, resolves it through
//! [`JobRegistry`], executes it with timeout and panic isolation, then records the outcome.

use eden_database::PgPool;
use eden_model::background::BackgroundJob as JobRow;
use eden_signals::ShutdownSignal;
use erased_report::ErasedReport;
use error_stack::{Report, ResultExt};
use futures_util::FutureExt;
use std::{panic::AssertUnwindSafe, time::Duration};
use thiserror::Error;
use tokio::time::timeout;
use tracing::{Instrument, debug, error, info_span, warn};

use crate::{
    JobRegistry,
    job::{registry::JobDescriptor, retries_exhausted, retry_delay},
};

/// Extra time added to the longest job timeout to get the length of a lease.
///
/// It lets a job that runs until its timeout record its result before another worker reclaims it.
pub(crate) const LEASE_GRACE: Duration = Duration::from_secs(30);

/// Longest `last_error` stored for a failed attempt, in bytes.
const MAX_ERROR_LEN: usize = 4096;

/// Executes registered jobs claimed from the job table.
///
/// A worker handles jobs sequentially. Run several workers to add concurrency.
///
/// Shutdown stops the worker from claiming new jobs, but a job already being run finishes and
/// records its result first.
pub(crate) struct JobWorker<C> {
    context: C,
    keys: Vec<String>,
    lease: Duration,
    poll_interval: Duration,
    pool: PgPool,
    registry: JobRegistry<C>,
    shutdown: ShutdownSignal,
}

/// What to record in the database after an attempt.
#[derive(Debug, PartialEq)]
enum Outcome {
    Complete,
    Retry { delay: Duration, error: String },
    Fail { error: String },
}

impl<C> JobWorker<C>
where
    C: Clone + Send + Sync + 'static,
{
    pub(crate) fn new(
        context: C,
        pool: PgPool,
        registry: JobRegistry<C>,
        keys: Vec<String>,
        poll_interval: Duration,
        shutdown: ShutdownSignal,
    ) -> Self {
        let lease = registry.max_timeout(&keys) + LEASE_GRACE;

        Self {
            context,
            keys,
            lease,
            poll_interval,
            pool,
            registry,
            shutdown,
        }
    }

    /// Processes jobs until shutdown.
    ///
    /// A database failure does not stop the worker. It waits for the next poll and tries again.
    pub(crate) async fn run(self) {
        while !self.shutdown.is_initiated() {
            match self.claim().await {
                Ok(Some(job)) => self.handle(job).await,
                Ok(None) => self.wait_for_next_poll().await,
                Err(error) => {
                    warn!(?error, "failed to claim a background job");
                    self.wait_for_next_poll().await;
                }
            }
        }
    }

    async fn claim(&self) -> Result<Option<JobRow>, Report<DatabaseError>> {
        let keys = self.keys.iter().map(String::as_str).collect::<Vec<_>>();
        let mut conn = self
            .pool
            .get()
            .await
            .change_context(DatabaseError::Connect)?;

        JobRow::claim_next(&mut conn, &keys, self.lease)
            .await
            .change_context(DatabaseError::Query)
    }

    async fn wait_for_next_poll(&self) {
        tokio::select! {
            () = tokio::time::sleep(self.poll_interval) => {}
            () = self.shutdown.wait() => {}
        }
    }

    async fn handle(&self, job: JobRow) {
        let span = info_span!(
            "job.run",
            job.id = %job.id,
            job.queue = %job.queue,
            job.type = %job.job_type,
            job.attempts = job.attempts,
        );

        async {
            let outcome = self.run_job(&job).await;
            self.record(&job, outcome).await;
        }
        .instrument(span)
        .await;
    }

    async fn run_job(&self, job: &JobRow) -> Outcome {
        let key = format!("{}.{}", job.queue, job.job_type);
        let Some(descriptor) = self.registry.get(&key) else {
            error!("failing background job of an unregistered type");
            return Outcome::Fail {
                error: format!("job type {key:?} is not registered"),
            };
        };

        // Every claim counts as an attempt, so a job that keeps crashing its worker runs out of
        // retries even though no attempt ever recorded a result.
        if retries_exhausted(job.attempts.saturating_sub(1), descriptor.max_retries) {
            error!("failing background job that exhausted its retries without a recorded result");
            return Outcome::Fail {
                error: "exceeded its retries after abandoned attempts".into(),
            };
        }

        let future = match descriptor.decode(self.context.clone(), job.payload.clone()) {
            Ok(future) => future,
            Err(error) => {
                warn!(?error, "failing background job with an invalid payload");
                return Outcome::Fail {
                    error: format!("invalid payload: {error}"),
                };
            }
        };

        match execute(future, descriptor.timeout).await {
            Ok(()) => {
                debug!("background job completed");
                Outcome::Complete
            }
            Err(error) => failure_outcome(job.attempts, descriptor, &error),
        }
    }

    async fn record(&self, job: &JobRow, outcome: Outcome) {
        match self.try_record(job, outcome).await {
            Ok(true) => {}
            Ok(false) => {
                warn!("dropping the result of a background job that another worker claimed");
            }
            // The lease expires and the job is attempted again. Delivery is at least once.
            Err(error) => warn!(?error, "failed to record the result of a background job"),
        }
    }

    async fn try_record(
        &self,
        job: &JobRow,
        outcome: Outcome,
    ) -> Result<bool, Report<DatabaseError>> {
        let (id, attempts) = (job.id, job.attempts);
        let mut conn = self
            .pool
            .get()
            .await
            .change_context(DatabaseError::Connect)?;

        let result = match outcome {
            Outcome::Complete => JobRow::complete(&mut conn, id, attempts).await,
            Outcome::Retry { delay, error } => {
                JobRow::retry(&mut conn, id, attempts, delay, &error).await
            }
            Outcome::Fail { error } => JobRow::fail(&mut conn, id, attempts, &error).await,
        };

        result.change_context(DatabaseError::Query)
    }
}

/// Failure while querying the job table from a worker.
#[derive(Debug, Error)]
pub(crate) enum DatabaseError {
    #[error("failed to get a database connection")]
    Connect,

    #[error("failed to query background jobs")]
    Query,
}

fn failure_outcome<C>(
    attempts: i32,
    descriptor: &JobDescriptor<C>,
    error: &ErasedReport,
) -> Outcome {
    let message = truncate(format!("{error:?}"), MAX_ERROR_LEN);

    if retries_exhausted(attempts, descriptor.max_retries) {
        error!(?error, "background job exhausted its retries");
        Outcome::Fail { error: message }
    } else {
        warn!(?error, "background job failed and will be retried");
        Outcome::Retry {
            delay: retry_delay(descriptor.retry_delay, attempts),
            error: message,
        }
    }
}

async fn execute(
    future: crate::job::JobFuture,
    timeout_after: Duration,
) -> Result<(), ErasedReport> {
    match timeout(timeout_after, AssertUnwindSafe(future).catch_unwind()).await {
        Ok(Ok(result)) => result,
        Ok(Err(payload)) => Err(panic_report(payload)),
        Err(_) => Err(ErasedReport::new_from(JobTimedOut)),
    }
}

fn truncate(mut message: String, max_len: usize) -> String {
    if message.len() > max_len {
        let end = (0..=max_len)
            .rev()
            .find(|&end| message.is_char_boundary(end))
            .unwrap_or(0);
        message.truncate(end);
    }
    message
}

#[derive(Debug, Error)]
#[error("background job timed out")]
struct JobTimedOut;

#[derive(Debug, Error)]
#[error("background job panicked")]
struct JobPanicked;

fn panic_report(payload: Box<dyn std::any::Any + Send + 'static>) -> ErasedReport {
    let cause = payload
        .downcast_ref::<&'static str>()
        .map(ToString::to_string)
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<unknown>".into());

    ErasedReport::new_from(JobPanicked).attach(format!("panic cause: {cause}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_on_a_character_boundary() {
        assert_eq!(truncate("abcdef".into(), 3), "abc");
        assert_eq!(truncate("ab".into(), 3), "ab");
        // "é" takes two bytes, so cutting at byte 2 would split it.
        assert_eq!(truncate("aéb".into(), 2), "a");
    }
}
