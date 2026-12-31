//! A Discord server member's menu, as Discord's client offers it: what it
//! shows depends on this account's permissions in the server and on its
//! highest role against theirs. Each check reads the server the latest
//! snapshot shares, and the member's roles and timeout from the service's
//! names, only when a menu opens or a choice is made.

use super::*;
use crate::chat::{MemberChange, ServerRole};

#[cfg(feature = "discord")]
use crate::chat::Permission;

/// How long [`MenuChoice::Timeout`] times someone out, in seconds, as
/// Discord's client offers it: 60 seconds, 5 or 10 minutes, an hour, a day
/// or a week. Discord allows up to 28 days.
pub const TIMEOUT_TIMES: [u32; 6] = [60, 5 * 60, 10 * 60, 3600, 24 * 3600, 7 * 24 * 3600];

/// How far back [`MenuChoice::Ban`] deletes the member's messages, in
/// seconds, as Discord's client offers it: none, the last hour, 6, 12 or 24
/// hours, 3 days or 7 days.
pub const BAN_HISTORY: [u32; 7] = [
    0,
    3600,
    6 * 3600,
    12 * 3600,
    24 * 3600,
    3 * 24 * 3600,
    7 * 24 * 3600,
];

/// A role in a member's roles submenu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoleChoice {
    pub role: ServerRole,
    /// The member holds it.
    pub held: bool,
    /// This account may give it or take it away; the rest show greyed.
    pub grantable: bool,
}

/// A role this account asked Discord to give someone, or with `add` false to
/// take away.
#[cfg(feature = "discord")]
pub(super) struct RoleChange {
    server: String,
    user: String,
    role: String,
    add: bool,
}

/// The change a member's dialog makes, with its choice and what was written.
pub(super) fn change(ask: PersonAsk, choice: usize, text: String) -> MemberChange {
    let pick = |times: &[u32]| times[choice.min(times.len() - 1)];
    match ask {
        PersonAsk::Timeout => MemberChange::Timeout {
            until_ms: Some(crate::clock::now_ms() + u64::from(pick(&TIMEOUT_TIMES)) * 1000),
            reason: text,
        },
        PersonAsk::Kick => MemberChange::Kick { reason: text },
        PersonAsk::Ban => MemberChange::Ban {
            delete_seconds: pick(&BAN_HISTORY),
            reason: text,
        },
        _ => MemberChange::Nickname(text),
    }
}

impl Application {
    /// What someone's menu offers: in a Discord server's channel, their
    /// menu as a member of it; elsewhere [`AppState::person_choices`]. Each
    /// invites them to a server, as Discord's do, and offers the open room's
    /// apps' user commands.
    pub fn person_choices(&self, user: &str) -> Vec<MenuChoice> {
        #[cfg(feature = "discord")]
        let mut choices = match self.member_place(user) {
            Some(place) => self.member_choices(place, user),
            None => self.state.person_choices(user),
        };
        #[cfg(not(feature = "discord"))]
        let mut choices = self.state.person_choices(user);
        if self.can_manage_group_member(user) {
            choices.push(MenuChoice::RemoveFromGroup);
            choices.push(MenuChoice::TransferGroupOwnership);
        }
        self.offer_invite(user, &mut choices);
        if let Some(room) = self.state.selected.as_deref() {
            self.offer_apps(room, user, &mut choices);
        }
        choices
    }

    /// Whether this account owns the open Discord group DM and may remove
    /// `user` from it or make them its owner: someone else still in it, as
    /// its member list has them. Discord's client offers both only to the
    /// group's recipients, not to someone who wrote in it and has left.
    pub(super) fn can_manage_group_member(&self, user: &str) -> bool {
        let Some(me) = self.state.discord_user.as_deref() else {
            return false;
        };
        if !self.state.discord_online || self.state.preview || user.starts_with('@') || me == user {
            return false;
        }
        let in_group = matches!(
            &self.state.members,
            Some(Ok(members)) if members.iter().any(|member| member.id == user)
        );
        in_group
            && self.state.selected_room().is_some_and(|room| {
                room.direct
                    && room.person.is_none()
                    && room.capabilities.group_dms
                    && self.server_owner(&room.id).as_deref() == Some(me)
            })
    }

