use doku::Document;
use serde::Deserialize;
use std::num::NonZeroU32;

use crate::{
    diagnostic::{RenderedDiagnostic, SourceContext},
    types::Secret,
    validation::Validate,
};

/// Connection settings for Eden's PostgreSQL database.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Database {
    /// The pool for reads and writes. It always sees the latest data.
    pub primary: DatabasePool,

    /// An optional pool for read-heavy work. It must be marked `readonly`.
    #[doku(as = "Option<DatabasePool>")]
    pub replica: Option<DatabasePool>,

    /// Timeouts shared by the primary and the replica.
    #[serde(flatten)]
    pub common: Common,
}

impl Default for Database {
    fn default() -> Self {
        Self {
            primary: DatabasePool {
                url: Secret::new("postgres://eden:eden@localhost:5432/eden"),
                max_connections: DatabasePool::DEFAULT_MAX_CONNECTIONS,
                readonly: false,
            },
            replica: None,
            common: Common::default(),
        }
    }
}

impl Validate for Database {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        if self.primary.readonly {
            ctx.error(
                &["database", "primary", "readonly"],
                "The primary database must be writable",
            )
            .emit()?;
        }

        if self.replica.as_ref().is_some_and(|pool| !pool.readonly) {
            ctx.error(
                &["database", "replica", "readonly"],
                "The replica database must be read-only",
            )
            .with_note("Set `readonly = true` so Eden never writes to the replica")
            .emit()?;
        }
        Ok(())
    }
}

/// One pool of connections to a PostgreSQL server.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
pub struct DatabasePool {
    /// The connection URL of the database.
    #[doku(
        as = "String",
        example = "postgres://user:password@localhost:5432/eden"
    )]
    pub url: Secret,

    /// The most connections the pool opens at once.
    ///
    /// Keep the sum over all pools below PostgreSQL's own `max_connections`.
    #[serde(default = "DatabasePool::default_max_connections")]
    #[doku(as = "u32", example = "3")]
    pub max_connections: NonZeroU32,

    /// Whether Eden must treat this pool as read-only. Required for the replica.
    #[serde(default)]
    pub readonly: bool,
}

impl DatabasePool {
    const DEFAULT_MAX_CONNECTIONS: NonZeroU32 = NonZeroU32::new(3).unwrap();

    fn default_max_connections() -> NonZeroU32 {
        Self::DEFAULT_MAX_CONNECTIONS
    }
}

/// Timeouts that apply to every pool.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Common {
    /// Seconds to wait for a new connection to be established.
    #[doku(example = "5")]
    pub connect_timeout_secs: u64,

    /// Seconds a single SQL statement may run before PostgreSQL cancels it.
    #[doku(example = "15")]
    pub statement_timeout_secs: u64,
}

impl Default for Common {
    fn default() -> Self {
        Self {
            connect_timeout_secs: 5,
            statement_timeout_secs: 15,
        }
    }
}
