//! A server's events window against Discord's, by its desktop client of 29
//! December 2026: the list and one event in full, being interested in one or
//! in one of its dates, the rows of an event's menu and what they do, and
//! the dialogs that make, change and move one.

use iced::keyboard::{Key, key::Named};
use iced_test::Simulator;
use serde_json::{Value, json};
use yapfast_core::{
    application::{Action, Navigation},
    chat::{
        Command, DiscordCommand, Event as Told, EventAsk, EventChange, EventCounts,
        EventDateChange, EventDraft, EventGuest, EventTold, Repeat,
    },
    yapfast_discord::ready::{self, Channel, permission},
};

use super::{
    clipboard_writes, interact, right_click,
    server::{SERVER, discord_server},
    shows,
};
use crate::{
    app::{App, Message},
    dialogs::Asking,
    menus::{Event as Menu, MenuRow},
};

/// Noon on Tuesday 1 January 2030, and a day later.
const NOON: i64 = 1_893_499_200;
const DAY: i64 = 24 * 60 * 60;

fn iso(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .expect("a time")
        .to_rfc3339()
}

/// One event somewhere, two hours long.
fn once() -> Value {
    json!({
        "id": "1", "name": "Movie night", "status": 1, "entity_type": 3,
        "scheduled_start_time": iso(NOON), "scheduled_end_time": iso(NOON + 7200),
        "entity_metadata": {"location": "The cinema"},
        "description": "Bring snacks", "user_count": 3, "creator_id": "7",
    })
}

/// One in the Lounge every Tuesday.
fn weekly() -> Value {
    json!({
        "id": "2", "name": "Quiz", "status": 1, "entity_type": 2, "channel_id": "14",
        "scheduled_start_time": iso(NOON), "scheduled_end_time": null,
        "user_count": 5,
        "recurrence_rule": {"start": iso(NOON), "end": null, "frequency": 2,
                            "interval": 1, "by_weekday": [1]},
    })
}

fn with(mut event: Value, change: Value) -> Value {
    let (event_fields, change) = (event.as_object_mut().unwrap(), change);
    for (name, value) in change.as_object().unwrap() {
        event_fields.insert(name.clone(), value.clone());
    }
    event
}

/// The test server with `events`, open at its channels.
fn server(rights: u64, events: Value) -> (App, tempfile::TempDir) {
    let (mut app, folder) = discord_server(rights, |server, _| {
        server.community = true;
        server.events = std::sync::Arc::new(ready::scheduled_events(&events));
        server.voice_channels.push(Channel {
            channel_type: Some(13),
            id: "16".into(),
            name: "Stage".into(),
            position: 2,
            parent: Some("4".into()),
            stage: true,
            ..Default::default()
        });
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    app.client.sent.clear();
    (app, folder)
}

/// The same, its events window opened.
fn opened(rights: u64, events: Value) -> (App, tempfile::TempDir) {
    let (mut app, folder) = server(rights, events);
    app.client.dispatch(Action::OpenEvents {
        server: SERVER.into(),
        event: None,
    });
    let _ = app.sync();
    app.client.sent.clear();
    (app, folder)
}

fn press(app: &mut App, words: &str) {
    interact(app, |ui| {
        ui.click(words).unwrap_or_else(|_| panic!("no {words:?}"));
    });
}

fn escape(app: &mut App) {
    let _ = app.update(Message::Key(Key::Named(Named::Escape), Default::default()));
}

/// What was asked of Discord about events since the last look.
fn asked(app: &mut App) -> Vec<EventAsk> {
    std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::ServerEvents { guild, ask }) => {
                assert_eq!(guild, "10");
                Some(*ask)
            }
            _ => None,
        })
        .collect()
}

fn told(app: &mut App, told: EventTold) {
    app.client.apply(Told::ServerEvents {
        guild: "10".into(),
        told: Box::new(told),
    });
    let _ = app.sync();
}

