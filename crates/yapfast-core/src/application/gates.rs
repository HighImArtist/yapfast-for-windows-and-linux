//! What stands in place of a Discord channel until this account agrees to
//! see it, as in Discord's client: a channel marked as holding spoilers, one
//! by one, and an age-restricted one, for its whole server at once. What was
//! agreed to is kept on this device.

use super::*;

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
        self.gate_in(room, None)
    }

    /// The same, for a room that may be a thread of `channel` that isn't
    /// listed.
    fn gate_in(&self, room: &str, channel: Option<&str>) -> Option<Gate> {
        let state = &self.state;
        let known = |id: &str| state.rooms.iter().find(|known| known.id == id);
        let shown = known(room);
        if state.preview || shown.is_some_and(|known| known.direct) {
            return None;
        }
        let server = discord::server_id(discord::parse_room(room)?.0);
        // A thread is gated as its channel is.
        let parent = shown.and_then(|shown| shown.parent.as_deref()).or(channel);
        let places = [shown, parent.and_then(known)].into_iter().flatten();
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

    /// What stands for a message of `room` where it shows outside its channel
    /// (a notification, the inbox, a search) while the channel is behind a
    /// gate: a spoiler isn't told before it's asked for.
    ///
    /// `channel` is the one a thread that isn't listed is in.
    pub fn said_behind_gate(&self, room: &str, channel: Option<&str>) -> Option<&'static str> {
        Some(match self.gate_in(room, channel)?.kind {
            GateKind::Spoiler => crate::i18n::tr("Sent a message in a spoiler channel"),
            GateKind::AdultChannel | GateKind::AdultServer => {
                crate::i18n::tr("Sent a message in an age-restricted channel")
            }
            // Discord doesn't let this account see what's there.
            GateKind::TooYoung => crate::i18n::tr("Sent a message"),
        })
    }

    /// `message` of `room` as it shows outside its channel: whose it is and
    /// when, without what it says while the channel is behind a gate.
    pub fn shown_outside(
        &self,
        room: &str,
        channel: Option<&str>,
        message: &Arc<ChatMessage>,
    ) -> Arc<ChatMessage> {
        let Some(said) = self.said_behind_gate(room, channel) else {
            return Arc::clone(message);
        };
        Arc::new(ChatMessage {
            id: message.id.clone(),
            item: message.item.clone(),
            author: message.author.clone(),
            sender: message.sender.clone(),
            avatar: message.avatar.clone(),
            decoration: message.decoration.clone(),
            style: message.style.clone(),
            color: message.color,
            color_end: message.color_end,
            bot: message.bot,
            webhook: message.webhook,
            tag: message.tag.clone(),
            body: said.to_owned(),
            time: message.time.clone(),
            timestamp: message.timestamp,
            own: message.own,
            blocked: message.blocked,
            ignored: message.ignored,
            mentions_me: message.mentions_me,
            ..ChatMessage::default()
        })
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
                self.state.people_changed();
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
        if !self.state.gates_passed.remove(&key) {
            return vec![];
        }
        // The open inbox and a search let go of what they show of it.
        self.state.people_changed();
        if self.shown_gate().is_none() {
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
