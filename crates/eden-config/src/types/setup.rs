use doku::Document;
use serde::Deserialize;

/// Values Eden stores the first time it runs against an empty database.
///
/// Changing them later has no effect, because the stored settings take over.
#[derive(Clone, Debug, Default, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct Setup {
    /// The initial community settings.
    pub settings: InitialSettings,
}

#[derive(Clone, Debug, Deserialize, Document, Eq, PartialEq)]
#[serde(default)]
pub struct InitialSettings {
    /// Whether players who have not linked a Discord account may join the Minecraft server.
    pub allow_guests: bool,
}

impl Default for InitialSettings {
    fn default() -> Self {
        Self { allow_guests: true }
    }
}