/// The id of the date `after` days past the first.
fn date(app: &App, after: i64) -> String {
    let state = app.client.state();
    let known = state.servers.iter().find(|known| known.id == SERVER);
    let event = &known.expect("the server").events[0];
    let dates = event.dates(0, 60);
    let at = dates.iter().find(|date| date.start == NOON + after * DAY);
    at.expect("such a date").id.clone()
}

fn open_menu(app: &mut App, date: Option<String>, listed: bool, cover: bool) {
    let event = app.client.state().servers[0].events[0].id.clone();
    let _ = crate::place_menus::open_event_menu(app, SERVER, &event, date, listed, cover);
}

/// The rows by the lines between them; a row with a list has it after a
/// colon, and one that can't be chosen is in brackets.
fn rows(app: &App) -> Vec<Vec<String>> {
    fn name(row: &MenuRow) -> String {
        if row.disabled {
            format!("({})", row.label)
        } else {
            row.label.to_string()
        }
    }
    let mut groups: Vec<Vec<String>> = Vec::new();
    for row in &app.win.menu.as_ref().expect("a menu").rows {
        if groups.is_empty() || row.separated {
            groups.push(Vec::new());
        }
        let mut words = name(row);
        if !row.submenu.is_empty() {
            let under: Vec<_> = row.submenu.iter().map(name).collect();
            words = format!("{words}: {}", under.join(", "));
        }
        groups.last_mut().unwrap().push(words);
    }
    groups
}

fn choose(app: &mut App, path: &[&str]) {
    fn at(rows: &[MenuRow], label: &str) -> usize {
        let found = rows.iter().position(|row| row.label == label);
        found.unwrap_or_else(|| panic!("no {label:?}"))
    }
    let rows = app.win.menu.as_ref().expect("a menu").rows.clone();
    let row = at(&rows, path[0]);
    let _ = app.update(Message::Menu(Menu::Choose(row)));
    if let Some(label) = path.get(1) {
        let under = at(&rows[row].submenu, label);
        let _ = app.update(Message::Menu(Menu::SubChoose(under)));
    }
}

const CALENDAR: &str = "Add to Calendar: Add to Google Calendar, Download ICS file, Add to Yahoo, \
                        Add to Outlook";
const EDIT: &str = "Edit Event: Edit this Event, Edit all Events in this Series";
const CANCEL: &str = "Cancel Event: Cancel this Event, Cancel all Events in this Series";
const LINKS: &str = "Copy Event Link: Copy Link for Only this Event, Copy Link for all Events";

#[test]
fn the_window_lists_the_events_and_shows_one_in_full() {
    let (mut app, _folder) = server(0, json!([once(), weekly()]));
    press(&mut app, "2 Events");
    // Its answers and counts are asked as it opens.
    let asks = asked(&mut app);
    assert!(matches!(asks[0], EventAsk::Answers), "{asks:?}");
    let counted = asks.iter().find_map(|ask| match ask {
        EventAsk::Counts { event, dates } if event == "2" => Some(dates.len()),
        _ => None,
    });
    assert_eq!(counted, Some(4), "{asks:?}");
    for words in ["2 Events", "Movie night", "The cinema", "Copy Link"] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Create Event"), "not to who may not");

    // Pressed, it shows in full, with who is interested beside.
    press(&mut app, "Movie night");
    for words in ["Event Info", "3 Interested", "3 people are interested"] {
        assert!(shows(&app, words), "{words}");
    }
    press(&mut app, "3 Interested");
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Guests { event, date: None }] if event == "1"),
        "{asks:?}"
    );
    assert!(shows(&app, "Loading..."));
    let guests = |result| EventTold::Guests {
        event: "1".into(),
        date: None,
        result,
    };
    told(&mut app, guests(Ok(vec![])));
    assert!(shows(&app, "No one's interested in this event yet."));
    told(
        &mut app,
        guests(Ok(vec![EventGuest {
            user: "20".into(),
            name: "Ada".into(),
            username: "ada_l".into(),
            avatar: None,
        }])),
    );
    assert!(shows(&app, "Ada") && shows(&app, "ada_l"));
    told(&mut app, guests(Err("no".into())));
    assert!(shows(
        &app,
        "We are having problems looking up who is interested in this event. Please try again later."
    ));

    // Escape goes back to the list, then closes it.
    escape(&mut app);
    assert!(shows(&app, "2 Events") && !shows(&app, "Event Info"));
    escape(&mut app);
    assert!(app.client.state().events.is_none());
}