    /// What a right click on someone in the call `room` offers: their menu
    /// as a member of its server, or in its DM or group, with the call's own
    /// mutes. The window adds the slider and the tile's own actions.
    pub fn call_person_choices(&self, room: &str, user: &str) -> Vec<MenuChoice> {
        #[cfg(feature = "discord")]
        if self.is_member_place(room, user) {
            let mut choices = self.member_choices(room, user);
            self.offer_invite(user, &mut choices);
            if let Some(open) = self.state.selected.as_deref() {
                self.offer_apps(open, user, &mut choices);
            }
            return choices;
        }
        let voice = &self.state.voice;
        let here = voice.active() && voice.room.as_deref() == Some(room);
        let mut choices = vec![];
        let discord = !self.state.preview
            && room.starts_with("discord:")
            && self.state.discord_user.is_some()
            && !user.starts_with('@');
        let me = self.state.relation(user) == Relation::Me;
        if discord {
            let call = self.state.rooms.iter().find(|listed| listed.id == room);
            choices = self.state.person_choices_in(call.map(Arc::as_ref), user);
            if self.state.selected.as_deref() == Some(room) && self.can_manage_group_member(user) {
                choices.push(MenuChoice::RemoveFromGroup);
                choices.push(MenuChoice::TransferGroupOwnership);
            }
            self.offer_invite(user, &mut choices);
            if here && me {
                choices.extend([MenuChoice::SelfMute, MenuChoice::SelfDeafen]);
            }
        }
        let other = |person: &crate::voice::Participant| {
            !person.local && (person.person == user || person.id == user)
        };
        if here && voice.participants.iter().any(other) {
            choices.extend([MenuChoice::LocalMute, MenuChoice::DisableVideo]);
            choices.extend(self.verify_choice(user));
        }
        choices
    }

    /// The voice channel someone is in, in the server `place` is of.
    pub fn voice_place(&self, place: &str, user: &str) -> Option<String> {
        if self.voice_person(place, user).is_some() {
            return Some(place.to_owned());
        }
        #[cfg(feature = "discord")]
        {
            let (server, _, _) = self.discord_place(place)?;
            server
                .voice_channels
                .iter()
                .map(|channel| discord::room_id(&server.id, &channel.id))
                .find(|room| self.voice_person(room, user).is_some())
        }
        #[cfg(not(feature = "discord"))]
        None
    }

    /// What the short menu of someone in a call offers, from their tile's
    /// More Options as Discord's: their profile, a message and this call's
    /// controls, then what the window puts under a More Options of its own.
    pub fn voice_person_choices(&self, room: &str, user: &str) -> Vec<MenuChoice> {
        #[cfg(feature = "discord")]
        if self.is_member_place(room, user) {
            let me = self.state.relation(user) == Relation::Me;
            let mut choices = vec![MenuChoice::Profile];
            if !me {
                choices.push(MenuChoice::Message);
            }
            let in_voice = self.voice_person(room, user).is_some();
            if in_voice {
                self.voice_mutes(room, user, me, &mut choices);
            }
            if me {
                // One's own has no moderation: that's in the member menu.
                if in_voice && !self.move_targets(room, user).is_empty() {
                    choices.push(MenuChoice::MoveTo);
                }
            } else {
                self.voice_standing(user, &mut choices);
                if in_voice {
                    self.voice_moderation(room, user, me, &mut choices);
                }
                self.moderation(room, user, &mut choices);
            }
            choices.push(MenuChoice::CopyId);
            return choices;
        }
        // In a DM, Matrix, or preview call this account is in, offer local
        // Mute and Disable Video for other participants.
        let in_active_call = self.state.voice.active()
            && self.state.voice.room.as_deref() == Some(room)
            && self
                .state
                .voice
                .participants
                .iter()
                .any(|person| !person.local && (person.person == user || person.id == user));
        // A Discord DM's or group's call has their account's rows too.
        let known = !self.state.preview
            && room.starts_with("discord:")
            && self.state.discord_user.is_some()
            && !user.starts_with('@');
        if !known {
            return if in_active_call {
                vec![MenuChoice::LocalMute, MenuChoice::DisableVideo]
            } else {
                vec![]
            };
        }
        let mut choices = vec![MenuChoice::Profile];
        if self.state.relation(user) == Relation::Me {
            if self.state.voice.active() && self.state.voice.room.as_deref() == Some(room) {
                choices.extend([MenuChoice::SelfMute, MenuChoice::SelfDeafen]);
            }
        } else {
            choices.push(MenuChoice::Message);
            if in_active_call {
                choices.extend([MenuChoice::LocalMute, MenuChoice::DisableVideo]);
                choices.extend(self.verify_choice(user));
            }
            self.voice_standing(user, &mut choices);
        }
        choices.push(MenuChoice::CopyId);
        choices
    }

