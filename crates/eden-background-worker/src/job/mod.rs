use erased_report::ErasedReport;
use serde::{Serialize, de::DeserializeOwned};
use std::time::Duration;

pub mod registry;
pub use self::registry::JobRegistry;

pub(crate) use self::registry::JobFuture;

/// A background job stored in PostgreSQL and executed by worker instances asynchronously.
///
/// Implementors define a unique [`TYPE`](BackgroundJob::TYPE) within a queue, execution behavior,
/// timeout, and retry policy.
///
/// # Example
///
/// ```rust
/// use eden_background_worker::BackgroundJob;
/// use erased_report::ErasedReport;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Deserialize, Serialize)]
/// struct CleanupSessions {
///     older_than_hours: u64,
/// }
///
/// impl BackgroundJob for CleanupSessions {
///     const TYPE: &str = "cleanup_sessions";
///     type Context = ();
///
///     async fn run(&self, _ctx: ()) -> Result<(), ErasedReport> {
///         // cleanup logic here
///         Ok(())
///     }
/// }
/// ```
pub trait BackgroundJob: DeserializeOwned + Serialize + Send + Sync + 'static {
    /// An identifier that uniquely identifies this job type within its queue.
    ///
    /// The value of a job identifier must be the following:
    /// 1. All characters have a count of 1 to 64
    /// 2. All characters must be in lowercase ASCII letters, digits and underscores.
    ///
    /// If any of these is not met, registering or enqueueing a job will trigger a panic.
    const TYPE: &'static str;

    /// A logical queue that allows a specific set of jobs to be executed in a given
    /// time, to minimize the congestion of other jobs that may overhelm the worker
    /// if it were to be a singular queue.
    ///
    /// It follows the same naming rules as [`BackgroundJob::TYPE`].
    const QUEUE: &'static str = DEFAULT_QUEUE;

    /// Priority of this job. Workers claim jobs with a higher priority first.
    const PRIORITY: i16 = 0;

    /// How long a single execution attempt may run before it is considered timed out.
    ///
    /// A timed-out attempt counts as a failure and is retried like one.
    const TIMEOUT: Duration = DEFAULT_TIMEOUT;

    /// How many times a failing job can be retried before it is given up.
    ///
    /// The job runs at most `MAX_RETRIES + 1` times. `None` disables the retry limit entirely.
    const MAX_RETRIES: Option<u16> = Some(DEFAULT_MAX_RETRIES);

    /// Delay before the first retry of a failed attempt.
    ///
    /// The delay doubles after every further failure, up to [`MAX_RETRY_DELAY`].
    const RETRY_DELAY: Duration = DEFAULT_RETRY_DELAY;

    /// Shared state passed into every execution of this job.
    type Context: Clone + Send + Sync + 'static;

    /// Runs the work this job performs.
    ///
    /// Returning an error or panicking fails the attempt. The worker then retries the job
    /// according to [`MAX_RETRIES`](BackgroundJob::MAX_RETRIES) and
    /// [`RETRY_DELAY`](BackgroundJob::RETRY_DELAY).
    fn run(&self, context: Self::Context) -> impl Future<Output = Result<(), ErasedReport>> + Send;
}

/// Queue used by jobs that do not select one explicitly.
pub const DEFAULT_QUEUE: &str = "default";

/// Default number of retries after the first attempt.
pub const DEFAULT_MAX_RETRIES: u16 = 5;

/// Default execution timeout for one attempt.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_mins(10);

/// Default delay before the first retry of a failed job.
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(30);

/// Longest delay between two attempts of the same job, whatever its backoff would otherwise be.
pub const MAX_RETRY_DELAY: Duration = Duration::from_hours(1);

/// Longest queue or job type name, matching the width of the database columns.
const MAX_NAME_LEN: usize = 64;

/// Returns the key that identifies a job type in a registry and in the database queries.
///
/// # Panics
///
/// Panics if `queue` or `job_type` is not a valid job name.
pub(crate) fn compute_job_key(queue: &str, job_type: &str) -> String {
    assert_job_key(queue, job_type);
    format!("{queue}.{job_type}")
}

/// Panics if `queue` or `job_type` is not a valid job name.
pub(crate) fn assert_job_key(queue: &str, job_type: &str) {
    assert_job_name("job queue", queue);
    assert_job_name("job type", job_type);
}

/// Returns the delay before the retry that follows the failed attempt number `attempts`.
///
/// The delay starts at `base` and doubles with each attempt, up to [`MAX_RETRY_DELAY`].
pub(crate) fn retry_delay(base: Duration, attempts: i32) -> Duration {
    let doublings = u32::try_from(attempts.saturating_sub(1)).unwrap_or(0);
    base.saturating_mul(2u32.saturating_pow(doublings))
        .min(MAX_RETRY_DELAY)
}

/// Returns whether attempt number `attempts` was the last one the job may make.
pub(crate) fn retries_exhausted(attempts: i32, max_retries: Option<u16>) -> bool {
    max_retries.is_some_and(|max_retries| i64::from(attempts) > i64::from(max_retries))
}

fn assert_job_name(label: &str, name: &str) {
    let valid = (!name.is_empty() && name.len() <= MAX_NAME_LEN)
        && name.bytes().all(is_valid_job_character);

    assert!(
        valid,
        "{label} {name:?} must be 1 to {MAX_NAME_LEN} bytes of \
        lowercase letters, digits, or underscores"
    );
}

fn is_valid_job_character(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn joins_queue_and_type() {
        assert_eq!(
            compute_job_key("notifications", "send_direct_message"),
            "notifications.send_direct_message"
        );
    }

    #[test]
    #[should_panic(expected = "job queue \"email.priority\" must be")]
    fn rejects_dots_in_queue_name() {
        _ = compute_job_key("email.priority", "send");
    }

    #[test]
    #[should_panic(expected = "job type \"Send\" must be")]
    fn rejects_uppercase_job_type() {
        _ = compute_job_key("email", "Send");
    }

    #[test]
    #[should_panic(expected = "job type \"\" must be")]
    fn rejects_empty_job_type() {
        _ = compute_job_key("email", "");
    }

    #[test]
    #[should_panic(expected = "must be")]
    fn rejects_names_longer_than_the_column() {
        _ = compute_job_key("email", &"a".repeat(MAX_NAME_LEN + 1));
    }

    #[test]
    fn retry_delay_doubles_until_the_cap() {
        let base = Duration::from_secs(30);
        assert_eq!(retry_delay(base, 1), Duration::from_secs(30));
        assert_eq!(retry_delay(base, 2), Duration::from_secs(60));
        assert_eq!(retry_delay(base, 3), Duration::from_secs(120));
        assert_eq!(retry_delay(base, 20), MAX_RETRY_DELAY);
        assert_eq!(retry_delay(base, i32::MAX), MAX_RETRY_DELAY);
    }

    #[test]
    fn retries_include_the_first_attempt() {
        assert!(!retries_exhausted(1, Some(1)));
        assert!(retries_exhausted(2, Some(1)));
        assert!(retries_exhausted(1, Some(0)));
        assert!(!retries_exhausted(i32::MAX, None));
    }
}
