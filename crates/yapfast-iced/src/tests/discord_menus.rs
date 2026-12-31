//! Every right-click menu against Discord's: the same rows in the same
//! groups and order, by its desktop client of 29 December 2026, with
//! Yapfast's own under them, and what a row does. A row Discord has that
//! Yapfast hasn't yet is named where it's missing.

use std::sync::Arc;

use iced::Point;
use yapfast_core::{
    chat::{ChatMember, ChatMessage, Command, DiscordCommand, Friend},
    yapfast_discord::{
        forum::Forum,
        ready::{Channel, Thread, permission},
    },
};

use super::{
    change, interact, right_click,
    server::{SERVER, discord_server},
    shows,
};
use crate::{
    app::{App, Message},
    controls::Check,
    menus::{Event, MenuRow},
};

const GENERAL: &str = "discord:10:11";
const LOUNGE: &str = "discord:10:14";
const TALK: &str = "discord:10:4";
const IDEAS: &str = "discord:10:15";
const THREAD: &str = "discord:10:111";
const POST: &str = "discord:10:151";

/// The test server with a forum, a private thread in #general this account
/// started and a post in the forum, to an account that may do everything
/// there, or with `rights` alone.
fn server_with(rights: u64) -> (App, tempfile::TempDir) {
    served(rights, false)
}

/// The same, to its owner when `owner`, who ranks above everyone.
fn served(rights: u64, owner: bool) -> (App, tempfile::TempDir) {
    let (mut app, folder) = discord_server(rights, |server, _| {
        if owner {
            server.owner_id = Some("1".into());
        }
        server.text_channels.push(Channel {
            channel_type: Some(15),
            id: "15".into(),
            name: "ideas".into(),
            position: 2,
            parent: Some("4".into()),
            forum: Some(Box::new(Forum::default())),
            ..Default::default()
        });
        let thread = |id: &str, parent: &str, private: bool| Channel {
            channel_type: Some(if private { 12 } else { 11 }),
            id: id.into(),
            name: format!("thread {id}"),
            parent: Some(parent.into()),
            thread: Some(Box::new(Thread {
                owner: Some("1".into()),
                private,
                joined: true,
                ..Default::default()
            })),
            ..Default::default()
        };
        server.threads = Arc::new(vec![thread("111", "11", true), thread("151", "15", false)]);
    });
    app.layout.developer_mode = true;
    let _ = app.sync();
    app.client.sent.clear();
    (app, folder)
}

fn everything() -> (App, tempfile::TempDir) {
    server_with(permission::ADMINISTRATOR)
}

fn open(app: &mut App, place: &str, header: bool) {
    let at = Point::new(100.0, 100.0);
    let _ = crate::place_menus::open_place_menu(app, place, at, header);
}

fn grouped(rows: &[MenuRow]) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    for row in rows {
        if groups.is_empty() || row.separated {
            groups.push(Vec::new());
        }
        groups.last_mut().unwrap().push(row.label.to_string());
    }
    groups
}

/// The open menu's rows, by the lines between them.
fn groups(app: &App) -> Vec<Vec<String>> {
    grouped(&app.win.menu.as_ref().expect("a menu").rows)
}

/// The rows of the list the row `label` opens.
fn list(app: &App, label: &str) -> Vec<MenuRow> {
    let rows = &app.win.menu.as_ref().expect("a menu").rows;
    let row = rows.iter().find(|row| row.label == label);
    row.unwrap_or_else(|| panic!("no {label:?}"))
        .submenu
        .clone()
}

fn place(rows: &[MenuRow], label: &str) -> usize {
    let at = rows.iter().position(|row| row.label == label);
    at.unwrap_or_else(|| panic!("no {label:?} in {:?}", grouped(rows)))
}

/// Chooses `path` in the open menu, a row or a row of its list: what the
/// core sent Discord for it.
fn choose(app: &mut App, path: &[&str]) -> Vec<String> {
    app.client.sent.clear();
    let menu = app.win.menu.as_mut().expect("a menu");
    let row = place(&menu.rows, path[0]);
    let event = match path.get(1) {
        Some(label) => {
            menu.sub = Some(row);
            Event::SubChoose(place(&menu.rows[row].submenu, label))
        }
        None => Event::Choose(row),
    };
    let _ = app.update(Message::Menu(event));
    std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(command) => says(command),
            _ => None,
        })
        .collect()
}

fn says(command: DiscordCommand) -> Option<String> {
    use DiscordCommand as D;
    Some(match command {
        D::ChangeThread { room, change } => format!("{room} {change:?}"),
        D::JoinThread { room, join, .. } => format!("{room} joined {join}"),
        D::PinChannel { room, flags } => format!("{room} pin {flags}"),
        D::NewPosts { room, flags } => format!("{room} posts {flags}"),
        D::Notifications { place, change }
        | D::ThreadNotifications {
            room: place,
            change,
        } => {
            format!("{place} {change:?}")
        }
        D::RemoveFromThread { room, user } => format!("{room} without {user}"),
        D::ChangeMessage { room, item, change } => format!("{room} {item} {change:?}"),
        D::MarkUnread { room, last, .. } => format!("{room} read to {last:?}"),
        D::RingPerson { room, user, ring } => format!("{room} ring {user} {ring}"),
        D::VoiceStatus { room, status } => format!("{room} status {status:?}"),
        D::AskToStream { room, user, game } => format!(
            "{room} asks {user} for {} of {:?} in {:?}",
            game.application, game.session, game.party
        ),
        D::MoveChannels {
            server, placements, ..
        } => {
            let order: Vec<_> = placements.iter().map(|moved| moved.room.as_str()).collect();
            format!("{server} order {}", order.join(" "))
        }
        _ => return None,
    })
}

#[test]
fn a_servers_icon_has_discords_menu() {
    let (mut app, _folder) = everything();
    open(&mut app, SERVER, false);
    // Not yet: Report Server.
    assert_eq!(
        groups(&app),
        [
            vec!["Mark As Read"],
            vec!["Invite to Server"],
            vec![
                "Mute Server",
                "Notification Settings",
                "Hide Muted Channels"
            ],
            vec![
                "Server Settings",
                "Privacy Settings",
                "Edit Per-server Profile"
            ],
            vec!["Create Channel", "Create Category", "Create Event"],
            vec!["Leave Server"],
            vec!["Copy Server Info"],
            vec!["Copy Link"],
        ]
    );
    let levels = list(&app, "Notification Settings");
    assert_eq!(
        grouped(&levels),
        [
            vec!["All Messages", "Only @mentions", "Nothing"],
            vec![
                "Suppress @everyone and @here",
                "Suppress All Role @mentions",
                "Suppress Highlights",
                "Mute New Events"
            ],
            vec!["Mobile Push Notifications"],
        ]
    );
    let pages = list(&app, "Server Settings");
    assert!(pages.len() > 5, "{:?}", grouped(&pages));
    assert_eq!(
        choose(&mut app, &["Notification Settings", "Suppress Highlights"]),
        [format!("{SERVER} SuppressHighlights(true)")]
    );
    open(&mut app, SERVER, false);
    assert_eq!(
        choose(&mut app, &["Notification Settings", "Mute New Events"]),
        [format!("{SERVER} MuteEvents(true)")]
    );
    open(&mut app, SERVER, false);
    assert_eq!(
        choose(
            &mut app,
            &["Notification Settings", "Mobile Push Notifications"]
        ),
        [format!("{SERVER} MobilePush(false)")]
    );
    open(&mut app, SERVER, false);
    let roles = pages.iter().find(|page| page.label == "Roles");
    assert!(roles.is_some(), "{:?}", grouped(&pages));
    let _ = choose(&mut app, &["Server Settings", "Roles"]);
    let settings = app.client.state().server_settings.as_ref();
    assert_eq!(
        settings.map(|open| open.section),
        Some(yapfast_core::chat::SettingsSection::Roles)
    );
}

