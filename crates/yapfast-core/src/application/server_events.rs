//! A Discord server's events: the window that lists them, one shown in full,
//! the dialog that makes or changes one, and the one that moves a single
//! date of a repeating event. The dialogs' fields are the window's own; what
//! they ask of Discord, and what it answers, goes through here.

use std::collections::BTreeMap;

use super::*;
use crate::chat::{
    EventAsk, EventDateChange, EventDraft, EventGuest, EventTold, Permission, PickedPicture,
    ServerEvent,
};

/// How many dates of a repeating event show at first, and how many more each
/// time, as in Discord's client.
pub const DATES: usize = 4;
/// How long the invite to a new event lasts: a week, in seconds.
const INVITE: u32 = 7 * 24 * 60 * 60;

/// A server's events window, while it's open.
#[derive(Clone, Debug, Default)]
pub struct EventsWindow {
    pub server: String,
    /// Whether it lists the server's events, under the one shown in full.
    pub listed: bool,
    pub shown: Option<ShownEvent>,
}

/// An event shown in full.
#[derive(Clone, Debug, Default)]
pub struct ShownEvent {
    pub event: String,
    /// The date of a repeating event that was picked, by its id.
    pub date: Option<String>,
    /// Who is interested shows, instead of what the event is about.
    pub guests: bool,
    pub people: Option<Result<Vec<EventGuest>, String>>,
}

/// The dialog that makes an event or changes one, while it's open.
#[derive(Clone, Debug, Default)]
pub struct EventEditor {
    pub server: String,
    /// The event it changes; none for a new one.
    pub event: Option<String>,
    pub saving: bool,
    pub error: Option<String>,
    /// The cover picked, or `None` within for the event's own removed.
    pub cover: Option<Option<PickedPicture>>,
    pub reading_cover: bool,
    /// The link to the event it made.
    pub made: Option<String>,
}

/// The dialog that moves one date of a repeating event, while it's open.
#[derive(Clone, Debug, Default)]
pub struct EventMove {
    pub server: String,
    pub event: String,
    pub date: String,
    pub saving: bool,
    pub error: Option<String>,
}

/// A channel an event can be in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventChannel {
    pub room: String,
    pub name: String,
    pub stage: bool,
    /// Not everyone in the server sees it.
    pub private: bool,
    /// This account may make events in it, rather than only manage them.
    pub creates: bool,
}

/// The list of who is interested follows their answers up to this many people:
/// a longer one, as a big server's, stays as it was opened.
const GUESTS_FOLLOWED: usize = 100;

/// How many people are interested in an event, and how many fewer in each of
/// its dates, as Discord's client counts them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Interest {
    all: i64,
    away: BTreeMap<String, i64>,
}

/// What this account answered an event, and each of its dates.
type Answers = BTreeMap<Option<String>, bool>;

impl AppState {
    /// Whether this account is interested in an event, or in one date of it:
    /// what it said about the date goes before what it said about them all.
    pub fn interested(&self, event: &str, date: Option<&str>) -> bool {
        let Some(answers) = self.event_answers.get(event) else {
            return false;
        };
        date.and_then(|date| answers.get(&Some(date.to_owned())))
            .or_else(|| answers.get(&None))
            .copied()
            .unwrap_or(false)
    }

    /// What this account answered an event, or one date of it, when it did.
    pub fn event_answer(&self, event: &str, date: Option<&str>) -> Option<bool> {
        self.event_answers
            .get(event)?
            .get(&date.map(str::to_owned))
            .copied()
    }

    /// What someone is called in a server, when Yapfast has heard of them.
    pub fn name_in(&self, server: &str, user: &str) -> Option<String> {
        let names = self.discord_names.as_ref()?.read();
        let name = names.name(discord::parse_server(server)?, user)?;
        Some(name.to_owned())
    }

    /// How many people are interested in an event, or in one date of it.
    pub fn event_interest(&self, event: &ServerEvent, date: Option<&str>) -> u64 {
        let Some(interest) = self.event_interests.get(&event.id) else {
            return event.interested;
        };
        let away = date.and_then(|date| interest.away.get(date)).unwrap_or(&0);
        u64::try_from(interest.all - away).unwrap_or(0)
    }
}

