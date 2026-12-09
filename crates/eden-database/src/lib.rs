use diesel_async::{AsyncPgConnection, pooled_connection::deadpool::Pool};

pub mod enums;
pub mod functions;
pub mod schema;

/// Preferred database pool for Eden system.
pub type PgPool = Pool<AsyncPgConnection>;