#[test]
fn a_repeating_event_lists_its_next_dates() {
    let moved = with(
        weekly(),
        json!({"guild_scheduled_event_exceptions": [
            {"event_exception_id": yapfast_core::yapfast_discord::scheduled_event::date_id(
                NOON + 7 * DAY), "is_canceled": true}
        ]}),
    );
    let (mut app, _folder) = opened(0, json!([moved]));
    for words in [
        "Repeats every Tuesday",
        "Events in series",
        "Canceled",
        "View future events",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    // Four at first, and four more each time, counted as they show.
    let _ = app.update(Message::ServerEvents(crate::events::Event::More(
        "2".into(),
    )));
    let next = [
        date(&app, 28),
        date(&app, 35),
        date(&app, 42),
        date(&app, 49),
    ];
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Counts { event, dates }]
            if event == "2" && *dates == next),
        "{asks:?}"
    );
}

#[test]
fn interested_answers_at_once_and_goes_back_when_refused() {
    let (mut app, _folder) = opened(0, json!([once()]));
    let count = |app: &App| {
        let state = app.client.state();
        state.event_interest(&state.servers[0].events[0], None)
    };
    press(&mut app, "Interested");
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Answer { event, date: None, interested: Some(true), before: None }]
            if event == "1"),
        "{asks:?}"
    );
    assert!(app.client.state().interested("1", None));
    assert_eq!(count(&app), 4);
    // Pressed again it's taken back.
    press(&mut app, "Interested");
    let asks = asked(&mut app);
    assert!(
        matches!(
            &asks[..],
            [EventAsk::Answer {
                interested: None,
                before: Some(true),
                ..
            }]
        ),
        "{asks:?}"
    );
    assert_eq!(count(&app), 3);
    // Refused, it goes back to what it was, and says why.
    told(
        &mut app,
        EventTold::Answered {
            event: "1".into(),
            date: None,
            before: Some(true),
            error: Some("Not now".into()),
        },
    );
    assert!(app.client.state().interested("1", None));
    assert_eq!(count(&app), 4);
    assert_eq!(app.client.state().notice.as_deref(), Some("Not now"));
}

#[test]
fn a_repeating_event_asks_which_dates_an_answer_is_about() {
    let (mut app, _folder) = opened(0, json!([weekly()]));
    let first = date(&app, 0);
    let second = date(&app, 7);
    told(
        &mut app,
        EventTold::Counts {
            event: "2".into(),
            counts: EventCounts {
                event: 5,
                dates: vec![(first.clone(), 5), (second.clone(), 2)],
            },
        },
    );
    let count = |app: &App, date: &str| {
        let state = app.client.state();
        state.event_interest(&state.servers[0].events[0], Some(date))
    };
    assert_eq!((count(&app, &first), count(&app, &second)), (5, 2));

    // Escape answers nothing.
    press(&mut app, "Interested");
    assert!(shows(&app, "I am interested in..."));
    escape(&mut app);
    assert!(!shows(&app, "I am interested in..."));
    assert!(asked(&mut app).is_empty());

    // All of them, as it opens.
    press(&mut app, "Interested");
    press(&mut app, "OK");
    let asks = asked(&mut app);
    assert!(
        matches!(
            &asks[..],
            [EventAsk::Answer {
                date: None,
                interested: Some(true),
                ..
            }]
        ),
        "{asks:?}"
    );
    assert!(app.client.state().interested("2", Some(&second)));
    assert_eq!((count(&app, &first), count(&app, &second)), (6, 3));

    // Then not this one.
    press(&mut app, "Interested");
    assert!(shows(&app, "I am not interested in..."));
    press(&mut app, "Only this event");
    press(&mut app, "OK");
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Answer { date: Some(date), interested: Some(false), .. }]
            if *date == first),
        "{asks:?}"
    );
    assert!(!app.client.state().interested("2", Some(&first)));
    assert!(app.client.state().interested("2", Some(&second)));
    assert_eq!((count(&app, &first), count(&app, &second)), (5, 3));
}

