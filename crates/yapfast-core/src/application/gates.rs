//! What stands in place of a Discord channel until this account agrees to
//! see it, as in Discord's client: a channel marked as holding spoilers, one
//! by one, and an age-restricted one, for its whole server at once. What was
//! agreed to is kept on this device.

use super::*;
use crate::network::Network;

/// What a channel waits behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateKind {
    /// It may hold spoilers.
    Spoiler,
    /// It's age-restricted, or its server is.
    AdultChannel,
    AdultServer,
    /// It's age-restricted, and Discord doesn't let this account see such
    /// channels: nothing to agree to.
    TooYoung,
}

/// The gate before a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    pub kind: GateKind,
    /// The room whose name it shows: the channel, or the one its thread is
    /// in.
    pub place: String,
    /// What agreeing to it is kept as.
    key: String,
}

impl Application {
    fn gate_key(&self, kind: &str, id: &str) -> String {
        let me = self.state.discord_user.as_deref().unwrap_or_default();
        format!("{me}/{kind}/{id}")
    }

    /// Whether Discord lets this account see age-restricted channels; true
    /// while it hasn't said.
    fn adult(&self) -> bool {
        #[cfg(feature = "discord")]
        if let Some(account) = self
            .discord
            .as_ref()
            .and_then(|known| known.account.as_ref())
        {
            return account.nsfw_allowed;
        }
        true
    }

    /// What the channel `room` waits behind, if anything.
    pub fn gate(&self, room: &str) -> Option<Gate> {
        let state = &self.state;
        let known = |id: &str| state.rooms.iter().find(|known| known.id == id);
        let shown = known(room).filter(|known| known.network == Network::Discord)?;
        if shown.direct || state.preview {
            return None;
        }
        let server = discord::server_id(discord::parse_room(room)?.0);
        // A thread is gated as its channel is.
        let parent = shown.parent.as_deref().and_then(known);
        let places = [Some(shown), parent].into_iter().flatten();
        let restricted = state
            .servers
            .iter()
            .any(|known| known.id == server && known.age_restricted);
        if restricted || places.clone().any(|place| place.mark.age_restricted) {
            let key = self.gate_key("age", &server);
            let kind = match () {
                () if !self.adult() => Some(GateKind::TooYoung),
                () if state.gates_passed.contains(&key) => None,
                () if restricted => Some(GateKind::AdultServer),
                () => Some(GateKind::AdultChannel),
            };
            if let Some(kind) = kind {
                let place = room.to_owned();
                return Some(Gate { kind, place, key });
            }
        }
        places
            .filter(|place| place.mark.spoiler)
            .map(|place| Gate {
                kind: GateKind::Spoiler,
                place: place.id.clone(),
                key: self.gate_key("spoiler", &place.id),
            })
            .find(|gate| !state.gates_passed.contains(&gate.key))
    }

    /// The gate before the conversation on screen.
    pub fn shown_gate(&self) -> Option<Gate> {
        self.gate(self.state.selected.as_deref()?)
    }

    /// What the channel `room` is for, as plain words, with nothing where it
    /// doesn't say.
    pub fn channel_topic(&self, room: &str) -> Option<String> {
        #[cfg(feature = "discord")]
        {
            let (server, channel, _) = self.discord_place(room)?;
            let topic = server.channel(channel?)?.channel.topic.as_deref()?;
            let names = self.discord.as_ref()?.names.read();
            let words = chat::plain_snippet(&names.render(Some(server), topic));
            Some(words).filter(|words| !words.trim().is_empty())
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = room;
            None
        }
    }

    fn agree(&mut self, gate: &Gate) -> bool {
        let agrees = gate.kind != GateKind::TooYoung;
        if agrees {
            self.state.gates_passed.insert(gate.key.clone());
        }
        agrees
    }

    /// Continue on the gate shown: its channel opens, unless it's behind
    /// another.
    pub(super) fn pass_gate(&mut self) -> Vec<Effect> {
        let Some(room) = self.state.selected.clone() else {
            return vec![];
        };
        match self.gate(&room) {
            Some(gate) if self.agree(&gate) => {
                let chat = self.state.voice_chat;
                self.select_showing(room, chat)
            }
            _ => vec![],
        }
    }

    /// Go Back on the gate shown: to the place before it, else the server's
    /// first channel without one, else the direct messages.
    pub(super) fn leave_gate(&mut self) -> Vec<Effect> {
        let mut effects = self.walk_history(true);
        if self.shown_gate().is_none() {
            return effects;
        }
        let open = self
            .state
            .scoped_rooms()
            .find(|room| !room.voice && !room.locked && self.gate(&room.id).is_none())
            .map(|room| room.id.clone());
        effects.extend(match open {
            Some(room) => self.select(room),
            None => self.dispatch(Action::Navigate(Navigation::DirectMessages)),
        });
        effects
    }

    /// Whether the menu of `room` offers to hide its spoilers again.
    pub(super) fn hides_again(&self, room: &str) -> bool {
        let state = &self.state;
        let spoiler = |known: &Arc<ChatRoom>| known.id == room && known.mark.spoiler;
        state.rooms.iter().any(spoiler)
            && state.gates_passed.contains(&self.gate_key("spoiler", room))
    }

    /// Re-hide Spoiler Channel: it asks again before it shows.
    pub(super) fn rehide_spoilers(&mut self, room: &str) -> Vec<Effect> {
        let key = self.gate_key("spoiler", room);
        if !self.state.gates_passed.remove(&key) || self.shown_gate().is_none() {
            return vec![];
        }
        match self.state.selected.clone() {
            Some(shown) => self.select_showing(shown, self.state.voice_chat),
            None => vec![],
        }
    }

    /// Asks before joining a voice channel behind a gate; false when there's
    /// none.
    pub(super) fn gates_call(&mut self, room: &str) -> bool {
        let gated = self.gate(room).is_some();
        self.state.gated_call = gated.then(|| room.to_owned());
        gated
    }

    /// The answer to that: agreed, it joins.
    pub(super) fn answer_gated_call(&mut self, agreed: bool) -> Vec<Effect> {
        let Some(room) = self.state.gated_call.take().filter(|_| agreed) else {
            self.state.quiet_join = None;
            self.state.pending_camera = None;
            return vec![];
        };
        match self.gate(&room) {
            Some(gate) if !self.agree(&gate) => vec![],
            // The camera waits for the call where a video call was asked.
            _ if self.state.pending_camera.as_ref() == Some(&room) => self.request_video_call(room),
            _ => self.request_join_voice(room),
        }
    }
}