    /// Ignoring and blocking someone, the only two of how this account
    /// stands with them that a call's menu offers.
    fn voice_standing(&self, user: &str, choices: &mut Vec<MenuChoice>) {
        use MenuChoice::{Block, Ignore, Unblock, Unignore};
        choices.extend(
            self.state
                .relationship_choices(user)
                .into_iter()
                .filter(|choice| matches!(choice, Ignore | Unignore | Block | Unblock)),
        );
    }

    /// Timing someone out, kicking and banning them, where this account may.
    #[cfg(feature = "discord")]
    fn moderation(&self, place: &str, user: &str, choices: &mut Vec<MenuChoice>) {
        choices.extend(self.verified(place, user).map(|verified| {
            if verified {
                MenuChoice::Unverify
            } else {
                MenuChoice::Verify
            }
        }));
        if self.may_moderate(place, user, Permission::Moderate) && !self.is_admin(place, user) {
            choices.push(if self.timed_out(place, user) {
                MenuChoice::RemoveTimeout
            } else {
                MenuChoice::Timeout
            });
        }
        if self.may_moderate(place, user, Permission::Kick) {
            choices.push(MenuChoice::Kick);
        }
        if self.may_moderate(place, user, Permission::Ban) {
            choices.push(MenuChoice::Ban);
        }
    }

    /// Where someone's menu is a Discord server member's: the server whose
    /// Members is open in its settings, else the open channel of a known
    /// server; for a Discord user.
    #[cfg(feature = "discord")]
    pub fn member_place(&self, user: &str) -> Option<&str> {
        if let Some(settings) = self.state.server_settings.as_ref() {
            let place = settings.server.as_str();
            let members = matches!(settings.page, Some(SettingsPage::Members(_)));
            return (members && self.is_member_place(place, user)).then_some(place);
        }
        let place = self.state.selected.as_deref()?;
        (self.state.discord_server_open() && self.is_member_place(place, user)).then_some(place)
    }

    /// Someone as the open Members of a server's settings lists them.
    #[cfg(feature = "discord")]
    pub(super) fn listed_member(
        &self,
        place: &str,
        user: &str,
    ) -> Option<&crate::chat::ListedMember> {
        let settings = self.state.server_settings.as_ref()?;
        let Some(SettingsPage::Members(page)) = settings.page.as_ref() else {
            return None;
        };
        let (server, _, _) = self.discord_place(place)?;
        (discord::server_id(&server.id) == settings.server)
            .then(|| page.members.iter().find(|member| member.person.id == user))?
    }

    /// Whether someone's menu in `place` is a Discord server member's.
    #[cfg(feature = "discord")]
    fn is_member_place(&self, place: &str, user: &str) -> bool {
        let state = &self.state;
        !state.preview
            && state.discord_user.is_some()
            && !user.starts_with('@')
            && self.discord_place(place).is_some()
    }

    /// Someone in the voice channel `place`, as its list shows them.
    pub fn voice_person(&self, place: &str, user: &str) -> Option<&crate::chat::VoicePerson> {
        self.state
            .rooms
            .iter()
            .find(|room| room.id == place && room.voice)?
            .people
            .iter()
            .find(|person| person.id == user)
    }

    /// The voice channels someone in the voice channel `place` may be moved
    /// to, by room id and name, in the channel list's order, as Discord's
    /// Move to offers them: for this account, those it may join, which it
    /// joins; for someone else, with Move Members here, those it may move
    /// them to, which it or they may join.
    pub fn move_targets(&self, place: &str, user: &str) -> Vec<(String, String)> {
        #[cfg(feature = "discord")]
        if let Some((server, Some(current), me)) = self.discord_place(place)
            && self.voice_person(place, user).is_some()
            && (user == me || self.may(place, Permission::MoveMembers))
        {
            use yapfast_discord::ready::permission::CONNECT;
            let roles = self.member_roles(place, user);
            return server
                .voice_channels
                .iter()
                .filter(|channel| channel.id != current)
                .filter_map(|channel| {
                    let room = discord::room_id(&server.id, &channel.id);
                    let may = |permission| self.may(&room, permission);
                    let allowed = if user == me {
                        may(Permission::Connect)
                    } else {
                        may(Permission::MoveMembers)
                            && (may(Permission::Connect)
                                || server.channel_permissions(channel, user, &roles) & CONNECT != 0)
                    };
                    allowed.then(|| (room, channel.name.clone()))
                })
                .collect();
        }
        let _ = (place, user);
        vec![]
    }