#[test]
fn other_peoples_answers_count_as_they_come() {
    let (mut app, _folder) = opened(0, json!([weekly()]));
    let (first, second) = (date(&app, 0), date(&app, 7));
    told(
        &mut app,
        EventTold::Counts {
            event: "2".into(),
            counts: EventCounts {
                event: 5,
                dates: vec![(first.clone(), 5), (second.clone(), 5)],
            },
        },
    );
    let count = |app: &App, date: Option<&str>| {
        let state = app.client.state();
        state.event_interest(&state.servers[0].events[0], date)
    };
    let heard = |date: Option<&String>, interested, me, added| EventTold::Heard {
        event: "2".into(),
        date: date.cloned(),
        interested,
        me,
        added,
    };
    told(&mut app, heard(None, true, false, true));
    assert_eq!(count(&app, None), 6);
    // Someone can't make one of the dates.
    told(&mut app, heard(Some(&second), false, false, true));
    assert_eq!(
        (count(&app, Some(&first)), count(&app, Some(&second))),
        (6, 5)
    );
    told(&mut app, heard(Some(&second), false, false, false));
    told(&mut app, heard(None, true, false, false));
    assert_eq!((count(&app, None), count(&app, Some(&second))), (5, 5));

    // This account's own answer comes back from Discord, and counts once.
    press(&mut app, "Interested");
    press(&mut app, "OK");
    assert_eq!(count(&app, None), 6);
    told(&mut app, heard(None, true, true, true));
    assert_eq!(count(&app, None), 6);
    // Taken back on another device.
    told(&mut app, heard(None, true, true, false));
    assert_eq!(count(&app, None), 5);
    assert!(!app.client.state().interested("2", None));
}

#[test]
fn a_link_to_one_date_opens_that_date() {
    let (mut app, _folder) = server(0, json!([once(), weekly()]));
    let events = app.client.state().servers[0].events.clone();
    let weekly = events.iter().find(|event| event.id == "2").unwrap();
    let date = weekly.dates(yapfast_core::clock::now_ms() / 1000, 8)[1]
        .id
        .clone();
    let mut open = |event: &str, date: Option<&String>| {
        app.client.dispatch(Action::OpenEventLink {
            guild: "10".into(),
            event: event.into(),
            date: date.cloned(),
        });
        let state = app.client.state();
        let window = state.events.as_ref().and_then(|window| {
            let shown = window.shown.as_ref()?;
            Some((shown.event.clone(), shown.date.clone()))
        });
        (window, state.scheduled_event.is_some())
    };
    assert_eq!(
        open("2", Some(&date)),
        (Some(("2".into(), Some(date.clone()))), false)
    );
    app.client.dispatch(Action::CloseEvents);
    // The whole series, and an event this account doesn't know of, are looked
    // up as before.
    let mut open = |event: &str, date: Option<&String>| {
        app.client.dispatch(Action::OpenEventLink {
            guild: "10".into(),
            event: event.into(),
            date: date.cloned(),
        });
        app.client.state().events.is_none() && app.client.state().scheduled_event.is_some()
    };
    assert!(open("2", None));
    assert!(open("99", Some(&date)));
}

