//! With Developer Mode on, the ids Discord's menus copy: a role's from its
//! chip, from Server Settings and from a mention, a person's and a
//! channel's from a mention, and a server's event's. Each is a right click,
//! the row, and what it writes to the clipboard.

use std::sync::Arc;

use iced_test::Simulator;
use yapfast_core::{
    application::{Action, Navigation, member_server},
    chat::{RoleDetail, ServerRoles, ServerSettingsPage, SettingsSection},
    mention::{Mentioned, Target},
    yapfast_discord::ready::{ScheduledEvent, permission},
};

use super::{
    change, clipboard_writes, interact,
    menus::daves_card,
    preview, right_click,
    server::{SERVER, discord_server, load, open_settings},
    shows,
};
use crate::app::{App, Message};

/// Clicks the row reading `text`: what it writes to the clipboard.
fn copied(app: &mut App, text: &str) -> Vec<String> {
    let messages: Vec<Message> = {
        let mut ui = Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.click(text).expect(text);
        ui.into_messages().collect()
    };
    messages
        .into_iter()
        .flat_map(|message| clipboard_writes(app.update(message)))
        .collect()
}

#[test]
fn a_roles_chip_copies_its_id_with_developer_mode() {
    let mut app = daves_card(member_server(&["30"]), &[("20", "Crew"), ("40", "Leads")]);
    let offers = |app: &App| {
        let menu = app.win.menu.as_ref();
        menu.is_some_and(|menu| menu.rows.iter().any(|row| row.label == "Copy Role ID"))
    };
    interact(&mut app, |ui| right_click(ui, "Leads"));
    assert!(!offers(&app), "no ID without it");
    let _ = app.update(Message::Menu(crate::menus::Event::Close));
    app.layout.developer_mode = true;
    for (name, id) in [("Leads", "40"), ("Crew", "20")] {
        interact(&mut app, |ui| right_click(ui, name));
        assert_eq!(copied(&mut app, "Copy Role ID"), [id], "{name}");
        assert!(app.win.menu.is_none(), "choosing closes it");
        assert!(app.client.state().profile.is_some(), "and not the card");
    }
}

#[test]
fn server_settings_copy_a_roles_id_from_more_and_a_right_click() {
    let (mut app, _folder) = discord_server(permission::MANAGE_ROLES, |_, _| {});
    let role = |id: &str, name: &str, position: i64| RoleDetail {
        id: id.into(),
        name: name.into(),
        position,
        ..Default::default()
    };
    open_settings(&mut app);
    interact(&mut app, |ui| {
        ui.click("Roles").expect("Roles");
    });
    load(
        &mut app,
        SettingsSection::Roles,
        ServerSettingsPage::Roles(ServerRoles {
            roles: vec![role("40", "Leads", 3), role("10", "@everyone", 0)],
            ..Default::default()
        }),
    );
    // Locked above her own, so without Developer Mode there's no menu.
    interact(&mut app, |ui| right_click(ui, "Leads"));
    assert!(!shows(&app, "Duplicate Role"));
    app.layout.developer_mode = true;
    interact(&mut app, |ui| right_click(ui, "Leads"));
    assert!(shows(&app, "Duplicate Role"), "the row's More menu");
    assert_eq!(copied(&mut app, "Copy Role ID"), ["40"]);
    assert!(!shows(&app, "Copy Role ID"), "choosing closes it");
    // What's greyed stays so.
    interact(&mut app, |ui| right_click(ui, "Leads"));
    interact(&mut app, |ui| {
        ui.click("Delete").expect("the greyed row");
    });
    assert!(shows(&app, "Copy Role ID"), "Delete does nothing");
}

