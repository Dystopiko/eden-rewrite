use erased_report::ErasedReport;
use futures_util::FutureExt;
use std::{any::Any, panic::AssertUnwindSafe, time::Duration};
use thiserror::Error;
use tokio::time::timeout;

use crate::job::JobFuture;

/// Runs a job's future, turning a timeout or a panic into an error like any other failure.
pub(super) async fn execute(
    future: JobFuture,
    timeout_after: Duration,
) -> Result<(), ErasedReport> {
    match timeout(timeout_after, AssertUnwindSafe(future).catch_unwind()).await {
        Ok(Ok(result)) => result,
        Ok(Err(payload)) => Err(panic_report(payload)),
        Err(_) => Err(ErasedReport::new_from(JobTimedOut)),
    }
}

fn panic_report(payload: Box<dyn Any + Send + 'static>) -> ErasedReport {
    // `panic!` with a literal message carries a `&str`, and a formatted one carries a `String`.
    let cause = payload
        .downcast_ref::<&'static str>()
        .map(ToString::to_string)
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<unknown>".into());

    ErasedReport::new_from(JobPanicked).attach(format!("panic cause: {cause}"))
}

#[derive(Debug, Error)]
#[error("background job timed out")]
struct JobTimedOut;

#[derive(Debug, Error)]
#[error("background job panicked")]
struct JobPanicked;
