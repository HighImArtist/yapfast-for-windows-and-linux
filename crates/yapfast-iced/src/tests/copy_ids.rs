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
    interact(&mut app, |ui| right_click(ui, "Leads"));
    assert!(app.win.menu.is_none(), "nothing to offer without it");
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
        (Target::User("5".into()), "Copy User ID", "5"),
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
            assert!(app.win.menu.is_some(), "the message's menu");
            assert_eq!(shows(&app, label), developer, "{label}");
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
    for developer in [false, true] {
        app.layout.developer_mode = developer;
        interact(&mut app, |ui| {
            ui.click("1 Event").expect("the events row");
        });
        interact(&mut app, |ui| {
            ui.click("Movie night").expect("the event");
        });
        assert_eq!(shows(&app, "Copy Event ID"), developer);
    }
    assert_eq!(copied(&mut app, "Copy Event ID"), ["77"]);
}
