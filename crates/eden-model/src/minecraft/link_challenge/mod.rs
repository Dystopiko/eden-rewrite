pub mod code;
pub use self::code::{ChallengeCode, HashedChallengeCode};

use crate::timestamp::Timestamp;
use diesel::{Selectable, deserialize::Queryable};
use eden_database::enums::{ChallengeMethod, ChallengeStatus, McEdition};
use ipnet::IpNet;
use uuid::Uuid;

/// An active or historical Minecraft account-linking challenge.
#[derive(Clone, Debug, Eq, PartialEq, Queryable, Selectable)]
#[diesel(check_for_backend(diesel::pg::Pg))]
#[diesel(table_name = eden_database::schema::mc_link_challenges)]
pub struct McLinkChallenge {
    /// Unique identifier for the linking challenge.
    pub id: Uuid,

    /// When the challenge was created.
    pub created_at: Timestamp,

    /// Verification method selected for this challenge.
    pub method: ChallengeMethod,

    /// When this challenge expires (10 minutes after creation by default).
    pub expires_at: Timestamp,

    /// Domain-separated SHA-256 hash of the challenge code.
    ///
    /// # Database Constraint (`check_hashed_code_by_method`)
    ///
    /// - Must be `Some` when `method` is [`ChallengeMethod::Code`] and `status` is [`ChallengeStatus::InProgress`].
    /// - Must be `None` when `method` is [`ChallengeMethod::OAuth`], or once the challenge is
    ///   completed ([`ChallengeStatus::Done`]) or cancelled ([`ChallengeStatus::Cancelled`]).
    pub hashed_code: Option<String>,

    /// Minecraft UUID of the player linking their account.
    pub player_uuid: Uuid,

    /// In-game username when the challenge started.
    pub username: String,

    /// Minecraft edition of the player (Java or Bedrock).
    pub edition: McEdition,

    /// Client IP address when the challenge started.
    pub ip_address: IpNet,

    /// Current status of the challenge.
    pub status: ChallengeStatus,

    /// When the challenge was last updated, if it has been modified.
    pub updated_at: Option<Timestamp>,
}