#[test]
fn the_menu_under_a_servers_name_is_discords() {
    let (mut app, _folder) = everything();
    open(&mut app, SERVER, true);
    // Not yet: Use Server Theme, Server Tag, and the reports.
    assert_eq!(
        groups(&app),
        [
            vec!["Server Boost"],
            vec![
                "Invite to Server",
                "Server Settings",
                "Create Channel",
                "Create Category",
                "Create Event",
                "Active Threads",
                "App Directory"
            ],
            vec!["Notification Settings", "Privacy Settings"],
            vec!["Edit Per-server Profile", "Hide Muted Channels"],
            vec!["Leave Server"],
            vec!["Copy Server ID"],
        ]
    );
}

#[test]
fn channels_have_discords_menus() {
    let (mut app, _folder) = everything();
    open(&mut app, GENERAL, false);
    let text = [
        vec!["Mark As Read"],
        vec!["Add to Favorites"],
        vec!["Invite to Channel", "Pin Channel to Top", "Copy Link"],
        vec!["Mute Channel", "Notification Settings"],
        vec!["Move to..."],
        vec![
            "Edit Channel",
            "Duplicate Channel",
            "Create Text Channel",
            "Delete Channel",
        ],
        vec!["Copy Channel ID"],
    ];
    assert_eq!(groups(&app), text);
    assert_eq!(
        grouped(&list(&app, "Notification Settings")),
        [[
            "Use Category Default",
            "All Messages",
            "Only @mentions",
            "Nothing"
        ]]
    );
    assert_eq!(
        choose(&mut app, &["Pin Channel to Top"]),
        [format!("{GENERAL} pin 6144")]
    );

    // A forum's levels start with its new posts.
    open(&mut app, IDEAS, false);
    let levels = list(&app, "Notification Settings");
    assert_eq!(
        grouped(&levels),
        [
            vec!["New Posts Created"],
            vec![
                "Use Category Default",
                "All Messages",
                "Only @mentions",
                "Nothing"
            ]
        ]
    );
    assert_eq!(levels[0].check, Check::Box(false), "only mentions notify");
    assert_eq!(
        choose(&mut app, &["Notification Settings", "New Posts Created"]),
        [format!("{IDEAS} posts 16384")]
    );

    // A voice channel's, with its chat, and joining it for Yapfast's own.
    open(&mut app, LOUNGE, false);
    let voice = groups(&app);
    assert!(voice.contains(&vec!["Open Chat".to_owned()]), "{voice:?}");
    assert!(
        voice
            .iter()
            .any(|group| group.contains(&"Create Voice Channel".to_owned())),
        "{voice:?}"
    );
    assert_eq!(voice.last().unwrap(), &["Join voice"]);
}

#[test]
fn a_category_has_discords_menu() {
    let (mut app, _folder) = everything();
    open(&mut app, TALK, false);
    assert_eq!(
        groups(&app),
        [
            vec!["Mark As Read"],
            vec!["Collapse Category", "Collapse All Categories"],
            vec!["Mute Category", "Notification Settings"],
            vec!["Move to..."],
            vec!["Edit Category", "Create Text Channel", "Delete Category"],
            vec!["Copy Category ID"],
        ]
    );
    let moves = choose(&mut app, &["Move to...", "Last in List"]);
    assert_eq!(moves.len(), 1, "{moves:?}");
    open(&mut app, TALK, false);
    let _ = choose(&mut app, &["Collapse Category"]);
    assert!(crate::sidebar::tree::category_folded(&app, TALK));
    open(&mut app, TALK, false);
    let _ = choose(&mut app, &["Collapse Category"]);
    assert!(!crate::sidebar::tree::category_folded(&app, TALK));
    open(&mut app, TALK, false);
    let _ = choose(&mut app, &["Collapse All Categories"]);
    assert!(crate::sidebar::tree::category_folded(&app, TALK));
    assert!(crate::sidebar::tree::category_folded(&app, "discord:10:5"));
}

#[test]
fn threads_and_posts_have_discords_menus() {
    let (mut app, _folder) = everything();
    let does = |app: &mut App, room: &str, row: &str| {
        open(app, room, false);
        choose(app, &[row])
    };
    open(&mut app, THREAD, false);
    let shown = groups(&app);
    assert_eq!(
        shown[1..],
        [
            vec!["Add to Favorites"],
            vec!["Close Thread", "Lock Thread", "Edit Thread", "Copy Link"],
            vec!["Mute Thread", "Notification Settings"],
            vec!["Anyone can invite", "Delete Thread"],
            vec!["Leave Thread"],
            vec!["Copy Thread ID"],
        ]
    );
    for (row, sent) in [
        ("Close Thread", "Archived(true)"),
        ("Lock Thread", "Locked { locked: true, archived: false }"),
        ("Anyone can invite", "Invitable(false)"),
        ("Leave Thread", "joined false"),
    ] {
        assert_eq!(does(&mut app, THREAD, row), [format!("{THREAD} {sent}")]);
    }

    open(&mut app, POST, false);
    let shown = groups(&app);
    assert_eq!(
        shown[1..],
        [
            vec!["Add to Favorites"],
            vec!["Close Post", "Lock Post", "Edit Post", "Copy Link"],
            vec!["Mute Post", "Notification Settings"],
            vec!["Pin Post", "Delete Post"],
            vec!["Unfollow Post"],
            vec!["Copy Thread ID"],
        ]
    );
    assert_eq!(
        does(&mut app, POST, "Pin Post"),
        [format!("{POST} Flags {{ flags: 2, archived: false }}")]
    );
}

#[test]
fn someone_can_be_taken_out_of_a_thread() {
    let member = |app: &mut App, room: &str| {
        change(app, |state| {
            state.selected = Some(room.into());
            state.found_members = vec![ChatMember {
                id: "4".into(),
                bot: false,
                name: "Dave".into(),
                username: None,
                role: yapfast_core::chat::Role::Member,
                avatar: None,
                decoration: None,
                nameplate: None,
                style: None,
                group: None,
                group_icon: None,
                role_icon: None,
                presence: None,
                color: None,
                color_end: None,
                activity: None,
                activities: Default::default(),
                roles: Default::default(),
                timed_out_until: None,
                tag: None,
                boosting_since: None,
            }];
        });
        let at = Point::new(100.0, 100.0);
        let location = crate::person_menu::CONTEXT_MENU;
        let _ = crate::person_menu::open_person_menu(app, "4", at, location);
    };
    // Everyone is an administrator there, whom nobody times out.
    let (mut app, _folder) = served(permission::ADMINISTRATOR, true);
    member(&mut app, THREAD);
    let shown = groups(&app);
    let acts = shown
        .iter()
        .find(|group| group[0].starts_with("Remove"))
        .unwrap_or_else(|| panic!("{shown:?}"));
    assert_eq!(
        acts,
        &[
            "Remove Dave from Thread",
            "Kick Dave from Server",
            "Ban Dave from Server"
        ]
    );
    assert_eq!(
        choose(&mut app, &["Remove Dave from Thread"]),
        [format!("{THREAD} without 4")]
    );
    member(&mut app, POST);
    assert!(
        groups(&app)
            .iter()
            .flatten()
            .any(|row| row == "Remove Dave from Post")
    );
    member(&mut app, GENERAL);
    let shown = groups(&app);
    assert!(
        shown
            .iter()
            .flatten()
            .all(|row| !row.starts_with("Remove Dave"))
    );
    assert!(shown.iter().flatten().any(|row| row == "Kick Dave"));
    // Without Manage Threads, only out of one's own private thread.
    let (mut app, _folder) = server_with(0);
    member(&mut app, THREAD);
    assert!(
        groups(&app)
            .iter()
            .flatten()
            .any(|row| row == "Remove Dave from Thread")
    );
    member(&mut app, POST);
    assert!(
        groups(&app)
            .iter()
            .flatten()
            .all(|row| !row.starts_with("Remove Dave"))
    );
}

