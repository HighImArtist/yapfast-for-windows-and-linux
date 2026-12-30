//! A server's events, as Discord's client has them: the window that lists
//! them with Create Event, one shown in full with who is interested, the
//! dialog that makes or changes one in three steps, the one that moves a
//! single date of a repeating event, and the choice between that date and
//! all of them. What Discord is asked goes through the core
//! (`application::server_events`); what's typed and picked is kept here.

use std::collections::HashMap;

use chrono::{
    DateTime, Datelike as _, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone as _,
    Timelike as _,
};
use iced::{
    Alignment, Element, Length, Padding, Task,
    keyboard::key,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::{
    application::{Action, AppState, Application, EVENT_DATES, EventEditor, ShownEvent},
    chat::{EventDate, EventDateChange, EventDraft, Recurrence, Repeat, ServerEvent},
    clock,
    i18n::{self, tr},
};

use crate::{
    app::{App, Message},
    controls::{self, Kind, action, lit_style},
    ctx::{Ctx, Cx, Focus, Request},
    dialog::buttons,
    field::{self, Draft},
    fonts::{BOLD, MEDIUM, SEMIBOLD},
    form,
    markdown::{self, Body},
    pictures::Icon,
    popover::{Popover, Side, Width},
    style::rounded,
    widgets::{Pic, RightPress, scroll_view},
};

/// The list's width, and every other dialog's.
const LIST: f32 = 600.0;
const WIDTH: f32 = 480.0;
/// A cover, 5 by 2: across a dialog, and beside an event's words in a card.
const COVER: (f32, f32) = (440.0, 176.0);
const THUMB: (f32, f32) = (130.0, 52.0);
/// How far before it starts an event says so, and may be started, in
/// seconds.
const SOON: i64 = 60 * 60;
const START: i64 = 15 * 60;
/// The longest a name, a place and a description may be.
const NAME: usize = 100;
const ABOUT: usize = 1000;
/// A time every so many minutes, in the lists of times.
const EVERY: u32 = 15;
/// How far ahead an event may start: a year, and four more for one that
/// repeats, in days.
const AHEAD: i64 = 365;
const AHEAD_REPEATING: i64 = 5 * 365 + 1;

const NAME_FIELD: &str = "event-name";
const PLACE_FIELD: &str = "event-place";
const ABOUT_FIELD: &str = "event-about";
const TIME_FIELDS: [&str; 2] = ["event-start-time", "event-end-time"];

/// The choices for how often an event repeats, in Discord's order.
const REPEATS: [Repeat; 7] = [
    Repeat::Never,
    Repeat::Weekly,
    Repeat::Biweekly,
    Repeat::Monthly,
    Repeat::Yearly,
    Repeat::Daily,
    Repeat::Workdays,
];

/// What's chosen and typed in the events' dialogs.
#[derive(Default)]
pub struct Events {
    form: Option<Form>,
    moving: Option<Moving>,
    /// The question whether an answer is about one date or all of them.
    picking: Option<Picking>,
    /// How many dates of a repeating event show, for one with more than
    /// [`EVENT_DATES`].
    more: HashMap<String, usize>,
    /// What each event of the window says about itself, laid out.
    bodies: HashMap<String, (String, Body)>,
    /// The link last copied.
    copied: Option<String>,
}

struct Picking {
    event: String,
    date: String,
    all: bool,
}

/// When an event starts and ends, on this computer's clock, with what's
/// typed as either's time until it reads as one, the list that's open, and
/// the month its calendar shows.
#[derive(Clone, Debug, PartialEq)]
struct Times {
    start: NaiveDateTime,
    end: Option<NaiveDateTime>,
    typed: Option<(End, String)>,
    open: Option<Drop>,
    month: (i32, u32),
}

/// The start of an event, or its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Start,
    End,
}

/// A list or calendar of the dialogs that's open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Channel,
    Day(End),
    Time(End),
    Repeat,
}

/// The dialog that moves one date, by its event and id.
struct Moving {
    event: String,
    date: String,
    /// The date's own times by its event's rule, and those it has now.
    rule: (i64, Option<i64>),
    before: (NaiveDateTime, Option<NaiveDateTime>),
    times: Times,
}

/// Where an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Venue {
    Stage,
    Voice,
    Elsewhere,
}

/// The dialog that makes or changes an event.
struct Form {
    /// Location, Event Info or Review: 0 to 2.
    step: usize,
    venue: Option<Venue>,
    room: Option<String>,
    place: String,
    name: String,
    about: Draft,
    times: Times,
    /// How it repeats; kept as Discord has it until something changes it.
    rule: Option<Recurrence>,
    /// The event it changes, as it was, and whether it's under way.
    before: Option<ServerEvent>,
    /// Asking whether to change every event in the series.
    asking: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Closes the one on top.
    Close,
    /// Shows an event in full, or one of its dates.
    Show(String, Option<String>),
    /// Event Info (false), or who is interested.
    Guests(bool),
    Interested(String, Option<String>),
    /// The choice between one date and all of them, and OK.
    PickAll(bool),
    Pick,
    /// More dates of a repeating event.
    More(String),
    /// An event's menu: by its id, the date it's at, whether that's one of
    /// the list of its dates, and whether its cover was pressed.
    Menu {
        event: String,
        date: Option<String>,
        listed: bool,
        cover: bool,
    },
    Start(String),
    End(String),
    /// The profile card of someone who is interested.
    Person(String),
    /// Joins the channel an event is in, or goes to it once there.
    Join(String),
    CopyLink(String),
    Create,
    Step(usize),
    Next,
    Back,
    Venue(usize),
    Room(usize),
    Place(String),
    Name(String),
    About(field::Event),
    Drop(Option<Drop>),
    Month(i32),
    Day(End, NaiveDate),
    Time(End, usize),
    Typed(End, String),
    Repeat(usize),
    PickCover,
    Cover(Option<std::path::PathBuf>),
    /// The answer to whether every event in the series changes.
    Sure(bool),
    /// Saves the date the open dialog moves.
    Move,
}

fn message(event: Event) -> Message {
    Message::ServerEvents(event)
}

/// Whether one of these dialogs is open, which takes the keys.
pub fn is_open(state: &AppState) -> bool {
    state.events.is_some() || state.event_editor.is_some() || state.event_move.is_some()
}

/// The pictures the dialogs show: covers, and who is interested.
pub fn pictures(state: &AppState) -> Vec<String> {
    let Some(server) = state
        .events
        .as_ref()
        .map(|window| &window.server)
        .or(state.event_editor.as_ref().map(|editor| &editor.server))
    else {
        return Vec::new();
    };
    let covers = state
        .servers
        .iter()
        .filter(|known| known.id == *server)
        .flat_map(|known| &known.events)
        .filter_map(|event| event.cover.clone());
    let people = state
        .events
        .as_ref()
        .and_then(|window| window.shown.as_ref())
        .and_then(|shown| shown.people.as_ref())
        .and_then(|people| people.as_ref().ok())
        .into_iter()
        .flatten()
        .filter_map(|person| person.avatar.clone());
    covers.chain(people).collect()
}

fn known<'a>(state: &'a AppState, server: &str, event: &str) -> Option<&'a ServerEvent> {
    state
        .servers
        .iter()
        .find(|known| known.id == server)?
        .events
        .iter()
        .find(|known| known.id == event)
}

fn now() -> i64 {
    i64::try_from(clock::now_ms() / 1000).unwrap_or(0)
}

/// `seconds` since the epoch on this computer's clock.
fn local(seconds: i64) -> NaiveDateTime {
    DateTime::from_timestamp(seconds, 0)
        .unwrap_or_default()
        .with_timezone(&Local)
        .naive_local()
}

/// A time on this computer's clock in seconds since the epoch; one the clock
/// skips in spring is an hour later.
fn seconds(at: NaiveDateTime) -> i64 {
    Local
        .from_local_datetime(&at)
        .earliest()
        .or_else(|| {
            Local
                .from_local_datetime(&(at + Duration::hours(1)))
                .earliest()
        })
        .map_or(0, |at| at.timestamp())
}

fn unsigned(seconds: i64) -> u64 {
    u64::try_from(seconds).unwrap_or(0)
}

/// When a new event starts: the next whole hour, or the one after past half,
/// as Discord's dialog opens.
fn next_hour(now: NaiveDateTime) -> NaiveDateTime {
    let later = now + Duration::hours(if now.minute() >= 30 { 2 } else { 1 });
    later
        .date()
        .and_hms_opt(later.hour(), 0, 0)
        .unwrap_or(later)
}