#[test]
fn an_events_menu_is_discords() {
    // To who may only look.
    let (mut app, _folder) = opened(0, json!([once()]));
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [[CALENDAR, "Copy Event Link"]]);

    // To who manages events, and with Developer Mode on.
    let manage = permission::MANAGE_EVENTS;
    let (mut app, _folder) = opened(manage, json!([with(once(), json!({"image": "ab"}))]));
    let managed = [
        CALENDAR,
        "Start Event",
        "Edit Event",
        "Cancel Event",
        "Copy Event Link",
    ];
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [managed]);
    app.layout.developer_mode = true;
    open_menu(&mut app, None, false, true);
    assert_eq!(
        rows(&app),
        [&managed[..], &["Copy Image Link"], &["Copy Event ID"]]
    );

    // Create Events manages one's own alone.
    let create = permission::CREATE_EVENTS;
    let (mut app, _folder) = opened(create, json!([once()]));
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [[CALENDAR, "Copy Event Link"]]);
    let own = with(once(), json!({"creator_id": "1"}));
    let (mut app, _folder) = opened(create, json!([own]));
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [managed]);

    // Under way: ended from the menu only in a channel, as somewhere else
    // has a button for it.
    let live = json!({"status": 2});
    let (mut app, _folder) = opened(manage, json!([with(once(), live)]));
    assert!(shows(&app, "End Event"));
    interact(&mut app, |ui| {
        assert!(super::starting(ui, "Happening Now").is_some());
    });
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [["Edit Event", "Copy Event Link"]]);
    let voice = with(weekly(), json!({"status": 2, "recurrence_rule": null}));
    let (mut app, _folder) = opened(manage, json!([voice]));
    open_menu(&mut app, None, false, false);
    assert_eq!(rows(&app), [["Edit Event", "End Event", "Copy Event Link"]]);
}

#[test]
fn a_repeating_events_menus_are_discords() {
    let id =
        |after: i64| yapfast_core::yapfast_discord::scheduled_event::date_id(NOON + after * DAY);
    let event = with(
        weekly(),
        json!({"guild_scheduled_event_exceptions": [
            {"event_exception_id": id(7), "is_canceled": true}
        ]}),
    );
    let (mut app, _folder) = opened(permission::MANAGE_EVENTS, json!([event]));
    // The event itself is at its next date.
    open_menu(&mut app, Some(id(0)), false, false);
    assert_eq!(rows(&app), [[CALENDAR, "Start Event", EDIT, CANCEL, LINKS]]);
    // One of the list of its dates.
    let interest = "Mark as Interested: Only this event, All events in this series";
    open_menu(&mut app, Some(id(14)), true, false);
    assert_eq!(
        rows(&app),
        [[CALENDAR, "Edit Event", CANCEL, LINKS, interest]]
    );
    // One that was canceled.
    app.layout.developer_mode = true;
    open_menu(&mut app, Some(id(7)), true, false);
    let canceled = "Cancel Event: (Cancel this Event), Cancel all Events in this Series";
    assert_eq!(
        rows(&app),
        [
            &[CALENDAR, "Edit Event", canceled, "Restore Event", LINKS][..],
            &["Copy Event ID", "Copy Recurrence ID"]
        ]
    );
    // With an answer about that date alone, all of them can't be answered
    // from there.
    app.client.dispatch(Action::AnswerEvent {
        server: SERVER.into(),
        event: "2".into(),
        date: Some(id(14)),
    });
    app.layout.developer_mode = false;
    open_menu(&mut app, Some(id(14)), true, false);
    assert_eq!(
        rows(&app)[0].last().unwrap(),
        "Mark as Not Interested: Only this event, (All events in this series)"
    );
}

#[test]
fn an_events_menu_opens_with_a_right_click_and_from_its_button() {
    let (mut app, _folder) = opened(0, json!([once()]));
    interact(&mut app, |ui| right_click(ui, "Movie night"));
    assert_eq!(rows(&app), [[CALENDAR, "Copy Event Link"]]);
    // The list of calendars opens beside it, and Escape leaves the window.
    escape(&mut app);
    assert!(app.win.menu.is_none());
    assert!(app.client.state().events.is_some());
}

#[test]
fn an_events_link_copies() {
    let copied = |app: &mut App, message: Message| clipboard_writes(app.update(message));
    let (mut app, _folder) = opened(0, json!([once()]));
    open_menu(&mut app, None, false, false);
    let link = Message::Menu(Menu::Choose(1));
    assert_eq!(copied(&mut app, link), ["https://discord.com/events/10/1"]);
    // So does its button, which says so.
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.click("Copy Link").expect("the button");
        ui.into_messages().collect()
    };
    let writes: Vec<_> = messages
        .into_iter()
        .flat_map(|message| copied(&mut app, message))
        .collect();
    assert_eq!(writes, ["https://discord.com/events/10/1"]);
    assert!(shows(&app, "Copied"));
}

