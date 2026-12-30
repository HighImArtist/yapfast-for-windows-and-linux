//! Server Tag, from the menu under a Discord server's name: this account can
//! wear the tag the server offers beside its name everywhere.

use super::*;
use crate::chat::ProfileChange;

/// Server Tag's window, while it's open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdoptTag {
    pub server: String,
    /// Discord was asked for it.
    pub saving: bool,
    pub error: Option<String>,
}

impl Application {
    /// Whether this account wears the tag of the server `server`.
    pub fn wears_tag(&self, server: &str) -> bool {
        let guild = discord::parse_server(server).and_then(|guild| guild.parse().ok());
        let Some(snapshot) = self.discord.as_ref() else {
            return false;
        };
        let Some(me) = snapshot.user_id.as_deref() else {
            return false;
        };
        let names = snapshot.names.read();
        names
            .server_tag(me)
            .is_some_and(|tag| tag.guild.is_some() && tag.guild == guild)
    }

    /// Opens the window for a server which offers a tag, or closes it.
    pub(super) fn ask_server_tag(&mut self, server: Option<String>) {
        self.state.adopt_tag =
            server
                .filter(|server| self.server_offers_tag(server))
                .map(|server| AdoptTag {
                    server,
                    saving: false,
                    error: None,
                });
    }

    pub(super) fn server_offers_tag(&self, server: &str) -> bool {
        let mut servers = self.state.servers.iter();
        servers.any(|known| known.id == server && known.tag.is_some())
    }

    pub(super) fn adopt_server_tag(&mut self) -> Vec<Effect> {
        let Some(open) = self.state.adopt_tag.as_ref().filter(|open| !open.saving) else {
            return vec![];
        };
        let Some(guild) = discord::parse_server(&open.server).map(str::to_owned) else {
            return vec![];
        };
        if !self.state.discord_online || self.wears_tag(&open.server) {
            return vec![];
        }
        if let Some(open) = &mut self.state.adopt_tag {
            open.saving = true;
            open.error = None;
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SaveProfile {
                server: None,
                change: Box::new(ProfileChange {
                    primary_server: Some(Some(guild)),
                    ..Default::default()
                }),
            },
        ))]
    }

    /// Discord's answer to a main profile's save, when it was the window's:
    /// it closes, or says why not.
    pub(super) fn tag_adopted(&mut self, result: &Result<(), String>) {
        let Some(open) = self.state.adopt_tag.as_mut().filter(|open| open.saving) else {
            return;
        };
        match result {
            Ok(()) => self.state.adopt_tag = None,
            Err(error) => {
                open.saving = false;
                open.error = Some(error.clone());
            }
        }
    }
}