/// A time as someone types it: `20:00`, `20.00`, `2000`, `8 pm` or `8`.
fn read_time(typed: &str) -> Option<NaiveTime> {
    let typed = typed.trim().to_lowercase();
    let (digits, half) = if let Some(rest) = typed
        .strip_suffix("pm")
        .or_else(|| typed.strip_suffix("p.m."))
    {
        (rest.trim().to_owned(), Some(true))
    } else if let Some(rest) = typed
        .strip_suffix("am")
        .or_else(|| typed.strip_suffix("a.m."))
    {
        (rest.trim().to_owned(), Some(false))
    } else {
        (typed, None)
    };
    let (hour, minute) = match digits.split_once([':', '.']) {
        Some((hour, minute)) if minute.len() == 2 => (hour.to_owned(), minute.to_owned()),
        Some(_) => return None,
        None if digits.len() > 2 && digits.len() <= 4 && digits.is_ascii() => {
            let (hour, minute) = digits.split_at(digits.len() - 2);
            (hour.to_owned(), minute.to_owned())
        }
        None => (digits, "0".into()),
    };
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    let hour = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(true) => hour % 12 + 12,
        Some(false) => hour % 12,
        None => hour,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// The times a list offers: every quarter of an hour, and `with` in its
/// place.
fn listed_times(with: NaiveTime) -> Vec<NaiveTime> {
    let mut times: Vec<_> = (0..24 * 60 / EVERY)
        .filter_map(|step| {
            let minutes = step * EVERY;
            NaiveTime::from_hms_opt(minutes / 60, minutes % 60, 0)
        })
        .collect();
    if !times.contains(&with) {
        times.push(with);
        times.sort_unstable();
    }
    times
}

impl Times {
    fn new(start: NaiveDateTime, end: Option<NaiveDateTime>) -> Self {
        Self {
            start,
            end,
            typed: None,
            open: None,
            month: (start.year(), start.month()),
        }
    }

    fn of(&self, end: End) -> NaiveDateTime {
        match end {
            End::Start => self.start,
            End::End => self.end.unwrap_or(self.start + Duration::hours(1)),
        }
    }

    /// Takes a new start or end; an end before the start goes an hour past
    /// it, as in Discord's dialogs.
    fn set(&mut self, which: End, at: NaiveDateTime) {
        match which {
            End::Start => self.start = at,
            End::End => self.end = Some(at),
        }
        if which == End::Start && self.end.is_some_and(|end| end < self.start) {
            self.end = Some(self.start + Duration::hours(1));
        }
    }

    /// Opens a list or calendar, or closes it; an unfinished time goes.
    fn drop(&mut self, drop: Option<Drop>) {
        self.typed = None;
        self.open = if self.open == drop { None } else { drop };
        if let Some(Drop::Day(which)) = self.open {
            let at = self.of(which);
            self.month = (at.year(), at.month());
        }
    }

    /// What the fields and lists of times say; whether a time changed.
    fn update(&mut self, event: &Event) -> bool {
        let before = (self.start, self.end);
        match event {
            Event::Month(by) => {
                let months = self.month.0 * 12 + self.month.1 as i32 - 1 + by;
                self.month = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
            }
            Event::Day(which, day) => {
                self.set(*which, day.and_time(self.of(*which).time()));
                self.open = None;
            }
            Event::Time(which, index) => {
                let at = self.of(*which);
                if let Some(time) = listed_times(at.time()).get(*index) {
                    self.set(*which, at.date().and_time(*time));
                }
                self.typed = None;
                self.open = None;
            }
            Event::Typed(which, typed) => {
                self.open = None;
                if let Some(time) = read_time(typed) {
                    let day = self.of(*which).date();
                    self.set(*which, day.and_time(time));
                }
                self.typed = Some((*which, typed.clone()));
            }
            _ => {}
        }
        before != (self.start, self.end)
    }

    fn unix(&self) -> (i64, Option<i64>) {
        (seconds(self.start), self.end.map(seconds))
    }
}

impl Form {
    fn new(before: Option<&ServerEvent>) -> Self {
        let mut form = Self {
            step: 0,
            venue: None,
            room: None,
            place: String::new(),
            name: String::new(),
            about: Draft::default(),
            times: Times::new(next_hour(Local::now().naive_local()), None),
            rule: None,
            before: before.cloned(),
            asking: false,
        };
        if let Some(event) = before {
            // One under way keeps where and when it is.
            form.step = usize::from(event.active);
            form.venue = Some(match (&event.room, event.stage) {
                (Some(_), true) => Venue::Stage,
                (Some(_), false) => Venue::Voice,
                (None, _) => Venue::Elsewhere,
            });
            form.room = event.room.clone();
            form.place = event.location.clone().unwrap_or_default();
            form.name = event.name.clone();
            form.about.reset(&event.about);
            form.times = Times::new(local(event.start), event.end.map(local));
            form.rule = event.repeats.clone();
        }
        form
    }

    fn active(&self) -> bool {
        self.before.as_ref().is_some_and(|before| before.active)
    }

    fn repeat(&self) -> Repeat {
        self.rule.as_ref().map_or(Repeat::Never, Recurrence::repeat)
    }

    /// Repeats as chosen from when it starts now.
    fn set_repeat(&mut self, repeat: Repeat) {
        let weekday = self.times.start.weekday().num_days_from_monday();
        self.rule = Recurrence::of(
            repeat,
            seconds(self.times.start),
            u8::try_from(weekday).unwrap_or(0),
        );
    }

    /// The channels it can be in, for a stage or a voice channel.
    fn channels(
        &self,
        core: &Application,
        server: &str,
    ) -> Vec<yapfast_core::application::EventChannel> {
        core.event_channels(server)
            .into_iter()
            .filter(|channel| channel.stage == (self.venue == Some(Venue::Stage)))
            .collect()
    }

    /// The event as it's sent.
    fn draft(&self) -> EventDraft {
        let (start, end) = self.times.unix();
        let elsewhere = self.venue == Some(Venue::Elsewhere);
        EventDraft {
            name: self.name.trim().to_owned(),
            about: self.about.text().trim().to_owned(),
            start,
            end: end.filter(|_| elsewhere || self.before.is_some()),
            room: self.room.clone().filter(|_| !elsewhere),
            stage: self.venue == Some(Venue::Stage),
            location: if elsewhere {
                self.place.trim().to_owned()
            } else {
                String::new()
            },
            repeats: self.rule.clone(),
            cover: None,
        }
    }

    /// Whether something differs from the event it changes.
    fn changed(&self, editor: &EventEditor) -> bool {
        let Some(before) = &self.before else {
            return true;
        };
        let draft = self.draft();
        editor.cover.is_some()
            || draft.name != before.name.trim()
            || draft.about != before.about.trim()
            || draft.start != before.start
            || draft.end != before.end
            || draft.room != before.room
            || draft.stage != before.stage
            || draft.location != before.location.as_deref().unwrap_or_default().trim()
            || draft.repeats != before.repeats
    }

    /// Whether it changes when a repeating event is, which Discord asks
    /// about first.
    fn changes_series(&self) -> bool {
        self.before.as_ref().is_some_and(|before| {
            let (start, end) = self.times.unix();
            self.rule.is_some()
                && (start != before.start || end != before.end || self.rule != before.repeats)
        })
    }

    /// What's wrong with when it is, in Discord's words.
    fn schedule(&self, now: i64) -> Option<&'static str> {
        let (start, end) = self.times.unix();
        match end {
            None if self.venue == Some(Venue::Elsewhere) => {
                Some(tr("End date and time are required."))
            }
            _ if self.before.is_none() && start < now => {
                Some(tr("The start time must be in the future."))
            }
            Some(end) if end < start => Some(tr("The end time must be after the start time.")),
            Some(end) if end < now => Some(tr("The end time must be in the future.")),
            _ => None,
        }
    }

    /// Whether the steps up to and with `step` are done.
    fn done(&self, step: usize, editor: &EventEditor, now: i64) -> bool {
        let place = match self.venue {
            None => false,
            Some(Venue::Elsewhere) => !self.place.trim().is_empty(),
            Some(_) => self.room.is_some(),
        };
        let info = self.schedule(now).is_none()
            && !self.name.trim().is_empty()
            && self.about.text().chars().count() <= ABOUT
            && (self.before.is_none() || self.changed(editor));
        place && (step == 0 || info)
    }
}

impl Events {
    /// Takes in the core's dialogs: the fields of one start as it opens and
    /// go when it closes.
    pub fn sync(&mut self, app: &Application, mention: u32) -> Task<Message> {
        let state = &app.state;
        let mut focus = Task::none();
        match &state.event_editor {
            Some(editor) if self.form.is_none() => {
                let before = editor
                    .event
                    .as_ref()
                    .and_then(|event| known(state, &editor.server, event));
                self.form = Some(Form::new(before));
                focus = iced::widget::operation::focus(crate::app::NOBODY);
            }
            Some(_) => {}
            None => self.form = None,
        }
        match &state.event_move {
            Some(moving) => {
                let same = self
                    .moving
                    .as_ref()
                    .is_some_and(|known| known.event == moving.event && known.date == moving.date);
                if !same {
                    self.moving = known(state, &moving.server, &moving.event).and_then(|event| {
                        let at = event.date(&moving.date)?;
                        let mut plain = event.clone();
                        plain.exceptions.clear();
                        let rule = plain.date(&moving.date)?;
                        let times = Times::new(local(at.start), at.end.map(local));
                        Some(Moving {
                            event: moving.event.clone(),
                            date: moving.date.clone(),
                            rule: (rule.start, rule.end),
                            before: (times.start, times.end),
                            times,
                        })
                    });
                }
            }
            None => self.moving = None,
        }
        match &state.events {
            Some(window) => {
                let events = state
                    .servers
                    .iter()
                    .filter(|known| known.id == window.server)
                    .flat_map(|known| &known.events);
                let mut bodies = HashMap::new();
                for event in events {
                    let kept = self
                        .bodies
                        .remove(&event.id)
                        .filter(|(about, _)| *about == event.about);
                    let body = kept.unwrap_or_else(|| {
                        let body = markdown::parse(&event.about, &[], mention, "event", |_| true);
                        (event.about.clone(), body)
                    });
                    bodies.insert(event.id.clone(), body);
                }
                self.bodies = bodies;
                if self
                    .picking
                    .as_ref()
                    .is_some_and(|picking| !self.bodies.contains_key(&picking.event))
                {
                    self.picking = None;
                }
            }
            None => {
                self.bodies.clear();
                self.more.clear();
                self.picking = None;
                self.copied = None;
            }
        }
        focus
    }

