use doku::Document;
use serde::Deserialize;

use crate::{
    diagnostic::{RenderedDiagnostic, SourceContext},
    validation::Validate,
};

mod discord;

pub use self::discord::{Discord, Ids};

/// The community that Eden bridges between its Discord guild and Minecraft server.
#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Community {
    /// The name that Eden uses to refer to the community in its messages.
    ///
    /// Eden never writes a community name anywhere else, so set this to your own.
    #[doku(example = "Dystopia")]
    pub alias: String,

    /// The community's Discord guild.
    ///
    /// Without this table the Discord bot is disabled and Discord events are not processed.
    #[doku(as = "Option<Discord>")]
    pub discord: Option<Discord>,
}

impl Default for Community {
    fn default() -> Self {
        Self {
            alias: "Dystopia".into(),
            discord: None,
        }
    }
}

impl Validate for Community {
    fn validate(&self, ctx: &SourceContext<'_>) -> Result<(), RenderedDiagnostic> {
        if self.alias.trim().is_empty() {
            ctx.error(
                &["community", "alias"],
                "The community alias must not be blank",
            )
            .emit()?;
        }
        self.discord.validate(ctx)
    }
}
