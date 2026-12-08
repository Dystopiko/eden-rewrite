use crate::{discord::snowflake::Snowflake, timestamp::Timestamp};
use diesel::{Selectable, deserialize::Queryable};

/// A Discord guild member stored in Eden's database.
#[derive(Clone, Debug, Eq, PartialEq, Queryable, Selectable)]
#[diesel(check_for_backend(diesel::pg::Pg))]
#[diesel(table_name = eden_database::schema::members)]
pub struct Member {
    /// Unique Discord user ID (snowflake) of the guild member.
    pub discord_user_id: Snowflake,

    /// When the member joined the Discord guild.
    pub joined_at: Timestamp,

    /// Member's Discord username (not server nickname).
    pub name: String,

    /// Discord user ID of the member who invited this user.
    pub invited_by: Option<Snowflake>,

    /// When the member record was last updated.
    pub updated_at: Option<Timestamp>,
}
