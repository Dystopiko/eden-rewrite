use doku::Document;
use eden_env_vars::var_parsed;
use error_stack::{Report, ResultExt};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::{
    diagnostic::{self, RenderedDiagnostic, SourceContext},
    types::{BackgroundJobs, Community, Database, Server, Setup},
    validation::Validate,
};

/// Everything Eden reads from `eden.toml`.
///
/// Every section is optional. Omitted sections use their defaults, except `server`: leaving it
/// out turns the API server off.
#[derive(Clone, Debug, Default, Deserialize, Document, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Background job processing.
    ///
    /// Controls the worker pool that runs asynchronous jobs. It is enabled by default with a
    /// single worker.
    pub background_jobs: BackgroundJobs,

    /// The community that this Eden instance serves, and its Discord guild.
    pub community: Community,

    /// Eden's PostgreSQL connections.
    ///
    /// Eden needs a primary connection and can use an optional read replica.
    pub database: Database,

    /// The Eden API server, used by the Minecraft server and other services.
    ///
    /// Omit this section to disable the API server entirely.
    #[doku(as = "Option<Server>")]
    pub server: Option<Server>,

    /// Defaults applied when Eden is set up for the first time.
    pub setup: Setup,
}

impl Config {
    /// The name of the configuration file that [`Config::find`] looks for in the
    /// current directory and its parents.
    pub const FILE_NAME: &str = "eden.toml";

    const SYSTEM_PATH: &str = "/etc/eden/config.toml";

    /// Reads and validates the configuration file at `path`.
    ///
    /// When the file is malformed, the report holds a [`RenderedDiagnostic`] that you can
    /// retrieve with [`Report::downcast_ref`].
    pub fn load(path: &Path) -> Result<Self, Report<LoadConfigError>> {
        let source = std::fs::read_to_string(path)
            .change_context(LoadConfigError)
            .attach_with(|| format!("could not read {}", path.display()))?;

        Self::from_toml(&source, path).change_context(LoadConfigError)
    }

    /// Parses and validates `source`. `path` is only used to label diagnostics.
    pub fn from_toml(source: &str, path: &Path) -> Result<Self, RenderedDiagnostic> {
        let document = diagnostic::parse_document(source, path)?;
        let config: Self = diagnostic::deserialize(&document, path)?;

        config.validate(&SourceContext::new(&document, path))?;
        Ok(config)
    }

    /// Renders a documented `eden.toml` from the doc comments of every field.
    #[must_use]
    pub fn template() -> String {
        use doku::toml::{AutoComments, DocComments, Formatting, Layout, Spacing, ValuesStyle};

        doku::to_toml_fmt::<Self>(&Formatting {
            auto_comments: AutoComments {
                array_size: false,
                optional: false,
            },
            doc_comments: DocComments::Visible,
            layout: Layout::OneColumn,
            spacing: Spacing {
                lines_between_scalar_field_comments: 1,
                lines_between_scalar_fields: 0,
                lines_between_tables: 0,
            },
            values_style: ValuesStyle::Field,
            ..Default::default()
        })
    }

    /// Looks for the configuration file in this order:
    ///
    /// 1. The path in the `EDEN_SETTINGS` or `EDEN_CONFIG_FILE` environment variable.
    /// 2. `/etc/eden/config.toml`.
    /// 3. `eden.toml` in the current directory or the closest parent that has one.
    #[must_use]
    pub fn find() -> Option<PathBuf> {
        let from_env = var_parsed::<PathBuf>("EDEN_SETTINGS")
            .ok()
            .flatten()
            .or_else(|| var_parsed("EDEN_CONFIG_FILE").ok().flatten());

        if from_env.is_some() {
            return from_env;
        }

        let system = Path::new(Self::SYSTEM_PATH);
        if system.is_file() {
            return Some(system.to_path_buf());
        }

        let current = std::env::current_dir().ok()?;
        current
            .ancestors()
            .map(|dir| dir.join(Self::FILE_NAME))
            .find(|candidate| candidate.is_file())
    }
}

impl Validate for Config {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        self.background_jobs.validate(ctx)?;
        self.community.validate(ctx)?;
        self.database.validate(ctx)?;
        self.server.validate(ctx)?;
        Ok(())
    }
}

/// Eden could not load its configuration file.
#[derive(Debug, Error)]
#[error("failed to load Eden configuration")]
pub struct LoadConfigError;
