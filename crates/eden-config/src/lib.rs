//! Eden's configuration file (`eden.toml`).
//!
//! [`Config`] is the root of the file. Every section has a default, so an empty file is a valid
//! configuration. Loading goes through [`Config::load`] (or [`Config::from_toml`] for a string),
//! which parses the TOML, deserializes it and then validates it. Problems with the file are
//! reported as a [`RenderedDiagnostic`] that points at the offending line:
//!
//! ```text
//! error: Replica database must be read-only
//!   ┌─ eden.toml:3:12
//!   │
//! 3 │ readonly = false
//!   │            ^^^^^ set this to `true`
//! ```
//!
//! [`LiveConfig`] shares one configuration across tasks and notifies subscribers when it changes.
//! [`Config::template`] renders a fully documented example file from the doc comments of the
//! types in [`types`].

mod diagnostic;
mod handle;
mod root;
mod validation;

pub mod types;

pub use self::diagnostic::RenderedDiagnostic;
pub use self::handle::LiveConfig;
pub use self::root::{Config, LoadConfigError};