    /// What moving someone in the voice channel `place` to the voice
    /// channel `to` does, from their menu's Move to or by dragging them onto
    /// it: this account joins it, and someone else is moved there. Nothing
    /// unless `to` is one of their [`move_targets`](Self::move_targets).
    pub fn move_to(&self, place: &str, user: &str, to: &str) -> Option<Action> {
        if !self
            .move_targets(place, user)
            .iter()
            .any(|(room, _)| room == to)
        {
            return None;
        }
        Some(if self.state.relation(user) == Relation::Me {
            Action::RequestJoinVoice(to.to_owned())
        } else {
            Action::ChangeMember {
                place: place.to_owned(),
                user: user.to_owned(),
                change: MemberChange::Move(Some(to.to_owned())),
            }
        })
    }

    /// A server member's menu, in the order of Discord's: who they are and
    /// how to reach them, in a voice channel they're in its mute, their
    /// nickname and how this account stands with them, their roles and
    /// where to move them, moderation in red, then copying their ID. This
    /// account's own leaves out what it can't do to itself.
    #[cfg(feature = "discord")]
    fn member_choices(&self, place: &str, user: &str) -> Vec<MenuChoice> {
        let state = &self.state;
        let me = state.relation(user) == Relation::Me;
        let mut choices = vec![MenuChoice::Profile];
        if !me {
            // Not from a server's settings, which cover the channel.
            if state.server_settings.is_none()
                && state
                    .selected_room()
                    .is_some_and(|room| state.writable(room))
            {
                choices.push(MenuChoice::Mention);
            }
            choices.push(MenuChoice::Message);
            if self.can_call(user) {
                choices.push(MenuChoice::Call);
            }
            choices.extend(state.ring_choice(user));
            choices.push(MenuChoice::AddNote);
            match state.friends.iter().find(|friend| friend.id == user) {
                Some(friend) if friend.nickname.is_some() => choices.push(MenuChoice::EditNickname),
                Some(_) => choices.push(MenuChoice::AddNickname),
                None => {}
            }
            if state.stream_of(user).is_some() {
                choices.push(MenuChoice::WatchStream);
            }
        }
        // In a voice channel they're in: muting them or their soundboard
        // for this account, or its own mute and deafen in the call it's in
        // there.
        if self.voice_person(place, user).is_some() {
            self.voice_mutes(place, user, me, &mut choices);
        }
        // One's own, as Discord's menu has it, opens the per-server profile
        // editor, of which the nickname is a part.
        if me {
            if state.discord_online {
                choices.push(MenuChoice::EditServerProfile);
            }
        } else if self.may_rename(place, user) {
            choices.push(MenuChoice::ServerNickname);
        }
        if !me {
            choices.extend(state.relationship_choices(user));
        }
        if self.may_in_server(place, Permission::ManageRoles)
            && !self.server_roles(place).is_empty()
        {
            choices.push(MenuChoice::Roles);
        }
        if self.may_remove_from_thread(place, user) {
            choices.push(MenuChoice::RemoveFromThread);
        }
        // In whichever of the server's voice channels they are.
        if let Some(voice) = self.voice_place(place, user) {
            self.voice_moderation(&voice, user, me, &mut choices);
        }
        self.moderation(place, user, &mut choices);
        // Only from Members in the server's settings, as in Discord's.
        if self.may_transfer_to(place, user) {
            choices.push(MenuChoice::TransferOwnership);
        }
        choices.push(MenuChoice::CopyId);
        choices
    }

    /// View Verification Code, for someone in the encrypted call.
    fn verify_choice(&self, user: &str) -> Option<MenuChoice> {
        #[cfg(feature = "discord")]
        if self.may_verify(user) {
            return Some(MenuChoice::VerificationCode);
        }
        let _ = user;
        None
    }

    #[cfg(feature = "discord")]
    fn voice_mutes(&self, place: &str, user: &str, me: bool, choices: &mut Vec<MenuChoice>) {
        let voice = &self.state.voice;
        if !me {
            choices.extend([
                MenuChoice::LocalMute,
                MenuChoice::SoundboardMute,
                MenuChoice::DisableVideo,
            ]);
            choices.extend(self.verify_choice(user));
            if self.stream_ask(place, user).is_some() {
                choices.push(MenuChoice::AskToStream);
            }
        } else if voice.active() && voice.room.as_deref() == Some(place) {
            choices.extend([MenuChoice::SelfMute, MenuChoice::SelfDeafen]);
        }
    }

