use doku::Document;
use serde::Deserialize;

use crate::{
    diagnostic::{RenderedDiagnostic, SourceContext},
    validation::Validate,
};

/// Configuration for the background job worker pool.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct BackgroundJobs {
    /// Whether this process runs background jobs.
    ///
    /// When `false`, no worker starts and queued jobs wait for another process to run them.
    pub enabled: bool,

    /// How many jobs run at the same time. Must be at least 1.
    ///
    /// The database pool needs at least as many connections as workers.
    #[doku(example = "1")]
    pub workers: usize,
}

impl Default for BackgroundJobs {
    fn default() -> Self {
        Self {
            enabled: true,
            workers: 1,
        }
    }
}

impl Validate for BackgroundJobs {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        if self.workers == 0 {
            ctx.error(
                &["background_jobs", "workers"],
                "`workers` must be at least 1",
            )
            .with_note(
                "To stop running jobs in this process, set `background_jobs.enabled` to false",
            )
            .emit()?;
        }
        Ok(())
    }
}