#[test]
fn the_empty_space_and_the_plus_have_discords_menus() {
    let (mut app, _folder) = everything();
    change(&mut app, |state| state.selected = Some(GENERAL.into()));
    let _ = crate::place_menus::open_blank_menu(&mut app, SERVER, Point::new(100.0, 500.0));
    assert_eq!(
        groups(&app),
        [
            vec!["Hide Muted Channels"],
            vec!["Create Channel", "Create Category", "Invite to Server"],
        ]
    );
    let _ = crate::place_menus::open_add_menu(&mut app, Point::new(30.0, 500.0));
    assert_eq!(groups(&app), [["Join a server", "Create a server"]]);
}

#[test]
fn an_apps_answer_says_who_used_it_and_who_installed_it() {
    use yapfast_core::chat::AppUse;
    let (mut app, _folder) = everything();
    change(&mut app, |state| {
        state.selected = Some(GENERAL.into());
        state.room_ready = true;
        let answer = |item: &str, server: Option<&str>| {
            Arc::new(ChatMessage {
                item: item.into(),
                id: item.into(),
                author: "Poller".into(),
                body: "Done".into(),
                app_use: Some(Box::new(AppUse {
                    server: server.map(str::to_owned),
                    installer: Some(("7".into(), "Hal".into())),
                    user: ("4".into(), "Dave".into()),
                })),
                ..Default::default()
            })
        };
        state.messages = Arc::new(vec![answer("d:50", Some("Test")), answer("d:51", None)]);
    });
    for (row, first, able) in [(0, "Test", false), (1, "Hal", true)] {
        let _ = crate::menus::open_menu(&mut app, row, Point::new(300.0, 300.0));
        let info = list(&app, "View Interaction Info");
        let says: Vec<_> = info
            .iter()
            .map(|row| (row.label.as_ref(), row.subtitle.as_deref(), !row.disabled))
            .collect();
        assert_eq!(
            says,
            [
                (first, Some("Installed Poller"), able),
                ("Dave", Some("Triggered this message"), true)
            ]
        );
    }
}

/// A message that didn't go is sent again or taken out from its menu too, and
/// has no row that needs it to be on Discord.
#[test]
fn a_message_that_failed_offers_to_go_again() {
    use yapfast_core::chat::Delivery;
    let (mut app, _folder) = everything();
    change(&mut app, |state| {
        state.selected = Some(GENERAL.into());
        state.room_ready = true;
        state.messages = Arc::new(vec![Arc::new(ChatMessage {
            item: "t:1".into(),
            id: "t:1".into(),
            author: "Hal".into(),
            body: "Hello".into(),
            own: true,
            can_edit: false,
            delivery: Delivery::Failed,
            ..Default::default()
        })]);
    });
    let _ = crate::menus::open_menu(&mut app, 0, Point::new(300.0, 300.0));
    let labels: Vec<String> = groups(&app).concat();
    for row in ["Copy Text", "Resend Message", "Delete Message"] {
        assert!(
            labels.iter().any(|label| label == row),
            "{row} in {labels:?}"
        );
    }
    for row in ["Pin Message", "Copy Message Link", "Create Thread", "Reply"] {
        assert!(
            !labels.iter().any(|label| label == row),
            "{row} in {labels:?}"
        );
    }
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Resend Message").expect("the row");
    });
    assert!(
        matches!(app.client.sent.as_slice(), [Command::Retry { item, .. }] if item == "t:1"),
        "{} commands",
        app.client.sent.len()
    );
}

/// A message of #general as a search or the list of pins holds it.
fn found_message(own: bool, pinned: bool) -> ChatMessage {
    ChatMessage {
        item: "d:4194304000".into(),
        sender: "discord:30".into(),
        author: "Bob".into(),
        body: "The plan for tonight".into(),
        timestamp: 1,
        pinned,
        can_pin: own,
        can_delete: own,
        ..Default::default()
    }
}

/// Searches the server and shows `message` as the one result.
fn search_finds(app: &mut App, message: ChatMessage) {
    search_finds_in(app, GENERAL, None, message);
}

/// The same, in `room`: with `thread`, one that isn't listed.
fn search_finds_in(
    app: &mut App,
    room: &str,
    thread: Option<(String, Option<String>)>,
    message: ChatMessage,
) {
    use yapfast_core::chat::{Event as Core, SearchHit, SearchSort, Searched};
    change(app, |state| state.selected = Some(GENERAL.into()));
    app.searching.text = "plan".into();
    let _ = app.update(Message::Search(crate::search::Event::Search));
    app.client.apply(Core::Found {
        place: SERVER.into(),
        query: "plan".into(),
        sort: SearchSort::Newest,
        offset: 0,
        result: Ok(Searched::Page {
            total: 1,
            hits: vec![SearchHit {
                room: room.into(),
                message,
                thread,
            }],
            words: "plan".into(),
            indexing_older: false,
        }),
    });
    let _ = app.sync();
}

#[test]
fn a_search_result_has_discords_menu_and_asks_before_pinning_and_deleting() {
    const ITEM: &str = "d:4194304000";
    let (mut app, _folder) = everything();
    search_finds(&mut app, found_message(true, false));
    interact(&mut app, |ui| right_click(ui, "Bob"));
    assert_eq!(
        groups(&app),
        [
            vec![
                "Pin Message",
                "Mark Unread",
                "Copy Message Link",
                "Delete Message"
            ],
            vec!["Copy Message ID", "Copy Author ID"],
        ]
    );
    assert_eq!(
        choose(&mut app, &["Mark Unread"]),
        [format!("{GENERAL} read to Some(4190109696)")]
    );
    // Pinning asks, in Discord's words, and Cancel leaves it.
    let ask = |app: &mut App, row: &str| {
        interact(app, |ui| right_click(ui, "Bob"));
        assert!(choose(app, &[row]).is_empty(), "{row} asks first");
    };
    ask(&mut app, "Pin Message");
    assert!(shows(&app, "Pin It. Pin It Good."));
    assert!(shows(
        &app,
        "Hey, just double checking that you want to pin this message to #general for posterity and greatness?"
    ));
    let answer = |app: &mut App, button: &str| {
        app.client.sent.clear();
        interact(app, |ui| {
            ui.click(button).expect("the button");
        });
        let sent = std::mem::take(&mut app.client.sent).into_iter();
        sent.filter_map(|command| match command {
            Command::Discord(command) => says(command),
            _ => None,
        })
        .collect::<Vec<_>>()
    };
    assert!(answer(&mut app, "Cancel").is_empty());
    ask(&mut app, "Pin Message");
    assert_eq!(
        answer(&mut app, "Oh yeah. Pin it"),
        [format!("{GENERAL} {ITEM} Pinned(true)")]
    );
    let changed = |app: &mut App, change| {
        app.client.apply(yapfast_core::chat::Event::MessageChanged {
            room: GENERAL.into(),
            item: ITEM.into(),
            change,
        });
        let _ = app.sync();
    };
    use yapfast_core::chat::MessageChange;
    changed(&mut app, MessageChange::Pinned(true));
    ask(&mut app, "Unpin Message");
    assert!(shows(
        &app,
        "You sure you want to remove this pinned message?"
    ));
    assert_eq!(
        answer(&mut app, "Remove it please!"),
        [format!("{GENERAL} {ITEM} Pinned(false)")]
    );
    // Shift skips the question.
    interact(&mut app, |ui| right_click(ui, "Bob"));
    app.modifiers = iced::keyboard::Modifiers::SHIFT;
    assert_eq!(
        choose(&mut app, &["Delete Message"]),
        [format!("{GENERAL} {ITEM} Deleted")]
    );
    app.modifiers = iced::keyboard::Modifiers::empty();
    ask(&mut app, "Delete Message");
    assert!(shows(&app, "Are you sure you want to delete this message?"));
    assert_eq!(
        answer(&mut app, "Delete"),
        [format!("{GENERAL} {ITEM} Deleted")]
    );
    changed(&mut app, MessageChange::Deleted);
    assert!(!shows(&app, "The plan for tonight"), "the result went");
    // Without the rights, only what copies and Mark Unread.
    search_finds(&mut app, found_message(false, false));
    interact(&mut app, |ui| right_click(ui, "Bob"));
    assert_eq!(groups(&app)[0], ["Mark Unread", "Copy Message Link"]);
}