#[test]
fn a_right_click_on_a_mention_copies_whom_it_names() {
    let (mut app, _folder) = preview();
    for (target, label, id) in [
        (Target::Role("30".into()), "Copy Role ID", "30"),
        (
            Target::Channel("discord:10:22".into()),
            "Copy Channel ID",
            "22",
        ),
    ] {
        change(&mut app, |state| {
            let mut messages: Vec<_> = state.messages.iter().cloned().collect();
            let last = Arc::make_mut(messages.last_mut().expect("a message"));
            last.body = "@somebody-with-a-long-name".into();
            last.formatted = true;
            last.mentions = vec![Mentioned {
                text: last.body.clone(),
                target,
                color: None,
                at: vec![0],
            }];
            state.messages = Arc::new(messages);
        });
        for developer in [false, true] {
            app.layout.developer_mode = developer;
            interact(&mut app, |ui| {
                let text = ui.find("@somebody-with-a-long-name").expect("the mention");
                let bounds = text.visible_bounds().expect("in view");
                ui.point_at(iced::Point::new(bounds.x + 20.0, bounds.center_y()));
                ui.simulate([
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
                        iced::mouse::Button::Right,
                    )),
                    iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                        iced::mouse::Button::Right,
                    )),
                ]);
            });
            // The menu is about whom it names, not the message.
            let copies = app.win.menu.as_ref().is_some_and(|menu| {
                assert!(menu.rows.iter().all(|row| row.label != "Reply"));
                menu.rows.iter().any(|row| row.label == label)
            });
            assert_eq!(copies, developer, "{label}");
            if developer {
                assert_eq!(copied(&mut app, label), [id]);
            }
            let _ = app.update(Message::Menu(crate::menus::Event::Close));
        }
    }
}

#[test]
fn an_event_copies_its_id_with_developer_mode() {
    let (mut app, _folder) = discord_server(0, |server, _| {
        server.community = true;
        server.events = Arc::new(vec![ScheduledEvent {
            id: "77".into(),
            name: "Movie night".into(),
            start: "2030-01-01T20:00:00+00:00".into(),
            status: 1,
            ..Default::default()
        }]);
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server(SERVER.into())));
    let _ = app.sync();
    interact(&mut app, |ui| {
        ui.click("1 Event").expect("the events row");
    });
    for developer in [false, true] {
        app.layout.developer_mode = developer;
        interact(&mut app, |ui| right_click(ui, "Movie night"));
        let menu = app.win.menu.as_ref().expect("the event's menu");
        let copies = menu.rows.iter().any(|row| row.label == "Copy Event ID");
        assert_eq!(copies, developer);
        if !developer {
            let _ = app.update(Message::Menu(crate::menus::Event::Close));
        }
    }
    assert_eq!(copied(&mut app, "Copy Event ID"), ["77"]);
}

#[test]
fn a_mentioned_persons_menu_copies_their_id() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    for developer in [false, true] {
        app.layout.developer_mode = developer;
        let _ = crate::menus::open_mention_menu(&mut app, "yapfast:user/5");
        let menu = app.win.menu.as_ref().expect("their menu");
        let copies = menu.rows.iter().any(|row| row.label == "Copy User ID");
        assert_eq!(copies, developer);
        if developer {
            assert_eq!(copied(&mut app, "Copy User ID"), ["5"]);
        }
        let _ = app.update(Message::Menu(crate::menus::Event::Close));
    }
}

#[test]
fn a_soundboard_sound_has_discords_menu() {
    use yapfast_core::voice::{SoundChoice, SoundGroup};
    let (mut app, _folder) = discord_server(0, |_, _| {});
    change(&mut app, |state| {
        let sound = |id: &str, guild: Option<&str>| SoundChoice {
            id: id.into(),
            name: format!("Quack {id}"),
            emoji: String::new(),
            picture: None,
            favorite: false,
            guild: guild.map(str::to_owned),
        };
        state.voice.soundboard = Some(
            [SoundGroup {
                name: "Sounds".into(),
                sounds: vec![sound("77", Some("10")), sound("1", None)],
            }]
            .into(),
        );
    });
    let rows = |app: &mut App, id: &str| -> Vec<String> {
        app.win.menu = None;
        let _ = app.update(Message::Call(crate::call::Event::SoundMenu(id.into())));
        let menu = app.win.menu.as_ref();
        menu.map_or_else(Vec::new, |menu| {
            menu.rows.iter().map(|row| row.label.to_string()).collect()
        })
    };
    // No right to change it, no Nitro for an entrance sound.
    assert_eq!(rows(&mut app, "77"), ["Download Sound"]);
    assert!(rows(&mut app, "1").is_empty(), "Discord's own has nothing");
    app.layout.developer_mode = true;
    assert_eq!(rows(&mut app, "1"), ["Copy Sound ID"]);
    assert_eq!(copied(&mut app, "Copy Sound ID"), ["1"]);

    let (mut app, _folder) = discord_server(permission::MANAGE_GUILD_EXPRESSIONS, |_, _| {});
    change(&mut app, |state| {
        state.voice.soundboard = Some(
            [SoundGroup {
                name: "Sounds".into(),
                sounds: vec![SoundChoice {
                    id: "77".into(),
                    name: "Quack".into(),
                    emoji: String::new(),
                    picture: None,
                    favorite: false,
                    guild: Some("10".into()),
                }],
            }]
            .into(),
        );
    });
    assert_eq!(rows(&mut app, "77"), ["Edit Sound", "Download Sound"]);
    let _ = app.update(Message::Menu(crate::menus::Event::Choose(0)));
    let open = app.client.state().server_settings.as_ref();
    assert_eq!(
        open.map(|open| open.section),
        Some(SettingsSection::Soundboard)
    );
}