    pub fn update(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        let server = cx
            .state()
            .events
            .as_ref()
            .map(|window| window.server.clone())
            .unwrap_or_default();
        match event {
            Event::Close => {
                if self.picking.take().is_some() {
                    return Task::none();
                }
                let state = cx.state();
                if state.event_move.is_some() {
                    cx.dispatch(Action::CloseEventMove);
                } else if state.event_editor.is_some() {
                    match &mut self.form {
                        Some(form) if form.asking => form.asking = false,
                        _ => cx.dispatch(Action::CloseEventEditor),
                    }
                } else {
                    cx.dispatch(Action::CloseEvents);
                }
                if !is_open(cx.state()) {
                    cx.request(Request::Focus(Focus::Default));
                }
            }
            Event::Show(event, date) => cx.dispatch(Action::ShowEvent { event, date }),
            Event::Guests(guests) => cx.dispatch(Action::ShowEventGuests(guests)),
            Event::Interested(event, date) => {
                let picked = known(cx.state(), &server, &event).and_then(|known| {
                    let id = date.clone().or_else(|| known.date_id())?;
                    let date = known.date(&id)?;
                    // One that's over or canceled leaves only all of them.
                    (!date.canceled && date.start >= known.start).then_some(id)
                });
                match picked {
                    // An answer about that date is taken back; else whether
                    // it's about that date or all of them is asked.
                    Some(date) if cx.state().event_answer(&event, Some(&date)).is_none() => {
                        self.picking = Some(Picking {
                            event,
                            date,
                            all: true,
                        });
                    }
                    date => cx.dispatch(Action::AnswerEvent {
                        server,
                        event,
                        date,
                    }),
                }
            }
            Event::PickAll(all) => {
                if let Some(picking) = &mut self.picking {
                    picking.all = all;
                }
            }
            Event::Pick => {
                if let Some(picking) = self.picking.take() {
                    cx.dispatch(Action::AnswerEvent {
                        server,
                        event: picking.event,
                        date: (!picking.all).then_some(picking.date),
                    });
                }
            }
            Event::More(event) => {
                let shown = self.more.entry(event.clone()).or_insert(EVENT_DATES);
                let had = *shown;
                *shown += EVENT_DATES;
                let dates = known(cx.state(), &server, &event)
                    .map(|known| known.dates(unsigned(now()), had + EVENT_DATES))
                    .unwrap_or_default();
                cx.dispatch(Action::CountEventDates {
                    server,
                    event,
                    dates: dates.into_iter().skip(had).map(|date| date.id).collect(),
                });
            }
            Event::CopyLink(link) => {
                self.copied = Some(link.clone());
                return iced::clipboard::write(link);
            }
            Event::Create => cx.dispatch(Action::EditEvent {
                server,
                event: None,
            }),
            Event::Join(room) => {
                let there = cx.state().voice.room.as_deref() == Some(&*room);
                cx.dispatch(Action::CloseEvents);
                cx.dispatch(Action::CloseEvents);
                cx.dispatch(if there {
                    Action::SelectRoom(room)
                } else {
                    Action::RequestJoinVoice(room)
                });
            }
            Event::PickCover => {
                return Task::perform(
                    async {
                        rfd::AsyncFileDialog::new()
                            .set_title(tr("Upload Cover Image"))
                            .add_filter(tr("Pictures"), &["png", "jpg", "jpeg", "gif", "webp"][..])
                            .pick_file()
                            .await
                            .map(|file| file.path().to_owned())
                    },
                    |path| match path {
                        Some(path) => message(Event::Cover(Some(path))),
                        None => Message::Nothing,
                    },
                );
            }
            Event::Cover(path) => cx.dispatch(Action::EventCover(path)),
            Event::Move => self.save_date(cx),
            // [`update`] opens these over the window.
            Event::Menu { .. } | Event::Start(_) | Event::End(_) | Event::Person(_) => {}
            event => return self.fields(event, cx),
        }
        Task::none()
    }

    /// Saves the date the open dialog moves: only what differs from the
    /// event's rule is its own.
    fn save_date(&mut self, cx: &mut Cx<'_>) {
        let (Some(moving), Some(open)) = (&self.moving, cx.state().event_move.clone()) else {
            return;
        };
        if open.saving || moving.before == (moving.times.start, moving.times.end) {
            return;
        }
        let (start, end) = moving.times.unix();
        cx.dispatch(Action::ChangeEventDate {
            server: open.server,
            event: open.event,
            date: open.date,
            change: EventDateChange::Move {
                start: Some(start).filter(|start| *start != moving.rule.0),
                end: end.filter(|end| Some(*end) != moving.rule.1),
            },
        });
    }

    /// The fields of the dialog that makes an event, and of the one that
    /// moves a date.
    fn fields(&mut self, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
        if let Some(moving) = &mut self.moving {
            match event {
                Event::Drop(drop) => moving.times.drop(drop),
                event => {
                    moving.times.update(&event);
                }
            }
            return Task::none();
        }
        let Some(editor) = cx.state().event_editor.clone() else {
            return Task::none();
        };
        let Some(form) = &mut self.form else {
            return Task::none();
        };
        if editor.saving {
            return Task::none();
        }
        let now = now();
        match event {
            Event::Step(step) if step < form.step => form.step -= 1,
            Event::Back => form.step = form.step.saturating_sub(1),
            Event::Step(_) | Event::Next => {
                if !form.done(form.step, &editor, now) {
                    return Task::none();
                }
                form.times.drop(None);
                if form.step < 2 {
                    form.step += 1;
                    if form.step == 1 {
                        return iced::widget::operation::focus(NAME_FIELD);
                    }
                } else if form.changes_series() {
                    form.asking = true;
                } else {
                    cx.dispatch(Action::SaveEvent(Box::new(form.draft())));
                }
            }
            Event::Sure(sure) => {
                form.asking = false;
                if sure {
                    cx.dispatch(Action::SaveEvent(Box::new(form.draft())));
                }
            }
            Event::Venue(index) => {
                let venues = venues(&cx.client.app, &editor.server);
                let Some(venue) = venues.get(index).map(|(venue, _)| *venue) else {
                    return Task::none();
                };
                if form.active() || form.venue == Some(venue) {
                    return Task::none();
                }
                form.venue = Some(venue);
                form.times.end =
                    (venue == Venue::Elsewhere).then(|| form.times.start + Duration::hours(2));
                form.place.clear();
                form.room = match venue {
                    Venue::Elsewhere => None,
                    _ => form
                        .channels(&cx.client.app, &editor.server)
                        .first()
                        .map(|channel| channel.room.clone()),
                };
                if venue == Venue::Elsewhere {
                    return iced::widget::operation::focus(PLACE_FIELD);
                }
            }
            Event::Room(index) => {
                form.times.drop(None);
                if let Some(channel) = form.channels(&cx.client.app, &editor.server).get(index) {
                    form.room = Some(channel.room.clone());
                }
            }
            Event::Place(place) => form.place = place.chars().take(NAME).collect(),
            Event::Name(name) => form.name = name.chars().take(NAME).collect(),
            // The draft holds the text itself; Enter breaks the line.
            Event::About(_) => {}
            Event::Drop(drop) => form.times.drop(drop),
            Event::Repeat(index) => {
                form.times.drop(None);
                if let Some(repeat) = REPEATS.get(index) {
                    form.set_repeat(*repeat);
                }
            }
            event => {
                if form.times.update(&event) {
                    // The days it comes back on go with when it starts.
                    form.set_repeat(form.repeat());
                }
            }
        }
        Task::none()
    }

    /// Escape closes the one on top, its open list first; Enter goes on.
    pub fn key(&mut self, named: Option<key::Named>, cx: &mut Cx<'_>) -> Task<Message> {
        let times = self
            .moving
            .as_mut()
            .map(|moving| &mut moving.times)
            .or(self.form.as_mut().map(|form| &mut form.times));
        match named {
            Some(key::Named::Escape) => {
                if let Some(times) = times.filter(|times| times.open.is_some()) {
                    times.open = None;
                    return Task::none();
                }
                self.update(Event::Close, cx)
            }
            Some(key::Named::Enter) if self.picking.is_some() => self.update(Event::Pick, cx),
            _ => Task::none(),
        }
    }
}