#[test]
fn a_pins_cross_takes_it_off_after_asking() {
    let (mut app, _folder) = everything();
    let pins = |own| {
        move |state: &mut yapfast_core::application::AppState| {
            state.selected = Some(GENERAL.into());
            state.pins = Some(yapfast_core::application::Pins {
                room: GENERAL.into(),
                messages: Some(Ok(vec![found_message(own, true)])),
            });
        }
    };
    change(&mut app, pins(true));
    let found = app.popovers.pins_shown().first().cloned();
    assert!(found.is_some_and(|found| found.message.can_pin));
    let unpin = crate::header_popovers::Event::Unpin("d:4194304000".into());
    let _ = app.update(Message::Popover(unpin));
    assert!(shows(
        &app,
        "You sure you want to remove this pinned message?"
    ));
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Remove it please!").expect("the button");
    });
    assert!(app.client.sent.iter().any(|command| matches!(
        command,
        Command::Discord(DiscordCommand::ChangeMessage {
            change: yapfast_core::chat::MessageChange::Pinned(false),
            ..
        })
    )));
}

#[test]
fn a_voice_channels_status_shows_and_is_set_from_inside_it() {
    use yapfast_core::voice::Phase;
    let (mut app, _folder) = everything();
    let status = |app: &mut App, words: Option<&str>| {
        change(app, |state| {
            state.navigation = yapfast_core::application::Navigation::Server(SERVER.into());
            let room = state.rooms.iter_mut().find(|room| room.id == LOUNGE);
            Arc::make_mut(room.expect("Lounge")).voice_status = words.map(Into::into);
        });
    };
    status(&mut app, None);
    open(&mut app, LOUNGE, false);
    let shown = groups(&app).concat();
    assert!(!shown.iter().any(|row| row.ends_with("Channel Status")));
    // Someone else's words under it: a moderator outside it may clear them.
    status(&mut app, Some("Movie <:pog:5> night"));
    assert!(shows(&app, "Movie :pog: night"));
    open(&mut app, LOUNGE, false);
    assert!(
        groups(&app).contains(&vec![
            "Open Chat".to_owned(),
            "Clear Channel Status".to_owned()
        ]),
        "{:?}",
        groups(&app)
    );
    assert_eq!(
        choose(&mut app, &["Clear Channel Status"]),
        [format!("{LOUNGE} status \"\"")]
    );
    // In it, this account sets them, from the menu or the line itself.
    change(&mut app, |state| {
        state.voice.phase = Phase::Connected;
        state.voice.room = Some(LOUNGE.into());
    });
    open(&mut app, LOUNGE, false);
    assert!(choose(&mut app, &["Set Channel Status"]).is_empty());
    assert!(shows(&app, "What are we chatting about?"));
    // The composer under it doesn't take the keys back.
    assert_eq!(crate::composer::refocus(&app).units(), 0);
    let person = |event| Message::Person(event);
    let _ = app.update(person(crate::person_menu::Event::Text("Chess".into())));
    app.client.sent.clear();
    let _ = app.update(person(crate::person_menu::Event::Answer));
    let sent = std::mem::take(&mut app.client.sent).into_iter();
    let said: Vec<_> = sent
        .filter_map(|command| match command {
            Command::Discord(command) => says(command),
            _ => None,
        })
        .collect();
    assert_eq!(said, [format!("{LOUNGE} status \"Chess\"")]);
    assert!(app.client.state().person_dialog.is_none());
    status(&mut app, None);
    interact(&mut app, |ui| {
        ui.click("Set a channel status")
            .expect("the offer under it");
    });
    assert!(app.client.state().person_dialog.is_some());
}

/// A friend who is in none of the test's servers.
fn zed() -> Friend {
    Friend {
        id: "8".into(),
        name: "Zed".into(),
        decoration: None,
        nickname: None,
        avatar: None,
        presence: None,
        activity: None,
        activities: Default::default(),
        since: None,
        style: None,
    }
}

#[test]
fn a_friend_missing_from_a_group_call_can_be_rung() {
    use yapfast_core::{
        chat::{ChatRoom, VoicePerson},
        voice::Phase,
    };
    const GROUP: &str = "discord:@me:70";
    let (mut app, _folder) = everything();
    // Zed's menu, with those the call rings and those in it.
    let mut rows = |ringing: &[&str], people: &[&str], act: Option<&str>| {
        let called = |ids: &[&str]| {
            let person = |id: &&str| VoicePerson {
                id: (*id).into(),
                name: "Zed".into(),
                ..Default::default()
            };
            ids.iter().map(person).collect::<Vec<_>>()
        };
        change(&mut app, |state| {
            let template = (*state.rooms[0]).clone();
            state.rooms.retain(|room| room.id != GROUP);
            state.rooms.push(Arc::new(ChatRoom {
                id: GROUP.into(),
                name: "Raid".into(),
                direct: true,
                person: None,
                recipients: vec!["8".into(), "9".into()],
                ringing: called(ringing),
                people: called(people),
                ..template
            }));
            state.discord_online = true;
            state.voice.phase = Phase::Connected;
            state.voice.room = Some(GROUP.into());
            state.friends = vec![zed()];
        });
        let at = Point::new(100.0, 100.0);
        let _ = crate::person_menu::open_person_menu(&mut app, "8", at, "ContextMenu");
        let rows: Vec<String> = groups(&app).concat();
        let sent = act.map(|row| choose(&mut app, &[row])).unwrap_or_default();
        let rings = rows.into_iter().filter(|row| row.contains("Ring"));
        (rings.collect::<Vec<_>>(), sent)
    };
    let ring = |on: bool| vec![format!("{GROUP} ring 8 {on}")];
    assert_eq!(
        rows(&[], &[], Some("Ring to Call")),
        (vec!["Ring to Call".into()], ring(true))
    );
    assert_eq!(
        rows(&["8"], &[], Some("Stop Ringing")),
        (vec!["Stop Ringing".into()], ring(false))
    );
    assert_eq!(rows(&[], &["8"], None), (vec![], vec![]));
}