/// What `change` asks first, and that it's sent once that's agreed.
fn changes(app: &mut App) -> (EventChange, Option<String>) {
    let (change, date) = match &app.suppressing {
        Some(Asking::Event { change, date, .. }) => (*change, date.clone()),
        _ => panic!("nothing asked"),
    };
    app.client.sent.clear();
    let _ = app.update(Message::Dialog(crate::dialogs::Event::Suppress(true)));
    assert!(app.suppressing.is_none());
    (change, date)
}

#[test]
fn starting_and_canceling_an_event_ask_first() {
    let (mut app, _folder) = opened(permission::MANAGE_EVENTS, json!([weekly()]));
    let first = date(&app, 0);
    let sent = |app: &mut App| {
        std::mem::take(&mut app.client.sent)
            .into_iter()
            .find_map(|command| match command {
                Command::Discord(DiscordCommand::ChangeEvent { event, change, .. }) => {
                    Some((event, change))
                }
                _ => None,
            })
    };
    open_menu(&mut app, Some(first.clone()), false, false);
    choose(&mut app, &["Start Event"]);
    assert!(shows(&app, "You are about to start this event"));
    let (change, _) = changes(&mut app);
    assert_eq!(change, EventChange::Start { everyone: false });
    assert_eq!(sent(&mut app), Some(("2".into(), change)));

    open_menu(&mut app, Some(first.clone()), false, false);
    choose(
        &mut app,
        &["Cancel Event", "Cancel all Events in this Series"],
    );
    for words in [
        "Cancel Event?",
        "Canceling this event will also cancel all events in this series.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert_eq!(changes(&mut app), (EventChange::Cancel, None));
    assert_eq!(sent(&mut app), Some(("2".into(), EventChange::Cancel)));

    // One date of it alone.
    open_menu(&mut app, Some(first.clone()), false, false);
    choose(&mut app, &["Cancel Event", "Cancel this Event"]);
    assert!(!shows(
        &app,
        "Canceling this event will also cancel all events in this series."
    ));
    assert_eq!(
        changes(&mut app),
        (EventChange::Cancel, Some(first.clone()))
    );
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Date { event, date, known: None, change: EventDateChange::Cancel }]
            if event == "2" && *date == first),
        "{asks:?}"
    );
}

#[test]
fn a_canceled_date_is_restored_and_another_moved() {
    let second = yapfast_core::yapfast_discord::scheduled_event::date_id(NOON + 7 * DAY);
    let event = with(
        weekly(),
        json!({"guild_scheduled_event_exceptions": [
            {"event_exception_id": second, "is_canceled": true}
        ]}),
    );
    let (mut app, _folder) = opened(permission::MANAGE_EVENTS, json!([event]));
    open_menu(&mut app, Some(second.clone()), true, false);
    choose(&mut app, &["Restore Event"]);
    let asks = asked(&mut app);
    assert!(
        matches!(&asks[..], [EventAsk::Date { date, known: Some(known), change: EventDateChange::Restore, .. }]
            if *date == second && known.canceled),
        "{asks:?}"
    );

    let third = date(&app, 14);
    open_menu(&mut app, Some(third.clone()), true, false);
    choose(&mut app, &["Edit Event"]);
    for words in ["Edit this Event", "Start Date", "Start Time"] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "End Date"), "it has no end");
    // Nothing to save until it's another time.
    press(&mut app, "Save Event");
    assert!(asked(&mut app).is_empty());
    let later = crate::events::Event::Typed(crate::events::End::Start, "3:07 am".into());
    let _ = app.update(Message::ServerEvents(later));
    press(&mut app, "Save Event");
    let asks = asked(&mut app);
    let moved = match &asks[..] {
        [
            EventAsk::Date {
                date,
                change:
                    EventDateChange::Move {
                        start: Some(start),
                        end: None,
                    },
                ..
            },
        ] if *date == third => *start,
        other => panic!("{other:?}"),
    };
    assert_eq!(moved.rem_euclid(15 * 60), 7 * 60);
    assert!((moved - (NOON + 14 * DAY)).abs() < DAY);
    // Refused, it says why and stays; done, it goes.
    let answer = |error: Option<String>| EventTold::DateChanged {
        event: "2".into(),
        date: third.clone(),
        error,
    };
    told(&mut app, answer(Some("Not now".into())));
    assert!(shows(&app, "Not now"));
    told(&mut app, answer(None));
    assert!(app.client.state().event_move.is_none());
    assert!(shows(&app, "1 Event"), "the list is still there");
}