impl Application {
    fn ask_events(server: &str, ask: EventAsk) -> Vec<Effect> {
        let Some(guild) = discord::parse_server(server).map(str::to_owned) else {
            return vec![];
        };
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ServerEvents {
                guild,
                ask: Box::new(ask),
            },
        ))]
    }

    /// Whether this account may make events in a server: anywhere in it, or
    /// in one of its voice channels, or stage channels.
    pub fn may_create_events(&self, server: &str) -> bool {
        self.may(server, Permission::CreateEvents)
            || self
                .event_channels(server)
                .iter()
                .any(|channel| channel.creates)
    }

    /// The voice and stage channels of a server this account may have an
    /// event in, in their order: a voice channel it can join and a stage it
    /// moderates, where it may make events or manage them.
    pub fn event_channels(&self, server: &str) -> Vec<EventChannel> {
        use yapfast_discord::ready::permission::{
            CONNECT, CREATE_EVENTS, MANAGE_CHANNELS, MANAGE_EVENTS, MOVE_MEMBERS, MUTE_MEMBERS,
            VIEW_CHANNEL,
        };
        let Some((known, _, me)) = self.discord_place(server) else {
            return vec![];
        };
        let mut channels: Vec<_> = known.server.voice_channels.iter().collect();
        channels.sort_by_key(|channel| (channel.position, channel.id.clone()));
        channels
            .into_iter()
            .filter_map(|channel| {
                let held = known.channel_permissions(channel, me, &known.marks.roles);
                let needs = VIEW_CHANNEL
                    | if channel.stage {
                        MUTE_MEMBERS | MOVE_MEMBERS | MANAGE_CHANNELS
                    } else {
                        CONNECT
                    };
                let creates = held & CREATE_EVENTS != 0;
                (held & needs == needs && (creates || held & MANAGE_EVENTS != 0)).then(|| {
                    EventChannel {
                        room: discord::room_id(&known.id, &channel.id),
                        name: channel.name.clone(),
                        stage: channel.stage,
                        private: known.readers(&channel.id) != "everyone",
                        creates,
                    }
                })
            })
            .collect()
    }

    /// Opens a server's events, or one of them on its own.
    pub(super) fn open_events(
        &mut self,
        server: String,
        event: Option<(String, Option<String>)>,
    ) -> Vec<Effect> {
        let Some(known) = self.state.servers.iter().find(|known| known.id == server) else {
            return vec![];
        };
        let mut effects = Self::ask_events(&server, EventAsk::Answers);
        for listed in &known.events {
            if event.as_ref().is_some_and(|(id, _)| *id != listed.id) {
                continue;
            }
            let dates = listed
                .dates(crate::clock::now_ms() / 1000, DATES)
                .into_iter()
                .map(|date| date.id)
                .collect();
            effects.extend(Self::ask_events(
                &server,
                EventAsk::Counts {
                    event: listed.id.clone(),
                    dates,
                },
            ));
        }
        self.state.events = Some(EventsWindow {
            server,
            listed: event.is_none(),
            shown: event.map(|(event, date)| ShownEvent {
                event,
                date,
                ..ShownEvent::default()
            }),
        });
        if self.state.discord_online {
            effects
        } else {
            vec![]
        }
    }

    /// Shows an event of the open window in full, or one date of it.
    pub(super) fn show_event(&mut self, event: String, date: Option<String>) -> Vec<Effect> {
        if let Some(window) = &mut self.state.events {
            window.shown = Some(ShownEvent {
                event,
                date,
                ..ShownEvent::default()
            });
        }
        vec![]
    }

    /// Closes the event shown in full, and the window with it when it doesn't
    /// list the rest.
    pub(super) fn close_events(&mut self) -> Vec<Effect> {
        match &mut self.state.events {
            Some(window) if window.listed && window.shown.is_some() => window.shown = None,
            _ => self.state.events = None,
        }
        vec![]
    }

    /// Shows what the event is about, or who is interested in it.
    pub(super) fn show_event_guests(&mut self, guests: bool) -> Vec<Effect> {
        let Some(window) = &mut self.state.events else {
            return vec![];
        };
        let Some(shown) = &mut window.shown else {
            return vec![];
        };
        shown.guests = guests;
        if !guests || !self.state.discord_online {
            return vec![];
        }
        shown.people = None;
        let ask = EventAsk::Guests {
            event: shown.event.clone(),
            date: shown.date.clone(),
        };
        let server = window.server.clone();
        Self::ask_events(&server, ask)
    }

    /// Counts who is interested in these dates of an event, as more of them
    /// show.
    pub(super) fn count_event_dates(
        &mut self,
        server: &str,
        event: String,
        dates: Vec<String>,
    ) -> Vec<Effect> {
        if dates.is_empty() || !self.state.discord_online {
            return vec![];
        }
        Self::ask_events(server, EventAsk::Counts { event, dates })
    }

    /// Answers an event, or one date of it: an answer given before is taken
    /// back, and else it's the other one than the event has now. It shows at
    /// once, and goes back when Discord refuses.
    pub(super) fn answer_event(
        &mut self,
        server: &str,
        event: String,
        date: Option<String>,
    ) -> Vec<Effect> {
        if !self.state.discord_online || self.server_event(server, &event).is_none() {
            return vec![];
        }
        let before = self.state.event_answer(&event, date.as_deref());
        let all = self.state.event_answer(&event, None).unwrap_or(false);
        let interested = match before {
            Some(_) => None,
            None => Some(!all),
        };
        self.set_event_answer(&event, date.clone(), interested);
        Self::ask_events(
            server,
            EventAsk::Answer {
                event,
                date,
                interested,
                before,
            },
        )
    }

    /// Keeps this account's answer, and counts it.
    fn set_event_answer(&mut self, event: &str, date: Option<String>, answer: Option<bool>) {
        let answers: &mut Answers = self
            .state
            .event_answers
            .entry(event.to_owned())
            .or_default();
        let before = match answer {
            Some(answer) => answers.insert(date.clone(), answer),
            None => answers.remove(&date),
        };
        if before != answer {
            self.count_event_answer(event, date, before, answer);
        }
    }

    /// Counts someone's answer to an event, or to one date of it, in place of
    /// the one before.
    fn count_event_answer(
        &mut self,
        event: &str,
        date: Option<String>,
        before: Option<bool>,
        answer: Option<bool>,
    ) {
        let counted = self
            .state
            .servers
            .iter()
            .flat_map(|server| &server.events)
            .find(|known| known.id == event)
            .map_or(0, |known| known.interested);
        let interest = self
            .state
            .event_interests
            .entry(event.to_owned())
            .or_insert_with(|| Interest {
                all: i64::try_from(counted).unwrap_or(0),
                ..Interest::default()
            });
        match date {
            None => {
                let one = |answer: Option<bool>| i64::from(answer == Some(true));
                interest.all += one(answer) - one(before);
            }
            // One fewer comes that day for a no, one more for a yes.
            Some(date) => {
                let one = |answer: Option<bool>| match answer {
                    Some(true) => -1,
                    Some(false) => 1,
                    None => 0,
                };
                *interest.away.entry(date).or_default() += one(answer) - one(before);
            }
        }
    }

    /// Whether the open window lists who is interested in `event`, and few
    /// enough of them that one more or fewer shows.
    fn lists_guests_of(&self, event: &str) -> bool {
        self.state
            .events
            .as_ref()
            .and_then(|window| window.shown.as_ref())
            .is_some_and(|shown| {
                shown.guests
                    && shown.event == event
                    && matches!(&shown.people, Some(Ok(people)) if people.len() < GUESTS_FOLLOWED)
            })
    }

    /// Moves, cancels or restores one date of a repeating event.
    pub(super) fn change_event_date(
        &mut self,
        server: &str,
        event: String,
        date: String,
        change: EventDateChange,
    ) -> Vec<Effect> {
        let known = self
            .server_event(server, &event)
            .filter(|known| known.manages && known.rule.is_some());
        let (Some(known), true) = (known, self.state.discord_online) else {
            return vec![];
        };
        let known = known.exception(&date).cloned();
        if let Some(moving) = &mut self.state.event_move {
            moving.saving = true;
            moving.error = None;
        }
        Self::ask_events(
            server,
            EventAsk::Date {
                event,
                date,
                known,
                change,
            },
        )
    }

    /// Opens the dialog that moves one date of a repeating event.
    pub(super) fn move_event(
        &mut self,
        server: String,
        event: String,
        date: String,
    ) -> Vec<Effect> {
        if self
            .server_event(&server, &event)
            .is_some_and(|known| known.manages && known.rule.is_some())
        {
            self.state.event_move = Some(EventMove {
                server,
                event,
                date,
                ..EventMove::default()
            });
        }
        vec![]
    }

    /// Opens the dialog that makes an event, or changes the one `event`
    /// names, for who may.
    pub(super) fn edit_event(&mut self, server: String, event: Option<String>) -> Vec<Effect> {
        let may = match &event {
            Some(event) => self
                .server_event(&server, event)
                .is_some_and(|known| known.manages),
            None => self.may_create_events(&server),
        };
        if may {
            self.state.event_editor = Some(EventEditor {
                server,
                event,
                ..EventEditor::default()
            });
        }
        vec![]
    }

    /// Picks an event's cover, or removes it.
    pub(super) fn event_cover(&mut self, path: Option<std::path::PathBuf>) -> Vec<Effect> {
        let Some(editor) = self
            .state
            .event_editor
            .as_mut()
            .filter(|editor| !editor.saving)
        else {
            return vec![];
        };
        editor.error = None;
        match path {
            Some(path) => {
                editor.reading_cover = true;
                let server = editor.server.clone();
                Self::ask_events(&server, EventAsk::Cover(path))
            }
            None => {
                editor.cover = Some(None);
                editor.reading_cover = false;
                vec![]
            }
        }
    }

    /// Makes the event the open dialog says, or changes the one it's for.
    pub(super) fn save_event(&mut self, mut draft: EventDraft) -> Vec<Effect> {
        if !self.state.discord_online {
            return vec![];
        }
        let Some(editor) = self
            .state
            .event_editor
            .as_mut()
            .filter(|editor| !editor.saving && editor.made.is_none())
        else {
            return vec![];
        };
        editor.saving = true;
        editor.error = None;
        draft.cover = editor.cover.clone();
        let (server, event) = (editor.server.clone(), editor.event.clone());
        // Where the invite to a new one leads: its channel, or the server's
        // first for one somewhere else.
        let invite = match (&event, &draft.room) {
            (Some(_), _) => None,
            (None, Some(room)) => Some(room.clone()),
            (None, None) => {
                let guild = discord::parse_server(&server);
                self.state
                    .rooms
                    .iter()
                    .find(|room| {
                        !room.voice
                            && room.parent.is_none()
                            && discord::parse_room(&room.id).map(|(guild, _)| guild) == guild
                    })
                    .map(|room| room.id.clone())
            }
        }
        .filter(|room| self.may(room, Permission::CreateInvite));
        Self::ask_events(
            &server,
            EventAsk::Save {
                event,
                draft: Box::new(draft),
                invite: invite.map(|room| (room, INVITE)),
            },
        )
    }

    /// What Discord answered about a server's events.
    pub(super) fn events_told(&mut self, guild: &str, told: EventTold) -> Vec<Effect> {
        match told {
            EventTold::Answers(answers) => {
                let server = self
                    .state
                    .servers
                    .iter()
                    .find(|known| discord::parse_server(&known.id) == Some(guild));
                for event in server.into_iter().flat_map(|server| &server.events) {
                    self.state.event_answers.remove(&event.id);
                }
                for answer in answers {
                    self.state
                        .event_answers
                        .entry(answer.event)
                        .or_default()
                        .insert(answer.date, answer.interested);
                }
            }
            EventTold::Counts { event, counts } => {
                let all = i64::try_from(counts.event).unwrap_or(0);
                let interest = self.state.event_interests.entry(event).or_default();
                interest.all = all;
                for (date, count) in counts.dates {
                    let away = all - i64::try_from(count).unwrap_or(0);
                    interest.away.insert(date, away);
                }
            }
            EventTold::Guests {
                event,
                date,
                result,
            } => {
                if let Some(shown) = self
                    .state
                    .events
                    .as_mut()
                    .and_then(|window| window.shown.as_mut())
                    .filter(|shown| shown.event == event && shown.date == date)
                {
                    shown.people = Some(result);
                }
            }
            EventTold::Answered {
                event,
                date,
                before,
                error,
            } => {
                if let Some(error) = error {
                    self.set_event_answer(&event, date, before);
                    self.state.notice = Some(error);
                }
            }
            EventTold::Heard {
                event,
                date,
                interested,
                me,
                added,
            } => {
                let (before, answer) = if added {
                    (None, Some(interested))
                } else {
                    (Some(interested), None)
                };
                // This account's own are known by what it said before: they
                // come back to the device that sent them, too.
                if me {
                    self.set_event_answer(&event, date, answer);
                } else {
                    self.count_event_answer(&event, date, before, answer);
                }
                if self.lists_guests_of(&event)
                    && let Some(shown) = self
                        .state
                        .events
                        .as_ref()
                        .and_then(|window| window.shown.as_ref())
                {
                    let ask = EventAsk::Guests {
                        event,
                        date: shown.date.clone(),
                    };
                    return Self::ask_events(&discord::server_id(guild), ask);
                }
            }
            EventTold::Cover(result) => {
                if let Some(editor) = self
                    .state
                    .event_editor
                    .as_mut()
                    .filter(|editor| editor.reading_cover)
                {
                    editor.reading_cover = false;
                    match result {
                        Ok(cover) => editor.cover = Some(Some(cover)),
                        Err(error) => editor.error = Some(error),
                    }
                }
            }
            EventTold::Saved { event, result } => {
                let Some(editor) = self
                    .state
                    .event_editor
                    .as_mut()
                    .filter(|editor| editor.saving && editor.event == event)
                else {
                    return vec![];
                };
                editor.saving = false;
                match result {
                    Ok(Some(link)) => editor.made = Some(link),
                    Ok(None) => self.state.event_editor = None,
                    Err(error) => editor.error = Some(error),
                }
            }
            EventTold::DateChanged { event, date, error } => {
                let moving = self
                    .state
                    .event_move
                    .as_mut()
                    .filter(|moving| moving.event == event && moving.date == date);
                match (moving, error) {
                    (Some(_), None) => self.state.event_move = None,
                    (Some(moving), Some(error)) => {
                        moving.saving = false;
                        moving.error = Some(error);
                    }
                    (None, Some(error)) => self.state.notice = Some(error),
                    (None, None) => {}
                }
            }
        }
        vec![]
    }
}