#[test]
fn a_voice_channel_is_joined_without_the_entrance_sound_and_a_stream_opened() {
    use yapfast_core::{
        chat::ActivityKind,
        voice::{Command as Voice, JoinSound},
        yapfast_discord::activity::Activity,
    };
    let (mut app, _folder) = everything();
    let quiet = "Join Without Entrance Sound".to_owned();
    // Nothing to leave out while none is chosen.
    open(&mut app, LOUNGE, false);
    assert!(!groups(&app).concat().contains(&quiet));
    change(&mut app, |state| {
        state.join_sounds = vec![JoinSound {
            server: None,
            sound: "1".into(),
            guild: None,
        }];
    });
    open(&mut app, LOUNGE, false);
    let chat = groups(&app)
        .into_iter()
        .find(|group| group.contains(&quiet))
        .expect("the row");
    assert_eq!(chat[..2], ["Open Chat".to_owned(), quiet.clone()]);
    app.client.sent.clear();
    let menu = app.win.menu.as_ref().expect("a menu");
    let row = place(&menu.rows, &quiet);
    let _ = app.update(Message::Menu(Event::Choose(row)));
    let sent = std::mem::take(&mut app.client.sent);
    assert!(
        matches!(
            &sent[..],
            [Command::Voice(Voice::NoEntrance(quiet)), Command::Voice(Voice::Join(room)), ..]
                if quiet == LOUNGE && room == LOUNGE
        ),
        "{} commands",
        sent.len()
    );
    // Someone's Twitch stream, under their nickname.
    let mut stream = Activity::new(ActivityKind::Streaming, "Speedrun");
    stream.url = Some("https://twitch.tv/zed".into());
    change(&mut app, |state| {
        state.friends = vec![Friend {
            activities: Arc::new([stream]),
            ..zed()
        }];
    });
    let at = Point::new(100.0, 100.0);
    let _ = crate::person_menu::open_person_menu(&mut app, "8", at, "ContextMenu");
    assert!(groups(&app).concat().contains(&"Watch Stream".to_owned()));
}

#[test]
fn a_servers_open_threads_are_listed_from_its_menu() {
    let (mut app, _folder) = everything();
    open(&mut app, SERVER, true);
    let rows = groups(&app);
    let made = rows
        .iter()
        .find(|group| group.contains(&"Active Threads".to_owned()))
        .unwrap_or_else(|| panic!("{rows:?}"));
    assert_eq!(made[made.len() - 2..], ["Active Threads", "App Directory"]);
    assert!(choose(&mut app, &["Active Threads"]).is_empty());
    let menu = app.win.menu.as_ref().expect("the threads");
    let listed: Vec<_> = menu
        .rows
        .iter()
        .map(|row| (row.label.to_string(), row.subtitle.clone()))
        .collect();
    assert_eq!(
        listed,
        [
            ("thread 151".to_owned(), Some("#ideas".into())),
            ("thread 111".to_owned(), Some("#general".into())),
        ]
    );
    choose(&mut app, &["thread 111"]);
    assert_eq!(app.client.state().selected.as_deref(), Some(THREAD));
}

#[test]
fn a_communitys_menus_have_insights_and_security_actions() {
    use yapfast_core::{
        application::InviteInput,
        chat::{Event as Told, InvitesAction},
    };
    let community = |rights: u64, paused: bool| {
        let (mut app, folder) = discord_server(rights, |server, _| {
            server.community = true;
            server.pause_hours = Some(6);
            let hour = 60 * 60 * 1000;
            let until = (yapfast_core::clock::now_ms() + hour) / 1000;
            server.dms_paused_until = paused.then_some(until);
        });
        let _ = app.sync();
        app.client.sent.clear();
        (app, folder)
    };
    let last = |app: &App| groups(app).concat();
    // Not to a plain member.
    let (mut app, _folder) = community(0, false);
    open(&mut app, SERVER, true);
    let rows = last(&app);
    for row in ["Server Insights", "Security Actions"] {
        assert!(!rows.contains(&row.to_owned()), "{rows:?}");
    }
    // Insights with its own right, under Server Settings' spot.
    let (mut app, _folder) = community(permission::VIEW_GUILD_ANALYTICS, false);
    open(&mut app, SERVER, true);
    assert!(last(&app).contains(&"Server Insights".to_owned()));
    // Security Actions to who moderates members, red, over Leave Server.
    let (mut app, _folder) = community(permission::KICK_MEMBERS, false);
    for header in [false, true] {
        open(&mut app, SERVER, header);
        assert!(
            groups(&app).contains(&vec!["Security Actions".into(), "Leave Server".into()]),
            "{:?}",
            groups(&app)
        );
    }
    let _ = choose(&mut app, &["Security Actions"]);
    for words in ["Security Actions", "6 hours", "Pause Invites", "Pause DMs"] {
        assert!(shows(&app, words), "{words}");
    }
    let sent = |app: &mut App| {
        std::mem::take(&mut app.client.sent)
            .into_iter()
            .find_map(|command| match command {
                Command::Discord(DiscordCommand::Invites { server, action }) => {
                    Some((server, action))
                }
                _ => None,
            })
    };
    // Nothing to save yet.
    interact(&mut app, |ui| {
        ui.click("Save").expect("Save");
    });
    assert_eq!(sent(&mut app), None);
    interact(&mut app, |ui| {
        ui.click("6 hours").expect("the hours");
    });
    interact(&mut app, |ui| {
        ui.click("1 hour").expect("an hour");
    });
    interact(&mut app, |ui| {
        ui.click("Pause DMs").expect("the switch");
    });
    interact(&mut app, |ui| {
        ui.click("Save").expect("Save");
    });
    let pause = InvitesAction::Pause {
        invites: false,
        dms: true,
        hours: 1,
    };
    assert_eq!(sent(&mut app), Some((SERVER.into(), pause)));
    let answer = |app: &mut App, result| {
        app.client.apply(Told::ServerPaused {
            server: SERVER.into(),
            result,
        });
        let _ = app.sync();
    };
    answer(&mut app, Err("Not now".into()));
    assert!(shows(&app, "Not now"));
    app.client
        .dispatch(yapfast_core::application::Action::Invites(
            InviteInput::SaveSecurity,
        ));
    answer(&mut app, Ok((None, Some(1))));
    assert!(app.client.state().security.is_none());

    // While something's paused the row says it can be changed.
    let (mut app, _folder) = community(permission::MANAGE_GUILD, true);
    open(&mut app, SERVER, false);
    let _ = choose(&mut app, &["Edit Security Actions"]);
    let draft = app.client.state().security.as_ref().map(|open| &open.draft);
    assert!(draft.is_some_and(|draft| draft.dms && !draft.invites && !draft.changed()));
    let _ = app.update(Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    assert!(app.client.state().security.is_none(), "Escape closes it");
}

#[test]
fn someone_in_an_encrypted_call_can_be_verified() {
    use yapfast_core::{
        chat::{ChatRoom, Event as Told, VoicePerson},
        voice::{Link, LinkStats, Participant, Phase},
    };
    const GROUP: &str = "discord:@me:70";
    let (mut app, _folder) = everything();
    let call = |app: &mut App, key: u8, encrypted: bool| {
        change(app, |state| {
            let template = (*state.rooms[0]).clone();
            state.rooms.retain(|room| room.id != GROUP);
            state.rooms.push(Arc::new(ChatRoom {
                id: GROUP.into(),
                name: "Raid".into(),
                direct: true,
                person: None,
                recipients: vec!["8".into()],
                people: vec![VoicePerson {
                    id: "8".into(),
                    name: "Zed".into(),
                    ..Default::default()
                }],
                ..template
            }));
            state.friends = vec![zed()];
            state.voice.phase = Phase::Connected;
            state.voice.room = Some(GROUP.into());
            state.voice.end_to_end = encrypted;
            state.voice.participants = vec![Participant {
                id: "8".into(),
                user: "8".into(),
                person: "8".into(),
                local: false,
                muted: false,
                deafened: false,
                server_muted: false,
                speaking_blocked: false,
                server_deafened: false,
                speaking: false,
                connected: true,
                problem: None,
                streaming: false,
                video: None,
                avatar: None,
            }];
            let stats = LinkStats {
                keys: Arc::new([(8, [vec![1], vec![key]])].into()),
                ..Default::default()
            };
            state.voice.link = Some(Link::new(move || stats.clone()));
        });
    };
    let row = "View Verification Code".to_owned();
    let menu = |app: &mut App| {
        let at = Point::new(100.0, 100.0);
        let call = crate::person_menu::Call {
            room: GROUP.into(),
            rows: vec![],
            window: None,
            tile: false,
        };
        let _ = crate::person_menu::open_menu(app, "8", at, "ContextMenu", Some(call));
        groups(app).concat()
    };
    call(&mut app, 2, false);
    assert!(
        !menu(&mut app).contains(&row),
        "not in one that isn't encrypted"
    );
    call(&mut app, 2, true);
    let rows = menu(&mut app);
    let at = |label: &str| rows.iter().position(|row| row == label);
    assert_eq!(at(&row), at("Disable Video").map(|at| at + 1), "{rows:?}");

    let _ = choose(&mut app, &[&row]);
    assert!(shows(&app, "Loading..."), "until it's worked out");
    let code = "1234567890".repeat(4) + "12345";
    let tell = |app: &mut App, code: Option<String>| {
        app.client.apply(Told::VerificationCode {
            user: "8".into(),
            code,
        });
        let _ = app.sync();
    };
    tell(&mut app, Some(code.clone()));
    for words in ["Verification Code", "New", "Mark as Verified"] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Mark as Verified").expect("the button");
    });
    assert!(app.client.state().verification.is_none());
    // Kept for these keys, and not for another call's.
    let _ = menu(&mut app);
    let _ = choose(&mut app, &[&row]);
    tell(&mut app, Some(code.clone()));
    assert!(shows(&app, "Verified") && shows(&app, "Clear Verification"));
    let _ = app.update(Message::Key(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        Default::default(),
    ));
    call(&mut app, 3, true);
    let _ = menu(&mut app);
    let _ = choose(&mut app, &[&row]);
    tell(&mut app, Some(code));
    assert!(shows(&app, "New"));
    // It closes when the code can't be worked out.
    tell(&mut app, None);
    assert!(app.client.state().verification.is_none());
}

