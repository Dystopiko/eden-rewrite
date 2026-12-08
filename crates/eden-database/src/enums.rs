use diesel_derive_enum::DbEnum;

/// The verification mechanism used to complete an account-linking challenge.
#[derive(Clone, Copy, DbEnum, Debug, Eq, PartialEq)]
#[ExistingTypePath = "crate::schema::sql_types::ChallengeMethodEnum"]
#[DbValueStyle = "snake_case"]
pub enum ChallengeMethod {
    /// OAuth2 verification flow.
    ///
    /// Used for Java Edition players and Bedrock players who choose `Web Link`.
    /// When this is set, `mc_link_challenges.hashed_code` must be null.
    OAuth,

    /// Color challenge code verification flow.
    ///
    /// Used for Bedrock players who choose `Link by code`.
    Code,
}

/// Lifecycle status of an account-linking challenge.
#[derive(Clone, Copy, DbEnum, Debug, Default, Eq, PartialEq)]
#[ExistingTypePath = "crate::schema::sql_types::ChallengeStatusEnum"]
#[DbValueStyle = "snake_case"]
pub enum ChallengeStatus {
    /// The challenge was cancelled or superseded by a newer request.
    Cancelled,

    /// The challenge is active and awaiting verification.
    #[default]
    InProgress,

    /// The challenge succeeded and the account is linked.
    Done,
}

/// Minecraft client edition of a player account.
#[derive(Clone, Copy, DbEnum, Debug, Eq, Hash, PartialEq)]
#[ExistingTypePath = "crate::schema::sql_types::McEditionEnum"]
#[DbValueStyle = "snake_case"]
pub enum McEdition {
    /// Minecraft: Java Edition.
    Java,

    /// Minecraft: Bedrock Edition.
    Bedrock,
}

/// Lifecycle status of a stored background job.
///
/// A job that is currently running is still [`Pending`](BackgroundJobStatus::Pending).
#[derive(Clone, Copy, DbEnum, Debug, Default, Eq, PartialEq)]
#[ExistingTypePath = "crate::schema::sql_types::BackgroundJobStatusEnum"]
#[DbValueStyle = "snake_case"]
pub enum BackgroundJobStatus {
    /// The job has been successfully scheduled, therefore it waits
    /// for a worker to run after its `run_at`.
    #[default]
    Scheduled,

    /// The job is in work-in-progress.
    Running,

    /// The job is successfully completed, and therefore marked as completed.
    Completed,

    /// The job gave up after an error or exhausted its retries and is kept for inspection.
    Failed,
}