#[test]
fn an_opened_file_says_what_it_is_and_copies_its_id() {
    let (mut app, _folder) = preview();
    change(&mut app, |state| {
        let mut messages: Vec<_> = state.messages.iter().cloned().collect();
        let last = Arc::make_mut(messages.last_mut().expect("a message"));
        last.item = "i0".into();
        last.attachments = vec![yapfast_core::chat::Attachment {
            name: "cat.png".into(),
            size: Some(2048),
            image: true,
            dimensions: Some((640, 480)),
            preview: None,
            preview_failed: false,
            file: None,
            placement: yapfast_core::chat::Placement::Message,
            from_embed: false,
            gif: None,
            spoiler: false,
            video: false,
            audio: false,
            url: Some("https://cdn.discordapp.com/attachments/11/987/cat.png?ex=1".into()),
            description: Some("A cat".into()),
        }];
        state.messages = Arc::new(messages);
    });
    app.layout.developer_mode = true;
    let opened = |app: &mut App| {
        let _ = app.update(Message::Image(crate::image_viewer::Event::Open(
            "i0".into(),
            0,
        )));
        let _ = app.update(Message::Image(crate::image_viewer::Event::Menu(
            "i0".into(),
            0,
            false,
        )));
        app.win.menu.as_ref().expect("its menu").rows.clone()
    };
    let rows = opened(&mut app);
    let details = rows.iter().find(|row| row.label == "View Details");
    let details: Vec<_> = details
        .expect("View Details")
        .submenu
        .iter()
        .map(|row| (row.label.to_string(), row.key.clone()))
        .collect();
    let says = |label: &str, text: &str| (label.to_owned(), text.to_owned());
    assert_eq!(
        details,
        [
            says("Filename", "cat.png"),
            says("Size", "640x480 (2 KB)"),
            says("Description (Alt Text)", "A cat")
        ]
    );
    assert_eq!(copied(&mut app, "Copy Attachment ID"), ["987"]);
    app.layout.developer_mode = false;
    let rows = opened(&mut app);
    assert!(rows.iter().all(|row| row.label != "Copy Attachment ID"));
}

#[test]
fn a_files_name_copies_its_address_and_itself() {
    let (mut app, _folder) = preview();
    let url = "https://cdn.discordapp.com/attachments/11/987/rules.pdf?ex=1";
    change(&mut app, |state| {
        let mut messages: Vec<_> = state.messages.iter().cloned().collect();
        let last = Arc::make_mut(messages.last_mut().expect("a message"));
        last.attachments = vec![yapfast_core::chat::Attachment {
            name: "rules.pdf".into(),
            size: Some(2048),
            image: false,
            dimensions: None,
            preview: None,
            preview_failed: false,
            file: None,
            placement: yapfast_core::chat::Placement::Message,
            from_embed: false,
            gif: None,
            spoiler: false,
            video: false,
            audio: false,
            url: Some(url.into()),
            description: None,
        }];
        state.messages = Arc::new(messages);
    });
    for (row, text) in [("Copy Media Link", url), ("Copy Text", "rules.pdf")] {
        interact(&mut app, |ui| right_click(ui, "rules.pdf"));
        let menu = app.win.menu.as_ref().expect("the name's menu");
        let rows: Vec<_> = menu.rows.iter().map(|row| row.label.to_string()).collect();
        assert_eq!(rows, ["Copy Media Link", "Copy Text"]);
        assert_eq!(copied(&mut app, row), [text]);
    }
}
