//! Every right-click menu against Discord's: the same rows in the same
//! groups and order, by its desktop client of 29 December 2026, with
//! Yapfast's own under them, and what a row does. A row Discord has that
//! Yapfast hasn't yet is named where it's missing.

use std::sync::Arc;

use iced::Point;
use yapfast_core::{
    chat::{ChatMember, ChatMessage, Command, DiscordCommand},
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
    // Not yet: Create Event, and Report Server and Security Actions.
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
            vec!["Create Channel", "Create Category"],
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
    // Not yet: Use Server Theme, Server Tag, Server Insights, Create Event,
    // Active Threads, App Directory, and the reports.
    assert_eq!(
        groups(&app),
        [
            vec!["Server Boost"],
            vec![
                "Invite to Server",
                "Server Settings",
                "Create Channel",
                "Create Category"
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
                room: GENERAL.into(),
                message,
                thread: None,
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
