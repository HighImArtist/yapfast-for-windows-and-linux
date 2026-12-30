//! Asking someone in a Discord voice channel to stream the game they play:
//! a message in its chat which Discord shows as a Stream Request, with a
//! button that starts the stream for whoever it asks.

use super::*;
use crate::chat::{ActivityKind, Permission, RequestedGame};
use yapfast_discord::ready::permission::STREAM;

/// How long someone can't be asked again, as Discord's client has it.
const AGAIN: u64 = 30_000;
/// How long a request can be answered, in milliseconds, likewise.
const ANSWERABLE: u64 = 10 * 60_000;

/// Ask to Stream in someone's menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamAsk {
    /// The game they play.
    pub game: String,
    /// Why it can't be asked now, in place of asking.
    pub refusal: Option<&'static str>,
}

/// What the button of a Stream Request does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamAnswer {
    /// Starts the stream.
    Stream,
    /// Nothing, for the reason it shows.
    Refused(&'static str),
}

impl Application {
    /// The game someone in the voice channel `place` can be asked to stream:
    /// played on a computer, while they don't stream, where they may and
    /// this account may write.
    fn game_to_stream(&self, place: &str, user: &str) -> Option<&chat::Activity> {
        let (server, channel, me) = self.discord_place(place)?;
        let channel = server.channel(channel?).filter(|channel| !channel.stage)?;
        if user == me
            || self.voice_person(place, user)?.streaming
            || !self.may(place, Permission::SendMessages)
        {
            return None;
        }
        let roles = self.member_roles(place, user);
        if server.channel_permissions(channel.channel, user, &roles) & STREAM == 0 {
            return None;
        }
        self.state.doing(user).find(|activity| {
            activity.kind == ActivityKind::Playing
                && activity.console.is_none()
                && activity.application_id.is_some()
        })
    }

    /// Ask to Stream in the menu of someone in the voice channel `place`;
    /// none when Discord's client doesn't offer it.
    pub fn stream_ask(&self, place: &str, user: &str) -> Option<StreamAsk> {
        let state = &self.state;
        let game = self.game_to_stream(place, user)?.name.to_string();
        let asked = state.stream_asked.get(user);
        let refusal = if asked.is_some_and(|until| crate::clock::now_ms() < *until) {
            Some(crate::i18n::tr("Request sent too recently"))
        } else if state.voice.room.as_deref() != Some(place) {
            Some(crate::i18n::tr("Not in voice channel"))
        } else {
            None
        };
        Some(StreamAsk { game, refusal })
    }

    pub(super) fn ask_to_stream(&mut self, user: String) -> Vec<Effect> {
        let Some(room) = self.state.voice.room.clone() else {
            return vec![];
        };
        if self
            .stream_ask(&room, &user)
            .is_none_or(|ask| ask.refusal.is_some())
        {
            return vec![];
        }
        let text = |text: &Option<Box<str>>| text.as_deref().map(str::to_owned);
        let Some(game) = self.game_to_stream(&room, &user).and_then(|activity| {
            Some(yapfast_discord::api::GameAsked {
                application: text(&activity.application_id)?,
                session: text(&activity.session_id),
                party: text(&activity.party_id),
            })
        }) else {
            return vec![];
        };
        let now = crate::clock::now_ms();
        let asked = &mut self.state.stream_asked;
        asked.retain(|_, until| now < *until);
        asked.insert(user.clone(), now + AGAIN);
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::AskToStream { room, user, game },
        ))]
    }
}

impl AppState {
    /// What someone's activities are, wherever this account sees them.
    pub(super) fn doing(&self, user: &str) -> impl Iterator<Item = &chat::Activity> {
        let member = self
            .members
            .iter()
            .flatten()
            .flat_map(|members| members.iter())
            .filter(move |member| member.id == user)
            .flat_map(|member| member.activities.iter());
        let friend = self
            .friends
            .iter()
            .filter(move |friend| friend.id == user)
            .flat_map(|friend| friend.activities.iter());
        let direct = self
            .rooms
            .iter()
            .filter(move |room| room.direct && room.person.as_deref() == Some(user))
            .flat_map(|room| room.activities.iter());
        member.chain(friend).chain(direct)
    }

    /// What the button of a Stream Request sent in `room` at `sent`, in
    /// Unix seconds, does at `now`: Discord's client gives the first reason
    /// that holds.
    pub fn stream_answer(
        &self,
        room: &str,
        game: &RequestedGame,
        sent: u64,
        now: u64,
    ) -> StreamAnswer {
        use crate::i18n::tr;
        let runs = self
            .discord_activities
            .iter()
            .any(|activity| activity.application_id.as_deref() == Some(&*game.application))
            || self
                .discord_playing
                .as_ref()
                .is_some_and(|playing| playing.name == game.name);
        if (now.saturating_sub(sent)) * 1000 >= ANSWERABLE {
            StreamAnswer::Refused(tr("Request expired"))
        } else if self.voice.sharing.is_some() {
            StreamAnswer::Refused(tr("Already streaming"))
        } else if self.voice.room.as_deref() != Some(room) {
            StreamAnswer::Refused(tr("Not in voice channel"))
        } else if !runs {
            StreamAnswer::Refused(tr("Not running game"))
        } else {
            StreamAnswer::Stream
        }
    }
}