    #[cfg(feature = "discord")]
    fn voice_moderation(&self, place: &str, user: &str, me: bool, choices: &mut Vec<MenuChoice>) {
        if !self.move_targets(place, user).is_empty() {
            choices.push(MenuChoice::MoveTo);
        }
        choices.extend(self.stage_choice(place, user, me));
        // Nobody hears a stage's audience.
        let audience = self.on_stage(place, user) == Some(false);
        if self.may(place, Permission::MuteMembers) && !audience {
            choices.push(MenuChoice::ServerMute);
        }
        if self.may(place, Permission::DeafenMembers) && !audience {
            choices.push(MenuChoice::ServerDeafen);
        }
        if !me && self.may(place, Permission::MoveMembers) {
            choices.push(MenuChoice::Disconnect);
        }
    }

    /// Whether someone in the stage channel `place` may speak there; none in
    /// another channel, or when they aren't in it.
    #[cfg(feature = "discord")]
    fn on_stage(&self, place: &str, user: &str) -> Option<bool> {
        let (server, channel, _) = self.discord_place(place)?;
        let channel = server.channel(channel?).filter(|channel| channel.stage)?;
        debug_assert!(channel.stage);
        Some(!self.voice_person(place, user)?.speaking_blocked)
    }

    /// Bringing someone up to speak in a stage channel or moving them to the
    /// audience, as Discord's menus offer it: with Mute Members there, for
    /// this account also once it's invited, to ask for it and to leave the
    /// stage.
    #[cfg(feature = "discord")]
    fn stage_choice(&self, place: &str, user: &str, me: bool) -> Option<MenuChoice> {
        let speaks = self.on_stage(place, user)?;
        let moderates = self.may(place, Permission::MuteMembers);
        let here = discord::parse_room(place).map(|(_, channel)| channel);
        let snapshot = self.discord.as_ref()?;
        let invited = snapshot.stage_invite.as_deref() == here;
        let asked = snapshot.stage_request.as_deref() == here;
        match (speaks, me) {
            (true, true) => Some(MenuChoice::LeaveStage),
            (true, false) => moderates.then_some(MenuChoice::MoveToAudience),
            (false, true) if moderates || invited => Some(MenuChoice::SpeakOnStage),
            (false, true) if asked => Some(MenuChoice::CancelRequestToSpeak),
            (false, true) => self
                .may(place, Permission::RequestToSpeak)
                .then_some(MenuChoice::RequestToSpeak),
            (false, false) => moderates.then_some(MenuChoice::InviteToSpeak),
        }
    }

    /// What this account can do about speaking in the stage channel whose
    /// audience it's in, and whether it's invited to; none elsewhere.
    pub fn stage_audience(&self) -> Option<(Option<MenuChoice>, bool)> {
        #[cfg(feature = "discord")]
        {
            let me = self.state.discord_user.as_deref()?;
            let place = self.state.voice.room.as_deref()?;
            if self.on_stage(place, me)? {
                return None;
            }
            let invited = self.discord.as_ref()?.stage_invite.is_some();
            Some((self.stage_choice(place, me, true), invited))
        }
        #[cfg(not(feature = "discord"))]
        None
    }

    /// Whether this account may let a member past the server's verification,
    /// where onboarding was ever on, and whether they are now: the rule of
    /// Discord's client, which asks for one of two ranks over them.
    #[cfg(feature = "discord")]
    fn verified(&self, place: &str, user: &str) -> Option<bool> {
        use yapfast_discord::message::BYPASSES_VERIFICATION;
        let (server, _, me) = self.discord_place(place)?;
        let may = |permission| self.may_moderate(place, user, permission);
        let ranks = [Permission::Moderate, Permission::Kick, Permission::Ban]
            .into_iter()
            .all(may)
            || may(Permission::ManageServer)
            || may(Permission::ManageRoles);
        if !server.onboarding_ever || user == me || !ranks {
            return None;
        }
        let names = self.discord.as_ref()?.names.read();
        let flags = names.member_flags(&server.id, user)?;
        Some(flags & BYPASSES_VERIFICATION != 0)
    }

    /// Whether a member's call can start from their menu: their DM's, or a
    /// new DM's. Discord's menu doesn't offer an app a call.
    #[cfg(feature = "discord")]
    fn can_call(&self, user: &str) -> bool {
        let state = &self.state;
        if state.relation(user) == Relation::Bot {
            return false;
        }
        match state.dm_with(user) {
            Some(dm) => {
                state.can_join_voice(&dm.id)
                    && !(state.voice.active() && state.voice.room.as_ref() == Some(&dm.id))
            }
            None => self.may_start_dm_call(user),
        }
    }

    /// Whether a call with someone can start a DM first: Discord's member
    /// menu offers Call for anyone but oneself, an app or someone blocked,
    /// not only friends.
    fn may_start_dm_call(&self, user: &str) -> bool {
        let state = &self.state;
        !user.starts_with('@')
            && !matches!(state.relation(user), Relation::Me | Relation::Bot)
            && !state.is_blocked(user)
            && state.discord_online
            && !state.busy
    }

