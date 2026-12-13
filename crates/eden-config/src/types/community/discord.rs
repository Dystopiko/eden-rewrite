use doku::Document;
use serde::Deserialize;
use twilight_model::id::{
    Id,
    marker::{ChannelMarker, GuildMarker, RoleMarker},
};

use crate::{
    diagnostic::{RenderedDiagnostic, SourceContext},
    types::Secret,
    validation::Validate,
};

/// How Eden connects to the community's Discord guild.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
pub struct Discord {
    /// The bot's authorization token.
    ///
    /// Create the bot and copy its token at <https://discord.com/developers/applications>.
    #[doku(as = "String", example = "<INSERT BOT TOKEN HERE>")]
    pub token: Secret,

    /// The ID of the community's guild.
    ///
    /// Enable Developer Mode in Discord's settings, then right-click the server and choose
    /// "Copy Server ID".
    #[doku(as = "String", example = "1")]
    pub guild_id: Id<GuildMarker>,

    /// Channels and roles that Eden should use.
    #[serde(default)]
    pub ids: Ids,
}

/// Discord channels and roles that Eden should use.
#[derive(Clone, Debug, Default, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Ids {
    /// The channel that receives urgent alerts.
    #[doku(as = "Option<String>")]
    pub alert_channel: Option<Id<ChannelMarker>>,

    /// The role of contributors. Holders are registered automatically.
    #[doku(as = "Option<String>")]
    pub contributor: Option<Id<RoleMarker>>,

    /// The role of members. Holders are registered automatically.
    #[doku(as = "Option<String>")]
    pub member: Option<Id<RoleMarker>>,
}

impl Validate for Discord {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        let token = self.token.expose();
        let is_well_formed = token
            .chars()
            .all(|c| c.is_ascii() && !c.is_whitespace() && !c.is_control());

        if token.is_empty() || !is_well_formed {
            let note = if token.is_empty() {
                "The token must not be empty"
            } else {
                "The token must be ASCII with no whitespace"
            };
            ctx.error(
                &["community", "discord", "token"],
                "Invalid Discord bot token",
            )
            .with_note(note)
            .with_note("Get your bot token at https://discord.com/developers/applications")
            .emit()?;
        }
        Ok(())
    }
}