#[test]
fn someone_playing_in_a_voice_channel_can_be_asked_to_stream() {
    use yapfast_core::{
        chat::{Activity, ActivityKind, VoicePerson},
        voice::Phase,
    };
    let (mut app, _folder) = everything();
    let game = || Activity {
        application_id: Some("900".into()),
        session_id: Some("s1".into()),
        party_id: Some("p1".into()),
        ..Activity::new(ActivityKind::Playing, "Factorio")
    };
    let play = |app: &mut App, activity: Option<Activity>, streaming: bool, joined: bool| {
        change(app, |state| {
            let talk = state.rooms.iter_mut().find(|room| room.id == LOUNGE);
            Arc::make_mut(talk.expect("the voice channel")).people = vec![VoicePerson {
                id: "8".into(),
                name: "Zed".into(),
                streaming,
                ..Default::default()
            }];
            state.friends = vec![Friend {
                activities: activity.into_iter().collect(),
                ..zed()
            }];
            state.voice.phase = if joined {
                Phase::Connected
            } else {
                Phase::Disconnected
            };
            state.voice.room = joined.then(|| LOUNGE.into());
        });
    };
    let menu = |app: &mut App| {
        let at = Point::new(100.0, 100.0);
        let call = crate::person_menu::Call {
            room: LOUNGE.into(),
            rows: vec![],
            window: None,
            tile: false,
        };
        let _ = crate::person_menu::open_menu(app, "8", at, "ContextMenu", Some(call));
        let rows = &app.win.menu.as_ref().expect("a menu").rows;
        let row = rows
            .iter()
            .position(|row| row.label.starts_with("Ask to Stream"));
        row.map(|at| (at, rows[at].clone()))
    };
    play(&mut app, None, false, true);
    assert!(menu(&mut app).is_none(), "they play nothing");
    play(&mut app, Some(game()), true, true);
    assert!(menu(&mut app).is_none(), "they stream already");
    let console = Activity {
        console: Some(yapfast_core::chat::ActivityConsole::Xbox),
        ..game()
    };
    play(&mut app, Some(console), false, true);
    assert!(menu(&mut app).is_none(), "a console's can't be streamed");
    play(&mut app, Some(game()), false, false);
    let (at, row) = menu(&mut app).expect("the row");
    assert_eq!((at, &*row.label), (0, "Ask to Stream Factorio"));
    assert!(row.disabled);
    assert_eq!(row.subtitle.as_deref(), Some("Not in voice channel"));

    play(&mut app, Some(game()), false, true);
    let (_, row) = menu(&mut app).expect("the row");
    assert!(!row.disabled && row.subtitle.is_none());
    assert_eq!(
        choose(&mut app, &["Ask to Stream Factorio"]),
        ["discord:10:14 asks 8 for 900 of Some(\"s1\") in Some(\"p1\")"]
    );
    // Not again for half a minute.
    let (_, row) = menu(&mut app).expect("the row");
    assert!(row.disabled);
    assert_eq!(row.subtitle.as_deref(), Some("Request sent too recently"));
}

#[test]
fn a_stream_request_shows_its_game_and_opens_what_to_share() {
    use yapfast_core::{
        chat::{Activity, ActivityKind, ChatMessage, RequestedGame},
        voice::Phase,
    };
    let (mut app, _folder) = super::preview();
    let selected = app.client.state().selected.clone().expect("a channel");
    let now = yapfast_core::clock::now_ms() / 1000;
    let ask = |app: &mut App, own: bool, sent: u64, joined: bool, runs: bool| {
        change(app, |state| {
            let template = (*state.messages[0]).clone();
            let request = ChatMessage {
                id: "ask".into(),
                item: "ask".into(),
                author: "Zed".into(),
                own,
                timestamp: sent,
                stream_request: Some(Box::new(RequestedGame {
                    application: "900".into(),
                    name: "Factorio".into(),
                    icon: None,
                })),
                ..template
            };
            let mut messages = state.messages.to_vec();
            messages.retain(|message| message.id != "ask");
            messages.push(Arc::new(request));
            state.messages = Arc::new(messages);
            state.voice.phase = if joined {
                Phase::Connected
            } else {
                Phase::Disconnected
            };
            state.voice.room = joined.then(|| selected.clone());
            state.discord_activities = runs
                .then(|| Activity {
                    application_id: Some("900".into()),
                    ..Activity::new(ActivityKind::Playing, "Factorio")
                })
                .into_iter()
                .collect();
        });
    };
    ask(&mut app, true, now, true, true);
    for words in ["Stream Request", "Factorio", "You asked someone to stream"] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Stream"), "nothing to press on one's own");
    for (sent, joined, runs, words) in [
        (now - 700, true, true, "Request expired"),
        (now, false, true, "Not in voice channel"),
        (now, true, false, "Not running game"),
        (now, true, true, "Stream"),
    ] {
        ask(&mut app, false, sent, joined, runs);
        assert!(shows(&app, "Zed asked you to stream"));
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Stream").expect("the button");
    });
    assert!(
        app.call.popup.is_some() || app.call.share_listing.is_some(),
        "what to share is looked for"
    );
}