    /// A member's roles in the Discord server a place names, shared with
    /// what learned them: the service's names, else the member list's row.
    #[cfg(feature = "discord")]
    pub fn member_roles(&self, place: &str, user: &str) -> Arc<[String]> {
        let Some((server, _, me)) = self.discord_place(place) else {
            return Arc::default();
        };
        let known = self
            .discord
            .as_ref()
            .and_then(|snapshot| snapshot.names.read().shared_roles(&server.id, user));
        known
            .or_else(|| (user == me).then(|| server.marks.roles.as_slice().into()))
            .or_else(|| self.state.person(user).map(|person| person.roles))
            .or_else(|| {
                self.listed_member(place, user)
                    .map(|member| member.roles.as_slice().into())
            })
            .unwrap_or_default()
    }

    /// Whether a member of the Discord server a place names is timed out
    /// now, as far as Yapfast knows.
    #[cfg(feature = "discord")]
    fn timed_out(&self, place: &str, user: &str) -> bool {
        let Some((server, _, _)) = self.discord_place(place) else {
            return false;
        };
        let until = self
            .discord
            .as_ref()
            .and_then(|snapshot| snapshot.names.read().timed_out_until(&server.id, user))
            .or_else(|| {
                self.state
                    .person(user)
                    .and_then(|person| person.timed_out_until)
            })
            .or_else(|| {
                self.listed_member(place, user)
                    .map(|member| member.timed_out_until)
            });
        until.is_some_and(|until| until > crate::clock::now_ms())
    }

    /// Whether a member is an administrator, or the owner, whom Discord
    /// doesn't let anyone time out.
    #[cfg(feature = "discord")]
    fn is_admin(&self, place: &str, user: &str) -> bool {
        use yapfast_discord::ready::permission::ADMINISTRATOR;
        let roles = self.member_roles(place, user);
        self.discord_place(place).is_some_and(|(server, _, _)| {
            server.server_permissions(user, &roles) & ADMINISTRATOR != 0
        })
    }

    /// Whether this account may act on another member as `permission`
    /// allows: it holds it and outranks them, which leaves out itself and
    /// the owner.
    #[cfg(feature = "discord")]
    fn may_moderate(&self, place: &str, user: &str, permission: Permission) -> bool {
        self.may(place, permission) && self.outranks(place, user, &self.member_roles(place, user))
    }

    /// Whether this account may change a member's nickname: its own with
    /// Change Nickname, another's with Manage Nicknames over them.
    #[cfg(feature = "discord")]
    fn may_rename(&self, place: &str, user: &str) -> bool {
        if self.state.relation(user) == Relation::Me {
            self.may(place, Permission::ChangeNickname)
                || self.may(place, Permission::ManageNicknames)
        } else {
            self.may_moderate(place, user, Permission::ManageNicknames)
        }
    }

    /// The server's roles for a member's roles submenu, highest first: each
    /// ticked when they hold it, or are to once Discord answers, and greyed
    /// when this account may not give or take it.
    pub fn role_choices(&self, place: &str, user: &str) -> Vec<RoleChoice> {
        #[cfg(feature = "discord")]
        {
            let held = self.member_roles(place, user);
            let server = self
                .discord_place(place)
                .map(|(server, _, _)| discord::server_id(&server.id));
            let asked = |role: &str| {
                self.role_changes
                    .iter()
                    .find(|change| {
                        Some(&change.server) == server.as_ref()
                            && change.user == user
                            && change.role == role
                    })
                    .map(|change| change.add)
            };
            self.server_roles(place)
                .into_iter()
                .map(|role| RoleChoice {
                    held: asked(&role.id).unwrap_or_else(|| held.contains(&role.id)),
                    grantable: self.may_grant(place, &role.id),
                    role,
                })
                .collect()
        }
        #[cfg(not(feature = "discord"))]
        {
            let _ = (place, user);
            vec![]
        }
    }

    /// Puts `@Name ` in the open channel's draft, after what's there.
    /// A role as the open channel's composer mentions it, for its menu's
    /// Mention: none where nobody may write, or for a role that this
    /// account can't mention there.
    pub fn role_mention(&self, role: &str) -> Option<crate::mention::Candidate> {
        let state = &self.state;
        let room = state.selected_room().filter(|room| state.writable(room))?;
        let mention = format!("<@&{role}>");
        let mut known = state.mention_candidates_in(&room.id).into_iter();
        known.find(|candidate| candidate.mention == mention)
    }