/// What a press in the events' dialogs does; a menu, a question or a card
/// opens over them.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    use crate::place_menus::{EventAct, event_act, open_event_menu};
    let server = app
        .client
        .state()
        .events
        .as_ref()
        .map(|window| window.server.clone())
        .unwrap_or_default();
    match event {
        Event::Menu {
            event,
            date,
            listed,
            cover,
        } => open_event_menu(app, &server, &event, date, listed, cover),
        Event::Start(event) => event_act(app, &server, &event, None, EventAct::Start),
        Event::End(event) => event_act(app, &server, &event, None, EventAct::End),
        Event::Person(user) => {
            let at = app.pressed.get();
            app.open_card(user, at)
        }
        event => {
            let mut cx = crate::ctx::cx!(app);
            app.events.update(event, &mut cx)
        }
    }
}

/// The places an event can be, in Discord's order, each with why it can't be
/// chosen: a stage only in a community.
fn venues(core: &Application, server: &str) -> Vec<(Venue, Option<&'static str>)> {
    let community = core
        .state
        .servers
        .iter()
        .any(|known| known.id == server && known.community);
    let may = core.may_create_events(server);
    let channels = core.event_channels(server);
    let missing = |stage: bool| {
        if channels.iter().any(|channel| channel.stage == stage) {
            None
        } else if may {
            Some(tr("There are no available channels."))
        } else {
            Some(tr(
                "You do not have the required server or channel permission.",
            ))
        }
    };
    let elsewhere =
        (!may).then(|| tr("You do not have the required server or channel permission."));
    community
        .then(|| (Venue::Stage, missing(true)))
        .into_iter()
        .chain([
            (Venue::Voice, missing(false)),
            (Venue::Elsewhere, elsewhere),
        ])
        .collect()
}

const NTHS: [&str; 5] = [
    i18n::later("first"),
    i18n::later("second"),
    i18n::later("third"),
    i18n::later("fourth"),
    i18n::later("fifth"),
];

/// Which of its weekday in its month a day is, in words.
fn nth(day: NaiveDate) -> &'static str {
    let nth = usize::try_from(day.day().div_ceil(7)).unwrap_or(1);
    tr(NTHS[nth.clamp(1, NTHS.len()) - 1])
}

/// A choice for how often an event that starts then repeats.
fn repeat_choice(repeat: Repeat, start: NaiveDateTime) -> String {
    let at = unsigned(seconds(start));
    let weekday = clock::weekday(at);
    match repeat {
        Repeat::Never => tr("Does not repeat").to_owned(),
        Repeat::Weekly => i18n::fill(tr("Weekly on {}"), &[&weekday]),
        Repeat::Biweekly => i18n::fill(tr("Every other {}"), &[&weekday]),
        Repeat::Monthly => i18n::fill(
            tr("Monthly on the {0} {1}"),
            &[&nth(start.date()), &weekday],
        ),
        Repeat::Yearly => i18n::fill(tr("Annually on {}"), &[&clock::month_day(at)]),
        Repeat::Daily => tr("Every day").to_owned(),
        Repeat::Workdays => tr("Every weekday (Monday to Friday)").to_owned(),
    }
}

/// How often an event repeats, as its card says it.
fn repeats(repeat: Repeat, start: i64) -> Option<String> {
    let at = unsigned(start);
    let weekday = clock::weekday(at);
    Some(match repeat {
        Repeat::Never => return None,
        Repeat::Weekly => i18n::fill(tr("Repeats every {}"), &[&weekday]),
        Repeat::Biweekly => i18n::fill(tr("Repeats every other {}"), &[&weekday]),
        Repeat::Monthly => i18n::fill(
            tr("Repeats monthly on the {0} {1}"),
            &[&nth(local(start).date()), &weekday],
        ),
        Repeat::Yearly => i18n::fill(tr("Repeats every {}"), &[&clock::month_day(at)]),
        Repeat::Daily => tr("Repeats every day").to_owned(),
        Repeat::Workdays => tr("Repeats every weekday (Monday to Friday)").to_owned(),
    })
}

/// How an event stands, which its line of time says and colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Coming,
    /// Within the hour, in so many minutes.
    Soon(i64),
    Active,
    Canceled,
}

fn standing(event: &ServerEvent, date: Option<&EventDate>, now: i64) -> Standing {
    // Only the date the event is at now can be under way.
    let current = date.is_none_or(|date| event.date_id().as_deref() == Some(&*date.id));
    let start = date.map_or(event.start, |date| date.start);
    if date.is_some_and(|date| date.canceled) {
        Standing::Canceled
    } else if event.active && current {
        Standing::Active
    } else if start <= now + SOON {
        Standing::Soon(((start - now) / 60).max(0))
    } else {
        Standing::Coming
    }
}

/// When an event is, in Discord's words.
fn when(
    event: &ServerEvent,
    date: Option<&EventDate>,
    now: i64,
    twelve_hour: bool,
) -> (Standing, String) {
    let (start, end) = date.map_or((event.start, event.end), |date| (date.start, date.end));
    let standing = standing(event, date, now);
    let words = match standing {
        Standing::Soon(0) => tr("Starting soon").to_owned(),
        Standing::Soon(minutes) => i18n::fill(tr("Starting in {}m"), &[&minutes]),
        Standing::Active => {
            let live = if event.room.is_some() {
                tr("Live Now")
            } else {
                tr("Happening Now")
            };
            match end {
                Some(end) => i18n::fill(
                    tr("{0} — Ends {1}"),
                    &[
                        &live,
                        &clock::event(unsigned(end), None, unsigned(now), twelve_hour),
                    ],
                ),
                None => live.to_owned(),
            }
        }
        Standing::Coming | Standing::Canceled => clock::event(
            unsigned(start),
            end.map(unsigned),
            unsigned(now),
            twelve_hour,
        ),
    };
    (standing, words)
}

/// The open one of these dialogs, if any.
pub fn view<'a>(events: &'a Events, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: events, cx }.view()
}