#[test]
fn a_servers_tag_can_be_worn_from_its_menu() {
    use yapfast_core::chat::Event as Told;
    let offered = |tag: bool| {
        discord_server(0, move |server, _| {
            server.tag = tag.then(|| {
                serde_json::from_value(serde_json::json!({
                    "text": "CREW", "badge": null, "guild": 10,
                }))
                .expect("a tag")
            });
        })
    };
    let (mut app, _folder) = offered(false);
    open(&mut app, SERVER, true);
    assert!(!groups(&app).concat().contains(&"Server Tag".to_owned()));

    let (mut app, _folder) = offered(true);
    let show = |app: &mut App| {
        open(app, SERVER, true);
        let first = groups(app).swap_remove(0);
        assert_eq!(first, ["Server Boost", "Server Tag"]);
        let _ = choose(app, &["Server Tag"]);
        for words in ["Adopt this server's tag", "CREW", "Edit Profile"] {
            assert!(shows(app, words), "{words}");
        }
    };
    show(&mut app);
    interact(&mut app, |ui| {
        ui.click("Adopt Tag").expect("the button");
    });
    let saves: Vec<_> = std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Discord(DiscordCommand::SaveProfile { server, change }) => {
                Some((server, change.primary_server))
            }
            _ => None,
        })
        .collect();
    assert_eq!(saves, [(None, Some(Some("10".to_owned())))]);
    // Refused, it says why and stays; done, it closes.
    let told = |app: &mut App, result| {
        app.client.apply(Told::ProfileSaved {
            server: None,
            result,
        });
        let _ = app.sync();
    };
    told(&mut app, Err("Not now".into()));
    assert!(shows(&app, "Not now"));
    interact(&mut app, |ui| {
        ui.click("Adopt Tag").expect("again");
    });
    told(&mut app, Ok(()));
    assert!(app.client.state().adopt_tag.is_none());

    // Edit Profile opens the profile in Settings with the tag chosen.
    show(&mut app);
    interact(&mut app, |ui| {
        ui.click("Edit Profile").expect("the button");
    });
    let editor = app.client.state().profile_editor.as_ref().expect("open");
    assert!(editor.page);
    assert_eq!(editor.chosen_tag, Some(Some("10".to_owned())));
}

/// The menu open now: its rows' words, and what each copies or acts on.
fn keys(app: &App) -> Vec<(String, String)> {
    let menu = app.win.menu.as_ref().expect("a menu");
    menu.rows
        .iter()
        .map(|row| (row.label.to_string(), row.key.clone()))
        .collect()
}

#[test]
fn a_forums_tag_copies_its_id_with_developer_mode() {
    let (mut app, _folder) = discord_server(0, |server, _| {
        let forum = yapfast_core::yapfast_discord::ready::server(&serde_json::json!({
            "id": "10", "owner_id": "99", "properties": {"name": "Test"},
            "roles": [{"id": "10", "name": "@everyone", "position": 0, "permissions": "0"}],
            "channels": [{"id": "15", "type": 15, "name": "ideas", "position": 2,
                "available_tags": [{"id": "7", "name": "Suggestion"}]}],
        }))
        .expect("the forum");
        server.text_channels.extend(forum.text_channels);
    });
    use yapfast_core::application::{Action, Navigation};
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.dispatch(Action::SelectRoom(IDEAS.into()));
    let _ = app.sync();
    assert_eq!(
        app.forum_post.info.tags.len(),
        1,
        "{:?}",
        app.client.state().selected
    );
    interact(&mut app, |ui| right_click(ui, "Suggestion"));
    assert!(app.win.menu.is_none(), "without Developer Mode");
    app.layout.developer_mode = true;
    interact(&mut app, |ui| right_click(ui, "Suggestion"));
    assert_eq!(keys(&app), [("Copy Tag ID".into(), "7".into())]);
}

#[test]
fn a_command_being_written_copies_its_id_with_developer_mode() {
    let (mut app, _folder) = super::writing::with_commands(0);
    interact(&mut app, |ui| {
        ui.click("/echo").expect("echo in the list");
    });
    app.layout.developer_mode = true;
    interact(&mut app, |ui| right_click(ui, "/echo"));
    assert_eq!(keys(&app), [("Copy Command ID".into(), "502".into())]);
}

#[test]
fn an_automod_rules_menu_edits_deletes_and_copies_its_id() {
    use yapfast_core::chat::{Event as Change, SettingsSection};
    let (mut app, _folder) = discord_server(permission::MANAGE_GUILD, |_, _| {});
    super::server::open_settings(&mut app);
    app.client
        .dispatch(yapfast_core::application::Action::ServerSettingsSection(
            SettingsSection::AutoMod,
        ));
    let asked = app.client.sent.iter().rev().find_map(|sent| match sent {
        Command::Discord(DiscordCommand::Rest { ticket, .. }) => Some(*ticket),
        _ => None,
    });
    app.client.apply(Change::RestDone {
        ticket: asked.expect("the rules are asked for"),
        result: Ok(vec![serde_json::json!([{
            "id": "77", "name": "No spam", "enabled": true, "trigger_type": 1,
            "trigger_metadata": {"keyword_filter": ["spam"]}, "actions": [],
        }])]),
    });
    let _ = app.sync();
    interact(&mut app, |ui| right_click(ui, "No spam"));
    let own = [
        ("Edit Rule".to_owned(), "edit:77".to_owned()),
        ("Delete Rule".to_owned(), "delete:77".to_owned()),
    ];
    assert_eq!(keys(&app), own);
    app.layout.developer_mode = true;
    interact(&mut app, |ui| right_click(ui, "No spam"));
    let mut all = own.to_vec();
    all.push(("Copy AutoMod Rule ID".into(), "77".into()));
    assert_eq!(keys(&app), all);
    // Each does what the row's own button does: a delete asks first.
    let _ = app.update(crate::server_settings::press("delete:77".into()));
    assert!(shows(&app, "Delete Rule"));
}

#[test]
fn a_bots_profile_copies_its_apps_id_with_developer_mode() {
    use yapfast_core::{application::ProfileView, chat::Profile};
    let (mut app, _folder) = everything();
    change(&mut app, |state| {
        state.profile = Some(Arc::new(ProfileView {
            profile: Profile {
                id: "4".into(),
                application: Some("500".into()),
                ..Default::default()
            },
            ..Default::default()
        }));
    });
    let ids = |app: &mut App, location| {
        let _ = crate::person_menu::open_person_menu(app, "4", Point::new(300.0, 200.0), location);
        keys(app)
            .into_iter()
            .filter(|(words, _)| words == "Copy App ID")
            .map(|(_, id)| id)
            .collect::<Vec<_>>()
    };
    app.layout.developer_mode = false;
    let more = crate::person_menu::PROFILE_OVERFLOW;
    assert!(ids(&mut app, more).is_empty());
    app.layout.developer_mode = true;
    assert_eq!(ids(&mut app, more), ["500"]);
    assert!(ids(&mut app, crate::person_menu::CONTEXT_MENU).is_empty());
}