    /// Writes a role's mention at the end of the open channel's composer.
    pub(super) fn mention_role(&mut self, role: &str) -> Vec<Effect> {
        let (Some(candidate), Some(room)) = (self.role_mention(role), self.state.selected.clone())
        else {
            return vec![];
        };
        let mut draft = self.state.draft().to_owned();
        if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
            draft.push(' ');
        }
        draft.push('@');
        draft.push_str(&candidate.name);
        draft.push(' ');
        let mut effects = self.dispatch(Action::PickMention { room, candidate });
        effects.extend(self.dispatch(Action::SetDraft(draft)));
        effects
    }

    pub(super) fn mention_person(&mut self, user: String) -> Vec<Effect> {
        let state = &self.state;
        let writable = state
            .selected_room()
            .is_some_and(|room| state.writable(room));
        let person = state.person(&user);
        let (true, Some(person), false) = (writable, person, state.relation(&user) == Relation::Me)
        else {
            return vec![];
        };
        let mut draft = state.draft().to_owned();
        if !draft.is_empty() && !draft.ends_with(char::is_whitespace) {
            draft.push(' ');
        }
        draft.push('@');
        draft.push_str(&person.name);
        draft.push(' ');
        self.dispatch(Action::SetDraft(draft))
    }

    /// Opens the DM with someone and starts its call, or starts a DM with
    /// them first, whose call starts once it opens.
    pub(super) fn call_person(&mut self, user: String) -> Vec<Effect> {
        if let Some(dm) = self.state.dm_with(&user) {
            let dm = dm.id.clone();
            if !self.state.can_join_voice(&dm) {
                return vec![];
            }
            let mut effects = self.dispatch(Action::Open(dm.clone()));
            effects.extend(self.dispatch(Action::RequestJoinVoice(dm)));
            return effects;
        }
        if !self.may_start_dm_call(&user) {
            return vec![];
        }
        self.starting_dm = true;
        self.pending_call = true;
        vec![Effect::Backend(Command::StartDm {
            id: user,
            discord: true,
        })]
    }

    /// Opens a member's dialog: their nickname, or for another member, a
    /// timeout, a kick or a ban, each only when this account may.
    #[cfg_attr(
        not(feature = "discord"),
        allow(
            clippy::needless_pass_by_ref_mut,
            reason = "builds with Discord change it"
        )
    )]
    pub(super) fn ask_member(
        &mut self,
        place: String,
        user: String,
        ask: PersonAsk,
    ) -> Vec<Effect> {
        #[cfg(feature = "discord")]
        {
            let allowed = match ask {
                PersonAsk::ServerNickname => self.may_rename(&place, &user),
                PersonAsk::Timeout => {
                    self.may_moderate(&place, &user, Permission::Moderate)
                        && !self.is_admin(&place, &user)
                        && !self.timed_out(&place, &user)
                }
                PersonAsk::Kick => self.may_moderate(&place, &user, Permission::Kick),
                PersonAsk::Ban => self.may_moderate(&place, &user, Permission::Ban),
                _ => false,
            };
            let Some((server, _, _)) = self.discord_place(&place).filter(|_| allowed) else {
                return vec![];
            };
            if !self.state.discord_online {
                return vec![];
            }
            let guild = server.id.clone();
            let (name, nickname) = match &self.discord {
                Some(snapshot) => {
                    let names = snapshot.names.read();
                    let owned = |name: Option<&str>| name.map(str::to_owned);
                    (
                        owned(names.name(&guild, &user)),
                        owned(names.nickname(&guild, &user)),
                    )
                }
                None => (None, None),
            };
            let name = name
                .or_else(|| self.state.person(&user).map(|person| person.name))
                .or_else(|| self.state.voice_name(&user))
                .unwrap_or_else(|| "this member".into());
            let text = match ask {
                PersonAsk::ServerNickname => nickname.unwrap_or_default(),
                _ => String::new(),
            };
            self.state.person_dialog = Some(PersonDialog {
                user,
                name,
                ask,
                location: "ContextMenu",
                text: Some(text),
                saving: false,
                error: None,
                server: Some(discord::server_id(&guild)),
                choice: 0,
            });
        }
        #[cfg(not(feature = "discord"))]
        let _ = (place, user, ask);
        vec![]
    }

    /// Gives a member a role or takes it away, ends their timeout, or mutes,
    /// deafens, moves or disconnects them in voice, when this account may;
    /// Discord's GUILD_MEMBER_UPDATE or VOICE_STATE_UPDATE shows it.
    pub(super) fn change_member(
        &mut self,
        place: String,
        user: String,
        change: MemberChange,
    ) -> Vec<Effect> {
        #[cfg(feature = "discord")]
        {
            let allowed = match &change {
                MemberChange::Role { role, .. } => self.may_grant(&place, role),
                MemberChange::Timeout { until_ms: None, .. } => {
                    self.may_moderate(&place, &user, Permission::Moderate)
                        && self.timed_out(&place, &user)
                }
                MemberChange::ServerMute(_) => {
                    self.voice_person(&place, &user).is_some()
                        && self.may(&place, Permission::MuteMembers)
                }
                MemberChange::ServerDeafen(_) => {
                    self.voice_person(&place, &user).is_some()
                        && self.may(&place, Permission::DeafenMembers)
                }
                MemberChange::Verified(verified) => self.verified(&place, &user) == Some(!verified),
                MemberChange::Speak { room, own, speak } => {
                    let me = self.state.relation(&user) == Relation::Me;
                    *own == me
                        && self.on_stage(room, &user) == Some(!speak)
                        && self.stage_choice(room, &user, me).is_some_and(|choice| {
                            !matches!(
                                choice,
                                MenuChoice::RequestToSpeak | MenuChoice::CancelRequestToSpeak
                            )
                        })
                }
                MemberChange::AskToSpeak { room, ask } => {
                    let wanted = if *ask {
                        MenuChoice::RequestToSpeak
                    } else {
                        MenuChoice::CancelRequestToSpeak
                    };
                    self.state.relation(&user) == Relation::Me
                        && self.stage_choice(room, &user, true) == Some(wanted)
                }
                MemberChange::Move(None) => {
                    self.voice_person(&place, &user).is_some()
                        && self.state.relation(&user) != Relation::Me
                        && self.may(&place, Permission::MoveMembers)
                }
                // This account moves itself by joining.
                MemberChange::Move(Some(to)) => {
                    self.state.relation(&user) != Relation::Me
                        && self
                            .move_targets(&place, &user)
                            .iter()
                            .any(|(room, _)| room == to)
                }
                _ => false,
            };
            let server = self
                .discord_place(&place)
                .filter(|_| allowed && self.state.discord_online)
                .map(|(server, _, _)| discord::server_id(&server.id));
            if let Some(server) = server {
                if let MemberChange::Role { role, add } = &change {
                    // One change at a time, as the answers may cross.
                    let asked = |asked: &RoleChange| {
                        asked.server == server && asked.user == user && asked.role == *role
                    };
                    if self.role_changes.iter().any(asked) {
                        return vec![];
                    }
                    self.role_changes.push(RoleChange {
                        server: server.clone(),
                        user: user.clone(),
                        role: role.clone(),
                        add: *add,
                    });
                }
                return vec![Effect::Backend(Command::Discord(DiscordCommand::Member {
                    server,
                    user,
                    change,
                }))];
            }
        }
        let _ = (place, user, change);
        vec![]
    }

    /// Discord answered a role's change: the profiles on screen of `user`
    /// show the roles they have now, or a notice says why it refused.
    pub(super) fn role_changed(
        &mut self,
        server: &str,
        user: &str,
        role: &str,
        result: Result<(), String>,
    ) {
        #[cfg(feature = "discord")]
        {
            self.role_changes.retain(|change| {
                change.server != server || change.user != user || change.role != role
            });
            if let Err(why) = result {
                self.state.notice = Some(why);
                return;
            }
            // A profile's roles are those of the server open under it.
            let open = self.state.selected.as_deref();
            let Some((known, _, _)) = open
                .and_then(|room| self.discord_place(room))
                .filter(|(open, _, _)| discord::server_id(&open.id) == server)
            else {
                return;
            };
            let roles: Vec<ProfileRole> = known
                .named_roles_with_ids(&self.member_roles(server, user))
                .into_iter()
                .map(|(id, name, color)| ProfileRole { id, name, color })
                .collect();
            for view in [&mut self.state.profile, &mut self.state.panel_profile]
                .into_iter()
                .filter_map(Option::as_mut)
                .filter(|view| view.profile.id == user && view.profile.roles != roles)
            {
                Arc::make_mut(view).profile.roles.clone_from(&roles);
            }
        }
        #[cfg(not(feature = "discord"))]
        let _ = (server, user, role, result);
    }
}

#[cfg(all(feature = "discord", any(test, feature = "test-fixtures")))]
mod fixture;
#[cfg(all(feature = "discord", any(test, feature = "test-fixtures")))]
pub use fixture::{member_server, member_server_owned, with_clubs, with_vanity};
#[cfg(all(test, feature = "discord"))]
mod tests;
