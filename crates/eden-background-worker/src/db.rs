//! Bridges the synchronous Diesel connection pool into async code.

use diesel::PgConnection;
use diesel::r2d2::{ConnectionManager, Pool};
use error_stack::{Report, ResultExt};
use thiserror::Error;

/// Pool of PostgreSQL connections shared by the workers of a [`Runner`](crate::Runner).
///
/// Every worker holds at most one connection at a time, and only while it runs a query.
pub type PgPool = Pool<ConnectionManager<PgConnection>>;

/// Failure while querying the job table from a worker.
#[derive(Debug, Error)]
pub(crate) enum DatabaseError {
    #[error("failed to get a database connection")]
    Connect,

    #[error("failed to query background jobs")]
    Query,

    #[error("database task did not finish")]
    Join,
}

/// Runs `query` on a pooled connection on the blocking thread pool.
pub(crate) async fn run_query<T, F>(pool: &PgPool, query: F) -> Result<T, Report<DatabaseError>>
where
    T: Send + 'static,
    F: FnOnce(&mut PgConnection) -> diesel::QueryResult<T> + Send + 'static,
{
    let pool = pool.clone();
    tokio::task::spawn_blocking(move || {
        let mut conn = pool.get().change_context(DatabaseError::Connect)?;
        query(&mut conn).change_context(DatabaseError::Query)
    })
    .await
    .change_context(DatabaseError::Join)?
}