/// The conversations the core opened since last asked.
fn opened(app: &mut App) -> Vec<String> {
    std::mem::take(&mut app.client.sent)
        .into_iter()
        .filter_map(|command| match command {
            Command::Open(room) => Some(room),
            _ => None,
        })
        .collect()
}

#[test]
fn a_channel_with_spoilers_asks_before_it_shows_and_can_be_hidden_again() {
    use yapfast_core::application::{Action, Navigation};
    let asks =
        "This channel may contain spoilers. Do you wish to see the contents of this channel?";
    let rehide = "Re-hide Spoiler Channel".to_owned();
    let (mut app, _folder) = discord_server(0, |server, _| {
        server.text_channels.push(Channel {
            channel_type: Some(0),
            id: "20".into(),
            name: "finale".into(),
            topic: Some("The last episode".into()),
            position: 3,
            parent: Some("4".into()),
            spoiler: true,
            ..Default::default()
        });
    });
    let finale = "discord:10:20";
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client.dispatch(Action::SelectRoom(GENERAL.into()));
    let _ = app.sync();
    app.client.sent.clear();
    // Nothing of it loads until it's agreed to, and its menu has no row to
    // hide it.
    let show = |app: &mut App| {
        app.client.dispatch(Action::SelectRoom(finale.into()));
        let _ = app.sync();
    };
    show(&mut app);
    assert!(opened(&mut app).is_empty());
    assert!(shows(&app, asks) && shows(&app, "The last episode"));
    assert!(!shows(&app, "Message #finale"));
    open(&mut app, finale, false);
    assert!(!groups(&app).concat().contains(&rehide));
    app.win.menu = None;
    // Go Back shows the channel before it.
    interact(&mut app, |ui| {
        ui.click("Go Back").expect("the button");
    });
    assert_eq!(app.client.state().selected.as_deref(), Some(GENERAL));
    show(&mut app);
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Continue").expect("the button");
    });
    assert_eq!(opened(&mut app), [finale]);
    assert!(!shows(&app, asks));
    // Agreed to for good, on this device.
    assert_eq!(app.layout.gates_passed.len(), 1);
    app.client.dispatch(Action::SelectRoom(GENERAL.into()));
    show(&mut app);
    assert!(!shows(&app, asks));
    // Until its menu hides it again.
    open(&mut app, finale, false);
    let rows = groups(&app);
    let at = rows.iter().position(|group| *group == [rehide.clone()]);
    let at = at.unwrap_or_else(|| panic!("not a group of its own: {rows:?}"));
    assert!(
        rows[at - 1].iter().any(|row| row == "Mute Channel"),
        "{rows:?}"
    );
    let _ = choose(&mut app, &["Re-hide Spoiler Channel"]);
    assert!(shows(&app, asks));
    assert!(app.layout.gates_passed.is_empty());
}

#[test]
fn a_spoiler_channels_messages_say_nothing_in_a_search_or_the_inbox() {
    use yapfast_core::application::{Action, Navigation};
    let (mut app, _folder) = discord_server(0, |server, _| {
        server
            .text_channels
            .iter_mut()
            .find(|channel| GENERAL.ends_with(&format!(":{}", channel.id)))
            .expect("#general")
            .spoiler = true;
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    let hidden = "Sent a message in a spoiler channel";
    search_finds(&mut app, found_message(false, false));
    let said = |app: &App| app.searching.results[0].found.message.body.clone();
    assert_eq!(said(&app), hidden);
    assert_eq!(app.searching.results[0].found.message.author, "Bob");
    // The inbox lists the channel, and asks for nothing of it.
    change(&mut app, |state| {
        let room = state.rooms.iter_mut().find(|room| room.id == GENERAL);
        Arc::make_mut(room.expect("#general")).unread = 3;
    });
    let fetches = |app: &App| {
        let blocks = crate::unreads::blocks(app);
        let block = blocks.iter().find(|block| block.room == GENERAL);
        block.expect("listed").fetches
    };
    assert!(!fetches(&app));

    // Agreed to, both show.
    app.client.dispatch(Action::SelectRoom(GENERAL.into()));
    app.client.dispatch(Action::PassGate);
    let _ = app.sync();
    assert_eq!(said(&app), "The plan for tonight");
    assert!(fetches(&app));

    // Hidden again, what the inbox already had goes too.
    let page = yapfast_core::chat::UnreadPage {
        messages: vec![found_message(false, false)],
        more: false,
    };
    let _ = app.update(Message::Bar(crate::window_bar::Event::Inbox));
    change(&mut app, |state| {
        state.unreads.insert(GENERAL.into(), Some(Ok(page.clone())));
    });
    let laid = |app: &App| app.inbox.as_ref().expect("open").shown.contains_key(GENERAL);
    let _ = app.sync();
    assert!(laid(&app));
    app.client.dispatch(Action::RehideSpoilers(GENERAL.into()));
    let _ = app.sync();
    assert!(!laid(&app));

    // A thread in it that isn't listed is behind the same gate.
    let thread = Some(("Plans".into(), Some(GENERAL.into())));
    let room = format!("{SERVER}:999");
    search_finds_in(&mut app, &room, thread, found_message(false, false));
    assert_eq!(said(&app), hidden);
}

#[test]
fn joining_a_voice_channel_with_spoilers_asks_first() {
    use yapfast_core::{application::Action, voice::Command as Voice};
    let asks = "This channel may contain spoilers. Do you wish to join this voice channel?";
    let (mut app, _folder) = discord_server(permission::ADMINISTRATOR, |server, _| {
        server.voice_channels[0].spoiler = true;
    });
    let joined = |app: &mut App| {
        let sent = std::mem::take(&mut app.client.sent);
        sent.iter()
            .any(|command| matches!(command, Command::Voice(Voice::Join(room)) if room == LOUNGE))
    };
    let join = |app: &mut App| {
        app.client.sent.clear();
        app.client.dispatch(Action::RequestJoinVoice(LOUNGE.into()));
        let _ = app.sync();
    };
    join(&mut app);
    assert!(shows(&app, asks) && !joined(&mut app));
    interact(&mut app, |ui| {
        ui.click("Go Back").expect("the button");
    });
    assert!(!shows(&app, asks) && !joined(&mut app));
    join(&mut app);
    interact(&mut app, |ui| {
        ui.click("Continue").expect("the button");
    });
    assert!(joined(&mut app));
}

#[test]
fn an_age_restricted_channel_asks_once_for_its_server() {
    use yapfast_core::application::{Action, Navigation};
    let asks =
        "This channel contains adult content marked as age-restricted. Do you wish to proceed?";
    let (mut app, _folder) = discord_server(0, |server, _| {
        for id in ["20", "21"] {
            server.text_channels.push(Channel {
                channel_type: Some(0),
                id: id.into(),
                name: format!("adults {id}"),
                parent: Some("4".into()),
                nsfw: true,
                ..Default::default()
            });
        }
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    app.client
        .dispatch(Action::SelectRoom("discord:10:20".into()));
    let _ = app.sync();
    assert!(shows(&app, "Age-Restricted Channel") && shows(&app, asks));
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Continue").expect("the button");
    });
    app.client
        .dispatch(Action::SelectRoom("discord:10:21".into()));
    let _ = app.sync();
    assert!(!shows(&app, asks));
    assert_eq!(opened(&mut app), ["discord:10:20", "discord:10:21"]);
}
