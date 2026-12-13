//! The sections of [`Config`](crate::Config).

pub mod background_jobs;
pub mod community;
pub mod database;
pub mod secret;
pub mod server;
pub mod setup;

pub use self::background_jobs::BackgroundJobs;
pub use self::community::{Community, Discord};
pub use self::database::{Database, DatabasePool};
pub use self::secret::Secret;
pub use self::server::{Server, Tls};
pub use self::setup::{InitialSettings, Setup};