#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Events,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    fn view(self) -> Option<Element<'a, Message>> {
        let state = self.cx.state;
        if state.event_move.is_some() {
            return self.move_view();
        }
        if let Some(editor) = &state.event_editor {
            return self.editor_view(editor);
        }
        if let Some(picking) = &self.s.picking {
            return Some(self.pick_view(picking));
        }
        let window = state.events.as_ref()?;
        match &window.shown {
            Some(shown) => self.shown_view(&window.server, shown),
            None => self.list_view(&window.server),
        }
    }

    fn twelve_hour(self) -> bool {
        self.cx.layout.prefs.twelve_hour()
    }

    /// The server's events, soonest first, with Create Event for who may.
    fn list_view(self, server: &'a str) -> Option<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        let known = self
            .cx
            .state
            .servers
            .iter()
            .find(|known| known.id == server)?;
        let title = match known.events.len() {
            0 => tr("Events").to_owned(),
            count => i18n::trn("{n} Event", "{n} Events", count),
        };
        let mut title = row![
            self.cx.look.glyph(Icon::Calendar, 20, theme.secondary),
            self.cx.look.dialog_title(title, None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if self.cx.app.may_create_events(server) {
            title = title.push(Space::new().width(4)).push(
                action(
                    theme,
                    tr("Create Event"),
                    Kind::Primary,
                    Some(message(Event::Create)),
                )
                .small(),
            );
        }
        let mut body =
            vec![
                self.cx
                    .look
                    .dialog_head_of(title.into(), message(Event::Close), tr("Close")),
            ];
        if known.events.is_empty() {
            body.push(
                column![
                    text(tr("There are no upcoming events."))
                        .size(theme.title_size(18.0))
                        .font(theme.font("headings", BOLD))
                        .color(theme.text),
                    form::note(
                        theme,
                        tr("Schedule an event for any planned activity in your server."),
                    ),
                ]
                .spacing(6)
                .padding([24, 0])
                .align_x(Alignment::Center)
                .width(Length::Fill)
                .into(),
            );
            if self
                .cx
                .app
                .may(server, yapfast_core::chat::Permission::ManageRoles)
            {
                body.push(form::note(
                    theme,
                    tr("You can give other people permission to create events in Server Settings > Roles."),
                ));
            }
        }
        for event in &known.events {
            body.push(self.card(server, event, None));
        }
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            LIST,
            message(Event::Close),
        ))
    }

    /// When an event is and how often it repeats, with its sign.
    fn time_line(
        self,
        event: &ServerEvent,
        date: Option<&EventDate>,
        with_rule: bool,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let (standing, words) = when(event, date, now(), self.twelve_hour());
        let (sign, ink) = match standing {
            Standing::Coming => (theme.accent, theme.text),
            Standing::Soon(_) => (theme.accent, theme.accent),
            Standing::Active => (theme.live, theme.live),
            Standing::Canceled => (theme.danger, theme.text),
        };
        let mut lines = column![text(words).size(14).font(SEMIBOLD).color(ink)].spacing(1);
        if with_rule
            && let Some(rule) = &event.repeats
            && let Some(words) = repeats(rule.repeat(), event.start)
        {
            lines = lines.push(form::note(theme, words));
        }
        row![
            self.cx.look.glyph(Icon::Calendar, 20, sign),
            container(lines).width(Length::Fill),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
    }

    /// An event's cover, cut to `size`: the one picked for it, or its own
    /// once it has come.
    fn cover(
        self,
        event: &ServerEvent,
        picked: Option<&yapfast_core::chat::PickedPicture>,
        size: (f32, f32),
    ) -> Option<Element<'a, Message>> {
        let (width, height) = (size.0 as u32, size.1 as u32);
        let handle = match picked {
            Some(picked) => self.cx.fit(&picked.preview, width, height, true),
            None => self
                .cx
                .picture(event.cover.as_deref()?, width, height, true),
        };
        let theme = self.cx.look.theme;
        let sunken = theme.sunken;
        Some(match handle {
            Some(handle) => Pic::new(handle, iced::Size::new(size.0, size.1))
                .radius(6.0)
                .into(),
            None => container(Space::new())
                .width(size.0)
                .height(size.1)
                .style(move |_| rounded(sunken, 6))
                .into(),
        })
    }

    /// The channel an event is in, or where it is in its own words, which
    /// open a link when they are one.
    fn place(self, event: &ServerEvent) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let line = |icon: Icon, words: String, ink: iced::Color| {
            row![
                self.cx.look.glyph(icon, 18, theme.secondary),
                text(words)
                    .size(14)
                    .color(ink)
                    .wrapping(text::Wrapping::WordOrGlyph),
            ]
            .spacing(6)
            .align_y(Alignment::Center)
        };
        let pressed = |face: iced::widget::Row<'a, Message>, message: Message| {
            button(face)
                .padding(0)
                .on_press(message)
                .style(|_, _| button::Style::default())
                .into()
        };
        match &event.room {
            Some(room) => {
                let name = self
                    .cx
                    .state
                    .rooms
                    .iter()
                    .find(|known| known.id == *room)
                    .map(|known| known.name.clone())
                    .unwrap_or_else(|| tr("Unknown channel").to_owned());
                let icon = if event.stage {
                    Icon::Stage
                } else {
                    Icon::Voice
                };
                pressed(
                    line(icon, name, theme.text),
                    message(Event::Join(room.clone())),
                )
            }
            None => {
                let words = event.location.clone().unwrap_or_default();
                let link = ["https://", "http://"]
                    .iter()
                    .any(|start| words.starts_with(start))
                    && !words.contains(char::is_whitespace);
                if link {
                    pressed(
                        line(Icon::Globe, words.clone(), theme.link),
                        Message::Link(words, iced::Point::ORIGIN),
                    )
                } else {
                    line(Icon::Globe, words, theme.text).into()
                }
            }
        }
    }

    /// What can be done with an event: its menu, its link, and joining it or
    /// saying you're interested.
    fn event_buttons(
        self,
        server: &str,
        event: &ServerEvent,
        date: Option<&EventDate>,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let id = &event.id;
        let mut line = row![self.cx.look.icon_button(
            Icon::Ellipsis,
            tr("Edit"),
            message(Event::Menu {
                event: id.clone(),
                date: date.map(|date| date.id.clone()),
                listed: false,
                cover: false,
            }),
        )]
        .spacing(8)
        .align_y(Alignment::Center);
        if let Some(guild) = yapfast_core::discord::parse_server(server) {
            let link = format!("https://discord.com/events/{guild}/{id}");
            let copied = self.s.copied.as_deref() == Some(&*link);
            line = line.push(
                action(
                    theme,
                    if copied {
                        tr("Copied")
                    } else {
                        tr("Copy Link")
                    },
                    Kind::Plain,
                    Some(message(Event::CopyLink(link))),
                )
                .small(),
            );
        }
        if event.active {
            if let Some(room) = &event.room {
                let there = self.cx.state.voice.room.as_ref() == Some(room);
                let may = self
                    .cx
                    .app
                    .may(room, yapfast_core::chat::Permission::Connect);
                let words = match (may, there) {
                    (false, _) => tr("Channel Locked"),
                    (true, true) => tr("Go To Channel"),
                    (true, false) if event.stage => tr("Listen In"),
                    (true, false) => tr("Join"),
                };
                line = line.push(
                    action(
                        theme,
                        words,
                        Kind::Success,
                        may.then(|| message(Event::Join(room.clone()))),
                    )
                    .small(),
                );
            } else if event.manages {
                line = line.push(
                    action(
                        theme,
                        tr("End Event"),
                        Kind::Plain,
                        Some(message(Event::End(id.clone()))),
                    )
                    .small(),
                );
            }
            return line.into();
        }
        let interested = self
            .cx
            .state
            .interested(id, date.map(|date| date.id.as_str()));
        line = line.push(
            action(
                theme,
                tr("Interested"),
                if interested {
                    Kind::Success
                } else {
                    Kind::Plain
                },
                Some(message(Event::Interested(
                    id.clone(),
                    date.map(|date| date.id.clone()),
                ))),
            )
            .icon(self.cx.look.icon(
                if interested { Icon::Check } else { Icon::Bell },
                16,
                crate::theme::rgb(if interested {
                    theme.on_accent
                } else {
                    theme.text
                }),
            ))
            .small(),
        );
        let start = date.map_or(event.start, |date| date.start);
        if event.manages && start <= now() + START && !date.is_some_and(|date| date.canceled) {
            line = line.push(
                action(
                    theme,
                    tr("Start"),
                    Kind::Primary,
                    Some(message(Event::Start(id.clone()))),
                )
                .small(),
            );
        }
        line.into()
    }

    /// An event in the list, or, with what was picked for its cover, the one
    /// the dialog is about to make.
    fn card(
        self,
        server: &str,
        event: &ServerEvent,
        preview: Option<Option<&yapfast_core::chat::PickedPicture>>,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let date = event.date_id().and_then(|id| event.date(&id));
        let count = self
            .cx
            .state
            .event_interest(event, date.as_ref().map(|date| &*date.id));
        let mut top = row![self.time_line(event, date.as_ref(), true)]
            .spacing(8)
            .align_y(Alignment::Center);
        if preview.is_none() {
            top = top.push(iced::widget::tooltip(
                row![
                    self.cx.look.glyph(Icon::Users, 14, theme.secondary),
                    text(count.to_string()).size(13).color(theme.secondary),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
                controls::tip(theme, interested_words(count)),
                iced::widget::tooltip::Position::Top,
            ));
        }
        let mut words = column![
            text(event.name.clone())
                .size(theme.type_size("names", 16.0))
                .font(theme.font("names", BOLD))
                .color(theme.text)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(4)
        .width(Length::Fill);
        if !event.about.is_empty() {
            // Three lines of it, as a card has room for.
            let look = markdown::Look {
                size: 14.0,
                line_height: 18.0,
                ink: theme.secondary,
            };
            let shown: Element<'a, Message> = match self.s.bodies.get(&event.id) {
                Some((_, body)) if preview.is_none() => {
                    self.cx.body_view(body, usize::MAX, 0, look)
                }
                _ => text(event.about.clone())
                    .size(14)
                    .color(theme.secondary)
                    .into(),
            };
            words = words.push(container(shown).max_height(54.0).clip(true));
        }
        let mut middle = row![words].spacing(12);
        if let Some(cover) = self.cover(event, preview.flatten(), THUMB) {
            let id = event.id.clone();
            let at = date.as_ref().map(|date| date.id.clone());
            middle = middle.push(RightPress::new(cover, move |_| {
                message(Event::Menu {
                    event: id.clone(),
                    date: at.clone(),
                    listed: false,
                    cover: true,
                })
            }));
        }
        let mut body = column![top, middle, form::rule(theme)].spacing(10);
        let mut foot = row![container(self.place(event)).width(Length::Fill).clip(true)]
            .spacing(12)
            .align_y(Alignment::Center);
        if preview.is_none() {
            foot = foot.push(self.event_buttons(server, event, date.as_ref()));
        }
        body = body.push(foot);
        if preview.is_none()
            && let Some(series) = self.series(event, None)
        {
            body = body.push(form::rule(theme)).push(series);
        }
        let ground = theme.sunken;
        if preview.is_some() {
            return container(body)
                .padding(16)
                .width(Length::Fill)
                .style(move |_| rounded(ground, 8))
                .into();
        }
        let shown = button(body)
            .padding(16)
            .width(Length::Fill)
            .on_press(message(Event::Show(
                event.id.clone(),
                date.as_ref().map(|date| date.id.clone()),
            )))
            .style(lit_style(
                Some(ground),
                crate::style::blend(ground, theme.wash(0.04)),
                8.0,
            ));
        let id = event.id.clone();
        let at = date.map(|date| date.id);
        RightPress::new(shown, move |_| {
            message(Event::Menu {
                event: id.clone(),
                date: at.clone(),
                listed: false,
                cover: false,
            })
        })
        .into()
    }

    /// A repeating event's next dates, each with its own menu, the one shown
    /// lit, and more of them on asking.
    fn series(self, event: &ServerEvent, shown: Option<&str>) -> Option<Element<'a, Message>> {
        event.repeats.as_ref()?;
        let theme = self.cx.look.theme;
        let count = self.s.more.get(&event.id).copied().unwrap_or(EVENT_DATES);
        // One more than shows, to know whether there are.
        let mut dates = event.dates(unsigned(now()), count + 1);
        let more = dates.len() > count;
        dates.truncate(count);
        let mut list = column![form::heading(theme, tr("Events in series"))].spacing(4);
        for date in dates {
            let menu = Event::Menu {
                event: event.id.clone(),
                date: Some(date.id.clone()),
                listed: true,
                cover: false,
            };
            let mut line = row![self.time_line(event, Some(&date), false)]
                .spacing(8)
                .align_y(Alignment::Center);
            if date.canceled {
                line = line.push(
                    text(tr("Canceled"))
                        .size(13)
                        .font(SEMIBOLD)
                        .color(theme.danger),
                );
            }
            line = line.push(self.cx.look.icon_button(
                Icon::Ellipsis,
                tr("More options"),
                message(menu.clone()),
            ));
            let lit = shown == Some(&*date.id);
            let press =
                (!date.canceled).then(|| message(Event::Show(event.id.clone(), Some(date.id))));
            let row = button(line)
                .padding([4, 8])
                .width(Length::Fill)
                .on_press_maybe(press)
                .style(lit_style(
                    lit.then(|| theme.wash(0.08)),
                    theme.wash(0.05),
                    6.0,
                ));
            list = list.push(RightPress::new(row, move |_| message(menu.clone())));
        }
        if more {
            list = list.push(
                action(
                    theme,
                    tr("View future events"),
                    Kind::Ghost,
                    Some(message(Event::More(event.id.clone()))),
                )
                .small(),
            );
        }
        Some(list.into())
    }

    /// An event in full: what it's about, or who is interested in it.
    fn shown_view(self, server: &'a str, shown: &'a ShownEvent) -> Option<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        let event = known(self.cx.state, server, &shown.event)?;
        let date = shown
            .date
            .clone()
            .or_else(|| event.date_id())
            .and_then(|id| event.date(&id));
        let count = self
            .cx
            .state
            .event_interest(event, date.as_ref().map(|date| &*date.id));
        let mut body = vec![
            self.cx
                .look
                .dialog_head(event.name.clone(), message(Event::Close)),
        ];
        if let Some(cover) = self.cover(event, None, COVER) {
            let id = event.id.clone();
            let at = date.as_ref().map(|date| date.id.clone());
            body.push(
                RightPress::new(cover, move |_| {
                    message(Event::Menu {
                        event: id.clone(),
                        date: at.clone(),
                        listed: false,
                        cover: true,
                    })
                })
                .into(),
            );
        }
        let tab = |words: String, guests: bool| {
            let on = shown.guests == guests;
            button(
                text(words)
                    .size(14)
                    .font(if on { SEMIBOLD } else { MEDIUM })
                    .color(if on { theme.text } else { theme.secondary }),
            )
            .padding([6, 12])
            .on_press(message(Event::Guests(guests)))
            .style(lit_style(
                on.then(|| theme.wash(0.08)),
                theme.wash(0.05),
                6.0,
            ))
        };
        body.push(
            row![
                tab(tr("Event Info").to_owned(), false),
                tab(i18n::fill(tr("{} Interested"), &[&count]), true),
            ]
            .spacing(4)
            .into(),
        );
        if shown.guests {
            body.push(self.guests(shown, count));
        } else {
            body.push(self.time_line(event, date.as_ref(), true));
            if let Some(known) = self
                .cx
                .state
                .servers
                .iter()
                .find(|known| known.id == server)
            {
                body.push(
                    row![
                        self.cx
                            .avatar(known.icon.as_deref(), &known.name, 20.0, 6.0, 1.0),
                        text(known.name.clone()).size(14).color(theme.text),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center)
                    .into(),
                );
            }
            body.push(self.place(event));
            body.push(
                button(
                    row![
                        self.cx.look.glyph(Icon::Users, 18, theme.secondary),
                        text(interested_words(count)).size(14).color(theme.text),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .padding(0)
                .on_press(message(Event::Guests(true)))
                .style(|_, _| button::Style::default())
                .into(),
            );
            if let Some(name) = event
                .creator
                .as_deref()
                .and_then(|user| self.cx.state.name_in(server, user))
            {
                body.push(form::note(theme, i18n::fill(tr("Created by {}"), &[&name])));
            }
            if let Some((_, words)) = self
                .s
                .bodies
                .get(&event.id)
                .filter(|(about, _)| !about.is_empty())
            {
                body.push(self.cx.body_view(
                    words,
                    usize::MAX,
                    0,
                    markdown::Look {
                        size: 14.0,
                        line_height: 20.0,
                        ink: theme.text,
                    },
                ));
            }
            if let Some(series) = self.series(event, date.as_ref().map(|date| &*date.id)) {
                body.push(form::rule(theme));
                body.push(series);
            }
        }
        body.push(form::rule(theme));
        body.push(
            row![
                Space::new().width(Length::Fill),
                self.event_buttons(server, event, date.as_ref()),
            ]
            .into(),
        );
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDTH,
            message(Event::Close),
        ))
    }

    /// Who is interested in the event shown.
    fn guests(self, shown: &'a ShownEvent, count: u64) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let said = |words: &'static str| {
            container(form::note(theme, tr(words)))
                .padding([24, 0])
                .center_x(Length::Fill)
                .into()
        };
        let people = match &shown.people {
            None => return said("Loading..."),
            Some(Err(_)) => {
                return said(
                    "We are having problems looking up who is interested in this event. Please try again later.",
                );
            }
            Some(Ok(people)) if people.is_empty() => {
                return said("No one's interested in this event yet.");
            }
            Some(Ok(people)) => people,
        };
        let mut list = column![].spacing(2).width(Length::Fill);
        for person in people {
            let user = person.user.clone();
            let spot = self.cx.pressed;
            let face = row![
                self.cx
                    .avatar(person.avatar.as_deref(), &person.name, 24.0, 12.0, 1.0),
                text(person.name.as_str())
                    .size(14)
                    .font(MEDIUM)
                    .color(theme.text),
                text(person.username.as_str())
                    .size(13)
                    .color(theme.secondary),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            let row = button(face)
                .padding([4, 8])
                .width(Length::Fill)
                .on_press(message(Event::Person(user.clone())))
                .style(lit_style(None, theme.wash(0.05), 6.0));
            list = list.push(RightPress::new(row, move |_| {
                Message::PersonMenu(user.clone(), spot.get())
            }));
        }
        let hidden = count.saturating_sub(people.len() as u64);
        if people.len() >= 100 && hidden > 0 {
            list = list.push(form::note(
                theme,
                i18n::trn(
                    "{n} more person is interested.",
                    "{n} more people are interested.",
                    usize::try_from(hidden).unwrap_or(usize::MAX),
                ),
            ));
        }
        container(scroll_view(list).style(crate::style::scrollbar(theme)))
            .max_height(320.0)
            .into()
    }

    /// Whether an answer is about one date of an event or all of them.
    fn pick_view(self, picking: &'a Picking) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let all = self.cx.state.event_answer(&picking.event, None) == Some(true);
        let choice = |title: &'static str| form::Choice {
            title: tr(title).into(),
            description: "".into(),
            colour: None,
            offered: true,
        };
        let body = vec![
            self.cx.look.dialog_head(
                if all {
                    tr("I am not interested in...")
                } else {
                    tr("I am interested in...")
                },
                message(Event::Close),
            ),
            form::options(
                theme,
                vec![
                    choice("All events in this series"),
                    choice("Only this event"),
                ],
                Some(usize::from(!picking.all)),
                true,
                |index| message(Event::PickAll(index == 0)),
            ),
            buttons([
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    Some(message(Event::Close)),
                )
                .into(),
                action(theme, tr("OK"), Kind::Primary, Some(message(Event::Pick)))
                    .ring(true)
                    .into(),
            ]),
        ];
        crate::theme_art::framed_dialog(self.cx, body, WIDTH, message(Event::Close))
    }

    /// The day and time an event starts, or ends: a button that opens a
    /// calendar, and a field with the times of the day.
    fn at_fields(
        self,
        times: &'a Times,
        which: End,
        days: (NaiveDate, NaiveDate),
        enabled: bool,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let at = times.of(which);
        let (day, time) = match which {
            End::Start => (tr("Start Date"), tr("Start Time")),
            End::End => (tr("End Date"), tr("End Time")),
        };
        let open = |drop: Drop| enabled && times.open == Some(drop);
        let card = open(Drop::Day(which)).then(|| {
            form::card(
                theme,
                container(crate::search_popout::calendar(
                    self.cx,
                    times.month,
                    days,
                    move |day| message(Event::Day(which, day)),
                    |by| message(Event::Month(by)),
                ))
                .padding(8),
            )
        });
        let sunken = theme.sunken;
        let ink = if enabled { theme.text } else { theme.muted };
        let edge = theme.form_outline;
        let boxed = move |_: &iced::Theme, _: button::Status| button::Style {
            background: Some(sunken.into()),
            border: iced::Border {
                color: edge,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        };
        let face = button(
            text(clock::day(unsigned(seconds(at))))
                .size(15)
                .color(ink)
                .wrapping(text::Wrapping::None),
        )
        .padding([8, 10])
        .width(Length::Fill)
        .on_press_maybe(enabled.then(|| message(Event::Drop(Some(Drop::Day(which))))))
        .style(boxed);
        let day_field = Popover::new(face, card, Side::Below)
            .width(Width::Own(320.0))
            .gap(4.0)
            .outside(message(Event::Drop(None)));

        let twelve_hour = self.twelve_hour();
        let words = |time: NaiveTime| {
            clock::time_on(unsigned(seconds(at.date().and_time(time))), twelve_hour)
        };
        let typed = times
            .typed
            .as_ref()
            .filter(|(typed, _)| *typed == which)
            .map(|(_, typed)| typed.clone());
        let list = open(Drop::Time(which)).then(|| {
            let mut list = column![].width(Length::Fill);
            for (index, time) in listed_times(at.time()).into_iter().enumerate() {
                let on = time == at.time();
                list = list.push(
                    button(
                        text(words(time))
                            .size(14)
                            .font(if on { SEMIBOLD } else { MEDIUM })
                            .color(theme.text),
                    )
                    .padding([6, 10])
                    .width(Length::Fill)
                    .on_press(message(Event::Time(which, index)))
                    .style(lit_style(
                        on.then(|| theme.wash(0.08)),
                        theme.wash(0.05),
                        4.0,
                    )),
                );
            }
            form::card(
                theme,
                container(
                    scroll_view(list)
                        .id(iced::widget::Id::new("event-times"))
                        .style(crate::style::scrollbar(theme)),
                )
                .max_height(240.0)
                .padding(4),
            )
        });
        let shown = typed.unwrap_or_else(|| words(at.time()));
        let input = form::field(
            theme,
            TIME_FIELDS[usize::from(which == End::End)],
            "",
            &shown,
        )
        .padding([8.0, 10.0])
        .on_input_maybe(enabled.then_some(move |typed| message(Event::Typed(which, typed))));
        let opener = self
            .cx
            .look
            .icon_button(
                Icon::ChevronDown,
                time,
                enabled.then(|| message(Event::Drop(Some(Drop::Time(which))))),
            )
            .size(24.0, 16);
        let time_field = Popover::new(
            row![input, opener].spacing(4).align_y(Alignment::Center),
            list,
            Side::Below,
        )
        .width(Width::Same)
        .gap(4.0)
        .outside(message(Event::Drop(None)));
        row![
            column![form::heading(theme, day), day_field]
                .spacing(6)
                .width(Length::Fill),
            column![form::heading(theme, time), time_field]
                .spacing(6)
                .width(Length::Fill),
        ]
        .spacing(12)
        .into()
    }

    /// Moves one date of a repeating event.
    fn move_view(self) -> Option<Element<'a, Message>> {
        let open = self.cx.state.event_move.as_ref()?;
        let moving = self.s.moving.as_ref()?;
        let theme = self.cx.look.theme;
        let today = Local::now().date_naive();
        let last = today + Duration::days(AHEAD_REPEATING);
        let times = &moving.times;
        let mut body = vec![
            self.cx
                .look
                .dialog_head(tr("Edit this Event"), message(Event::Close)),
            self.at_fields(times, End::Start, (today, last), true),
        ];
        if times.end.is_some() {
            body.push(self.at_fields(times, End::End, (times.start.date(), last), true));
        }
        if let Some(error) = &open.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        let changed = moving.before != (times.start, times.end);
        body.push(buttons([
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(message(Event::Close)),
            )
            .into(),
            action(
                theme,
                tr("Save Event"),
                Kind::Primary,
                (changed && !open.saving).then(|| message(Event::Move)),
            )
            .into(),
        ]));
        Some(crate::theme_art::framed_dialog(
            self.cx,
            body,
            WIDTH,
            message(Event::Close),
        ))
    }

    /// The dialog that makes an event or changes one: where it is, what it's
    /// about, and how it looks; then the new one's link.
    fn editor_view(self, editor: &'a EventEditor) -> Option<Element<'a, Message>> {
        let form = self.s.form.as_ref()?;
        let theme = self.cx.look.theme;
        let close = message(Event::Close);
        if let Some(link) = &editor.made {
            return Some(self.made_view(link));
        }
        if form.asking {
            let body = vec![
                self.cx
                    .look
                    .dialog_head(tr("Edit all Events in this Series"), close.clone()),
                form::note(theme, tr("Are you sure you want to edit this event?")),
                form::note_in(
                    tr("Editing this event will also update all events in this series."),
                    theme.text,
                ),
                buttons([
                    action(
                        theme,
                        tr("Never Mind"),
                        Kind::Ghost,
                        Some(message(Event::Sure(false))),
                    )
                    .into(),
                    action(
                        theme,
                        tr("Save Event"),
                        Kind::Primary,
                        Some(message(Event::Sure(true))),
                    )
                    .into(),
                ]),
            ];
            return Some(crate::theme_art::framed_dialog(self.cx, body, WIDTH, close));
        }
        let now = now();
        let step = form.step;
        let done = form.done(step, editor, now);
        let steps = [tr("Location"), tr("Event Info"), tr("Review")];
        let mut head = row![].spacing(8).width(Length::Fill);
        for (index, name) in steps.into_iter().enumerate() {
            let on = index == step;
            let bar = if index <= step {
                theme.accent
            } else {
                theme.wash(0.12)
            };
            let usable = index < step || (index > step && done);
            head = head.push(
                button(
                    column![
                        container(Space::new())
                            .width(Length::Fill)
                            .height(4)
                            .style(move |_| rounded(bar, 2)),
                        text(name).size(12).font(MEDIUM).color(if on {
                            theme.accent
                        } else {
                            theme.secondary
                        }),
                    ]
                    .spacing(6),
                )
                .padding(0)
                .width(Length::Fill)
                .on_press_maybe(usable.then(|| message(Event::Step(index))))
                .style(|_, _| button::Style::default()),
            );
        }
        let mut body: Vec<Element<'a, Message>> = vec![head.into()];
        let title = |title: &'static str, words: &'static str| {
            column![
                self.cx.look.dialog_title(tr(title), None),
                form::note(theme, tr(words)),
            ]
            .spacing(4)
            .into()
        };
        match step {
            0 => {
                body.push(title(
                    "Where is your event?",
                    "So no one gets lost on where to go.",
                ));
                self.where_step(&mut body, editor, form);
            }
            1 => {
                body.push(title(
                    "What's your event about?",
                    "Fill out the details of your event.",
                ));
                self.about_step(&mut body, editor, form, now);
            }
            _ => {
                let draft = form.draft();
                let event = ServerEvent {
                    id: String::new(),
                    name: draft.name,
                    start: draft.start,
                    end: draft.end,
                    about: draft.about,
                    stage: draft.stage,
                    location: Some(draft.location).filter(|place| !place.is_empty()),
                    rule: draft.repeats.as_ref().map(Recurrence::text),
                    repeats: draft.repeats,
                    cover: form
                        .before
                        .as_ref()
                        .filter(|_| editor.cover.is_none())
                        .and_then(|before| before.cover.clone()),
                    room: draft.room.clone(),
                    ..ServerEvent::default()
                };
                let picked = editor.cover.as_ref().and_then(Option::as_ref);
                body.push(self.card(&editor.server, &event, Some(picked)));
                let words = match draft
                    .room
                    .and_then(|room| self.cx.state.rooms.iter().find(|known| known.id == room))
                {
                    Some(room) => i18n::fill(
                        tr("When it's time, visit {} to start the event!"),
                        &[&room.name],
                    ),
                    None => tr("This event will auto start when it's time.").to_owned(),
                };
                body.push(
                    column![
                        self.cx
                            .look
                            .dialog_title(tr("Here's a preview of your event."), None),
                        form::note(theme, words),
                    ]
                    .spacing(4)
                    .into(),
                );
            }
        }
        if let Some(error) = &editor.error {
            body.push(form::note_in(error.as_str(), theme.danger));
        }
        let main = match (step, &editor.event) {
            (2, Some(_)) => tr("Save Event"),
            (2, None) => tr("Create Event"),
            _ => tr("Next"),
        };
        let mut foot = row![].spacing(8).align_y(Alignment::Center);
        if step > 0 {
            foot = foot.push(action(
                theme,
                tr("Back"),
                Kind::Ghost,
                (!editor.saving).then(|| message(Event::Back)),
            ));
        }
        foot = foot
            .push(Space::new().width(Length::Fill))
            .push(action(
                theme,
                tr("Cancel"),
                Kind::Plain,
                Some(close.clone()),
            ))
            .push(action(
                theme,
                main,
                Kind::Primary,
                (done && !editor.saving && !editor.reading_cover).then(|| message(Event::Next)),
            ));
        body.push(foot.into());
        Some(crate::theme_art::framed_dialog(self.cx, body, WIDTH, close))
    }

    /// Location: a stage or voice channel, or somewhere else.
    fn where_step(
        self,
        body: &mut Vec<Element<'a, Message>>,
        editor: &'a EventEditor,
        form: &'a Form,
    ) {
        let theme = self.cx.look.theme;
        let venues = venues(self.cx.app, &editor.server);
        let chosen = venues
            .iter()
            .position(|(venue, _)| Some(*venue) == form.venue);
        let choices = venues
            .iter()
            .map(|(venue, why)| {
                let (title, words) = match venue {
                    Venue::Stage => (
                        tr("Stage Channel"),
                        tr("Great for larger community audio events."),
                    ),
                    Venue::Voice => (
                        tr("Voice Channel"),
                        tr("Hang out with voice, video, screenshare, and Go Live."),
                    ),
                    Venue::Elsewhere => (
                        tr("Somewhere Else"),
                        tr("Text channel, external link, or in-person location."),
                    ),
                };
                form::Choice {
                    title: title.into(),
                    description: why.unwrap_or(words).into(),
                    colour: None,
                    offered: why.is_none(),
                }
            })
            .collect();
        body.push(form::options(
            theme,
            choices,
            chosen,
            !form.active(),
            |index| message(Event::Venue(index)),
        ));
        if form.active() {
            body.push(form::note(
                theme,
                tr("You cannot edit the location type of an event after it starts."),
            ));
        }
        match form.venue {
            None => {}
            Some(Venue::Elsewhere) => {
                body.push(form::heading(theme, tr("Enter a location")));
                body.push(
                    form::field(
                        theme,
                        PLACE_FIELD,
                        tr("Add a location, link, or something."),
                        &form.place,
                    )
                    .padding([8.0, 10.0])
                    .on_input(|place| message(Event::Place(place)))
                    .on_submit(message(Event::Next))
                    .into(),
                );
            }
            Some(venue) => {
                let channels = form.channels(self.cx.app, &editor.server);
                let current = channels
                    .iter()
                    .position(|channel| Some(&channel.room) == form.room.as_ref());
                body.push(form::heading(
                    theme,
                    if venue == Venue::Stage {
                        tr("Stage channel")
                    } else {
                        tr("Select a channel")
                    },
                ));
                body.push(
                    form::dropdown(
                        channels
                            .iter()
                            .map(|channel| channel.name.clone())
                            .collect(),
                        current,
                        form.times.open == Some(Drop::Channel),
                        message(Event::Drop(Some(Drop::Channel))),
                        |index| message(Event::Room(index)),
                    )
                    .enabled(!form.active())
                    .view(self.cx.look),
                );
                if current
                    .and_then(|current| channels.get(current))
                    .is_some_and(|channel| channel.private)
                {
                    body.push(form::note(
                        theme,
                        tr("Events in private channels will only be visible to people who can access that channel."),
                    ));
                }
            }
        }
    }

    /// Event Info: its name, when it is, how often it repeats, what it's
    /// about and its cover.
    fn about_step(
        self,
        body: &mut Vec<Element<'a, Message>>,
        editor: &'a EventEditor,
        form: &'a Form,
        now: i64,
    ) {
        let theme = self.cx.look.theme;
        let times = &form.times;
        body.push(form::heading(theme, tr("Event Topic")));
        body.push(
            form::field(theme, NAME_FIELD, tr("What's your event?"), &form.name)
                .padding([8.0, 10.0])
                .on_input(|name| message(Event::Name(name)))
                .into(),
        );
        let today = Local::now().date_naive();
        let last = today
            + Duration::days(if form.rule.is_some() {
                AHEAD_REPEATING
            } else {
                AHEAD
            });
        body.push(self.at_fields(times, End::Start, (today, last), !form.active()));
        if form.venue == Some(Venue::Elsewhere) {
            body.push(self.at_fields(times, End::End, (times.start.date(), last), true));
        }
        body.push(form::heading(theme, tr("Event Frequency")));
        // Discord leaves the working days out for one at the weekend.
        let weekend = times.start.weekday().num_days_from_monday() >= 5;
        let offered = if weekend {
            &REPEATS[..REPEATS.len() - 1]
        } else {
            &REPEATS[..]
        };
        body.push(
            form::dropdown(
                offered
                    .iter()
                    .map(|repeat| repeat_choice(*repeat, times.start))
                    .collect(),
                offered.iter().position(|repeat| *repeat == form.repeat()),
                times.open == Some(Drop::Repeat),
                message(Event::Drop(Some(Drop::Repeat))),
                |index| message(Event::Repeat(index)),
            )
            .view(self.cx.look),
        );
        if let Some(wrong) = form.schedule(now) {
            body.push(form::note_in(wrong, theme.danger));
        }
        let left = ABOUT as i64 - form.about.text().chars().count() as i64;
        body.push(form::heading(theme, tr("Description")));
        body.push(form::area(
            theme,
            &form.about,
            ABOUT_FIELD,
            tr("Tell people a little more about your event. Markdown, new lines, and links are supported."),
            left,
            true,
            |event| message(Event::About(event)),
        ));
        body.push(form::heading(theme, tr("Cover Image")));
        body.push(form::note(
            theme,
            tr("We recommend an image that's at least 800px wide and 320px tall."),
        ));
        let own = form.before.clone().unwrap_or_default();
        let picked = editor.cover.as_ref().and_then(Option::as_ref);
        let has = match &editor.cover {
            Some(cover) => cover.is_some(),
            None => own.cover.is_some(),
        };
        if let Some(cover) = has.then(|| self.cover(&own, picked, COVER)).flatten() {
            body.push(cover);
        }
        let busy = editor.saving || editor.reading_cover;
        let mut line = row![action(
            theme,
            if has {
                tr("Change Image")
            } else {
                tr("Upload Cover Image")
            },
            Kind::Plain,
            (!busy).then(|| message(Event::PickCover)),
        )]
        .spacing(8);
        if has {
            line = line.push(action(
                theme,
                tr("Remove Image"),
                Kind::Ghost,
                (!busy).then(|| message(Event::Cover(None))),
            ));
        }
        body.push(line.into());
    }

    /// The link to the event just made.
    fn made_view(self, link: &'a str) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let copied = self.s.copied.as_deref() == Some(link);
        let sunken = theme.sunken;
        let shown = self.cx.cover(
            crate::privacy::Detail::Invites,
            text(link)
                .size(15)
                .color(theme.text)
                .wrapping(text::Wrapping::None),
        );
        let body = vec![
            self.cx
                .look
                .dialog_head(tr("All set. Now share your event!"), message(Event::Close)),
            form::note(
                theme,
                tr(
                    "Copy the event link below to invite people to your event. This also acts as a server invite link.",
                ),
            ),
            container(
                row![
                    container(shown).width(Length::Fill).clip(true),
                    action(
                        theme,
                        if copied { tr("Copied") } else { tr("Copy") },
                        if copied { Kind::Plain } else { Kind::Primary },
                        Some(message(Event::CopyLink(link.to_owned()))),
                    ),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .padding(Padding {
                left: 12.0,
                right: 4.0,
                ..Padding::ZERO
            })
            .height(44)
            .align_y(Alignment::Center)
            .style(move |_| rounded(sunken, 8))
            .into(),
            form::note(theme, tr("Your invite link expires in 7 days.")),
        ];
        crate::theme_art::framed_dialog(self.cx, body, WIDTH, message(Event::Close))
    }
}

/// How many people are interested, in words.
fn interested_words(count: u64) -> String {
    i18n::trn(
        "{n} person is interested",
        "{n} people are interested",
        usize::try_from(count).unwrap_or(usize::MAX),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2030, 1, day)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap()
    }

    #[test]
    fn a_time_reads_however_it_is_typed() {
        let time = |hour, minute| NaiveTime::from_hms_opt(hour, minute, 0);
        for (typed, read) in [
            ("20:00", time(20, 0)),
            ("8.15", time(8, 15)),
            ("2030", time(20, 30)),
            ("8", time(8, 0)),
            ("8 pm", time(20, 0)),
            ("12:30 AM", time(0, 30)),
            ("12pm", time(12, 0)),
            ("25:00", None),
            ("13 pm", None),
            ("8:5", None),
            ("later", None),
            ("", None),
        ] {
            assert_eq!(read_time(typed), read, "{typed}");
        }
    }

    #[test]
    fn a_new_event_starts_at_a_whole_hour() {
        assert_eq!(next_hour(at(4, 19, 12)), at(4, 20, 0));
        assert_eq!(next_hour(at(4, 19, 40)), at(4, 21, 0));
        assert_eq!(next_hour(at(4, 23, 0)), at(5, 0, 0));
    }

    #[test]
    fn an_end_never_comes_before_its_start() {
        let mut times = Times::new(at(4, 20, 0), Some(at(4, 22, 0)));
        times.update(&Event::Day(End::Start, at(6, 0, 0).date()));
        assert_eq!(times.start, at(6, 20, 0));
        assert_eq!(times.end, Some(at(6, 21, 0)));
        // A quarter at a time, with the one it has in its place.
        times.update(&Event::Typed(End::Start, "19:07".into()));
        assert_eq!(times.start, at(6, 19, 7));
        let times = listed_times(times.start.time());
        assert_eq!(times.len(), 97);
        assert!(times.is_sorted());
    }
}