/// The event the dialog asked to save.
fn saved(app: &mut App) -> (Option<String>, EventDraft, Option<(String, u32)>) {
    let mut asks = asked(app);
    match asks.pop() {
        Some(EventAsk::Save {
            event,
            draft,
            invite,
        }) if asks.is_empty() => (event, *draft, invite),
        other => panic!("{other:?}"),
    }
}

fn write(app: &mut App, field: &'static str, words: &str) {
    interact(app, |ui| {
        ui.click(iced::widget::Id::new(field)).expect(field);
        ui.typewrite(words);
    });
}

#[test]
fn an_event_is_made_in_three_steps_and_its_link_shared() {
    let rights =
        permission::CREATE_EVENTS | permission::CONNECT | permission::CREATE_INSTANT_INVITE;
    let (mut app, _folder) = opened(rights, json!([]));
    press(&mut app, "Create Event");
    for words in [
        "Where is your event?",
        "Stage Channel",
        "Voice Channel",
        "Somewhere Else",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    // A stage is for its moderators.
    assert!(shows(&app, "There are no available channels."));
    press(&mut app, "Next");
    assert!(shows(&app, "Where is your event?"), "nowhere yet");
    press(&mut app, "Somewhere Else");
    write(&mut app, "event-place", "The park");
    press(&mut app, "Next");
    for words in [
        "What's your event about?",
        "Start Date",
        "End Date",
        "Does not repeat",
        "Upload Cover Image",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    press(&mut app, "Next");
    assert!(shows(&app, "What's your event about?"), "it has no name");
    write(&mut app, "event-name", "Picnic");
    // Enter breaks the line of its description.
    interact(&mut app, |ui| {
        ui.click(iced::widget::Id::new("event-about"))
            .expect("the description");
        ui.typewrite("Bring");
        ui.tap_key(Key::Named(Named::Enter));
        ui.typewrite("cake");
    });
    press(&mut app, "Next");
    assert!(shows(&app, "Here's a preview of your event."));
    assert!(shows(&app, "This event will auto start when it's time."));
    assert!(shows(&app, "Picnic") && shows(&app, "The park"));
    press(&mut app, "Back");
    assert!(shows(&app, "What's your event about?"));
    press(&mut app, "Next");
    press(&mut app, "Create Event");
    let (event, draft, invite) = saved(&mut app);
    assert_eq!(event, None);
    assert_eq!(draft.name, "Picnic");
    assert_eq!(draft.about, "Bring\ncake");
    assert_eq!(draft.location, "The park");
    assert_eq!((draft.room, draft.repeats), (None, None));
    assert_eq!(
        draft.start % 1800,
        0,
        "a whole hour, on a half-hour zone too"
    );
    assert_eq!(draft.end, Some(draft.start + 7200));
    assert!(draft.start > chrono::Utc::now().timestamp());
    // Into the server's first channel, for a week.
    let week = 7 * 24 * 60 * 60;
    assert_eq!(invite, Some(("discord:10:11".into(), week)));

    // Refused, it says why; made, its link.
    let save = |result| EventTold::Saved {
        event: None,
        result,
    };
    told(&mut app, save(Err("Too many events".into())));
    assert!(shows(&app, "Too many events"));
    press(&mut app, "Create Event");
    let link = "https://discord.gg/abc?event=9";
    told(&mut app, save(Ok(Some(link.into()))));
    assert!(shows(&app, "All set. Now share your event!"));
    assert!(shows(&app, link));
    escape(&mut app);
    assert!(app.client.state().event_editor.is_none());
    assert!(app.client.state().events.is_some());
}

#[test]
fn an_event_in_a_voice_channel_repeats_and_invites_to_it() {
    let rights =
        permission::CREATE_EVENTS | permission::CONNECT | permission::CREATE_INSTANT_INVITE;
    let (mut app, _folder) = opened(rights, json!([]));
    press(&mut app, "Create Event");
    press(&mut app, "Voice Channel");
    assert!(shows(&app, "Lounge"), "the first there is");
    press(&mut app, "Next");
    assert!(!shows(&app, "End Date"), "a channel's needs no end");
    write(&mut app, "event-name", "Hangout");
    press(&mut app, "Does not repeat");
    press(&mut app, "Every day");
    press(&mut app, "Next");
    assert!(shows(
        &app,
        "When it's time, visit Lounge to start the event!"
    ));
    press(&mut app, "Create Event");
    let (_, draft, invite) = saved(&mut app);
    assert_eq!(draft.room.as_deref(), Some("discord:10:14"));
    assert_eq!((draft.stage, draft.end), (false, None));
    let repeats = draft.repeats.expect("it repeats");
    assert_eq!(repeats.repeat(), Repeat::Daily);
    assert_eq!(repeats.start, draft.start);
    assert_eq!(invite, Some(("discord:10:14".into(), 7 * 24 * 60 * 60)));
}

#[test]
fn changing_when_a_series_is_asks_first() {
    let (mut app, _folder) = opened(
        permission::MANAGE_EVENTS | permission::CONNECT,
        json!([weekly()]),
    );
    let first = date(&app, 0);
    open_menu(&mut app, Some(first), false, false);
    choose(&mut app, &["Edit Event", "Edit all Events in this Series"]);
    assert!(shows(&app, "Where is your event?"));
    press(&mut app, "Next");
    press(&mut app, "Next");
    assert!(shows(&app, "What's your event about?"), "nothing changed");
    // Another name alone doesn't ask.
    write(&mut app, "event-name", " two");
    press(&mut app, "Next");
    press(&mut app, "Save Event");
    let (event, draft, invite) = saved(&mut app);
    assert_eq!(event.as_deref(), Some("2"));
    assert_eq!(draft.name.len(), "Quiz two".len());
    assert_eq!(draft.start, NOON);
    assert_eq!(invite, None);
    told(
        &mut app,
        EventTold::Saved {
            event: Some("2".into()),
            result: Err("Not now".into()),
        },
    );
    press(&mut app, "Back");
    let later = crate::events::Event::Typed(crate::events::End::Start, "23:30".into());
    let _ = app.update(Message::ServerEvents(later));
    press(&mut app, "Next");
    press(&mut app, "Save Event");
    assert!(shows(
        &app,
        "Editing this event will also update all events in this series."
    ));
    assert!(asked(&mut app).is_empty());
    press(&mut app, "Never Mind");
    press(&mut app, "Save Event");
    press(&mut app, "Save Event");
    let (_, draft, _) = saved(&mut app);
    assert_ne!(draft.start, NOON);
    let repeats = draft.repeats.expect("still weekly");
    assert_eq!(repeats.repeat(), Repeat::Weekly);
    assert_eq!(repeats.start, draft.start);
    told(
        &mut app,
        EventTold::Saved {
            event: Some("2".into()),
            result: Ok(None),
        },
    );
    assert!(app.client.state().event_editor.is_none());
}

#[test]
fn joining_an_event_under_way_goes_to_its_channel() {
    let voice = with(weekly(), json!({"status": 2, "recurrence_rule": null}));
    let (mut app, _folder) = opened(permission::CONNECT, json!([voice.clone()]));
    assert!(shows(&app, "Live Now") && shows(&app, "Join"));
    press(&mut app, "Join");
    assert!(app.client.state().events.is_none(), "the window closes");
    let (app, _folder) = opened(0, json!([voice]));
    assert!(shows(&app, "Channel Locked"));
}
