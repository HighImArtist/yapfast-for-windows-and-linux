//! A Discord channel's settings: opened from the channel's menu over the
//! window, Overview holding its draft until Reset, Permissions' @everyone
//! three ways each, locked where this account can't, and Delete Channel
//! closing them to ask.

use iced::{
    Point,
    keyboard::{self, key},
    widget::Id,
};
use yapfast_core::{
    application::{ChannelInput, ChannelSection, OverwriteState},
    chat::{
        ChannelExtras, ChannelSettings, Command, DiscordCommand, Event, ForumOptions, ThreadOptions,
    },
    yapfast_discord::ready::{self, Channel, permission},
};

use super::{interact, server::discord_server, shows};
use crate::app::{App, Message};

/// #general's room id.
const GENERAL: &str = "discord:10:11";

/// The channel's menu, as a right click on its row opens it, and Edit
/// channel chosen from it.
fn open(app: &mut App) {
    let _ = crate::place_menus::open_place_menu(app, GENERAL, Point::new(120.0, 100.0), false);
    interact(app, |ui| {
        ui.click("Edit Channel").expect("Edit Channel");
    });
}

fn input(app: &mut App, input: ChannelInput) {
    let _ = app.update(Message::ChannelSettings(
        crate::channel_settings::Event::Input(input),
    ));
}

#[test]
fn channel_settings_cover_the_window_with_overview_and_permissions() {
    let (mut app, _folder) = discord_server(
        permission::MANAGE_CHANNELS | permission::MANAGE_ROLES,
        |_, _| {},
    );
    open(&mut app);
    let core = app.client.state().channel_settings.as_ref().expect("open");
    assert_eq!(core.section, ChannelSection::Overview);
    for row in [
        "#GENERAL",
        "Overview",
        "Permissions",
        "Delete Channel",
        "Loading...",
    ] {
        assert!(shows(&app, row), "{row}");
    }

    app.client.apply(Event::ChannelLoaded {
        room: GENERAL.into(),
        result: Ok(ChannelSettings {
            name: "general".into(),
            topic: "Say hi".into(),
            slowmode: 300,
            nsfw: true,
            ..Default::default()
        }),
    });
    let _ = app.sync();
    assert!(!shows(&app, "Loading..."));
    for words in ["CHANNEL TOPIC", "5 minutes", "Age-Restricted Channel"] {
        assert!(shows(&app, words), "{words}");
    }
    assert_eq!(app.channel_screen.get().expect("open").topic(), "Say hi");
    assert!(!shows(&app, "Save Changes"));

    // Typing shows the bar, and another page waits for it.
    interact(&mut app, |ui| {
        ui.click(Id::new("channel-topic"))
            .expect("the topic's field");
        ui.typewrite("!");
    });
    assert!(shows(&app, "Save Changes"));
    interact(&mut app, |ui| {
        ui.click("Permissions").expect("Permissions");
    });
    let core = app.client.state().channel_settings.as_ref().unwrap();
    assert_eq!((core.section, core.nudge), (ChannelSection::Overview, 1));
    interact(&mut app, |ui| {
        ui.click("Reset").expect("Reset");
    });
    assert!(!shows(&app, "Save Changes"));
    assert_eq!(
        app.channel_screen.get().expect("open").topic(),
        "Say hi",
        "as it was"
    );

    // Permissions: @everyone's, three ways each, locked where she can't.
    interact(&mut app, |ui| {
        ui.click("Permissions").expect("Permissions");
    });
    for words in [
        "Channel Permissions",
        "ROLES/MEMBERS",
        "@everyone",
        "GENERAL CHANNEL PERMISSIONS",
        "View Channel",
        "Permissions synced with category: Talk",
        "Private Channel",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(!shows(&app, "Remove @everyone"), "@everyone stays");
    let rules = app.client.app.overwrite_rules(GENERAL);
    assert!(!rules.locked(permission::VIEW_CHANNEL.trailing_zeros()));
    assert!(rules.locked(permission::MANAGE_WEBHOOKS.trailing_zeros()));
    let send = permission::SEND_MESSAGES.trailing_zeros();
    input(&mut app, ChannelInput::Set(send, OverwriteState::Allow));
    assert!(shows(&app, "Save Changes"));
    interact(&mut app, |ui| {
        ui.click("Reset").expect("Reset");
    });
    let _ = app.update(Message::Key(
        keyboard::Key::Named(key::Named::Escape),
        Default::default(),
    ));
    assert!(app.client.state().channel_settings.is_none());
    assert!(!app.channel_screen.is_open(), "let go of with the core's");

    // Delete Channel, last in the sidebar, closes them and asks.
    open(&mut app);
    interact(&mut app, |ui| {
        ui.click("Delete Channel").expect("Delete Channel");
    });
    assert!(app.client.state().channel_settings.is_none());
    assert!(app.client.state().channel_dialog.is_some(), "asks");
}

#[test]
fn channel_settings_keep_their_sidebar_while_discord_is_away() {
    let (mut app, _folder) = discord_server(
        permission::MANAGE_CHANNELS | permission::MANAGE_ROLES,
        |_, _| {},
    );
    open(&mut app);
    assert!(shows(&app, "Permissions"));
    super::change(&mut app, |state| state.discord_online = false);
    assert!(app.client.state().channel_settings.is_some(), "still open");
    for row in ["#GENERAL", "Overview", "Permissions", "Delete Channel"] {
        assert!(shows(&app, row), "{row} while Discord is away");
    }
    super::change(&mut app, |state| state.discord_online = true);
    assert!(shows(&app, "Permissions"));
}

#[test]
fn a_channel_is_marked_as_holding_spoilers() {
    let (mut app, _folder) = discord_server(permission::MANAGE_CHANNELS, |_, _| {});
    open(&mut app);
    app.client.apply(Event::ChannelLoaded {
        room: GENERAL.into(),
        result: Ok(ChannelSettings {
            name: "general".into(),
            nsfw: true,
            // A flag Yapfast doesn't know stays as it is.
            extras: ChannelExtras {
                flags: 1 << 14,
                ..Default::default()
            },
            ..Default::default()
        }),
    });
    let _ = app.sync();
    interact(&mut app, |ui| {
        ui.click("Spoiler Channel").expect("the choice");
    });
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Save Changes").expect("the bar");
    });
    let saved = app.client.sent.iter().find_map(|command| match command {
        Command::Discord(DiscordCommand::EditChannel { settings, .. }) => Some(settings),
        _ => None,
    });
    let saved = saved.expect("a save");
    assert!(!saved.nsfw);
    let flags = (1 << 14) | (1 << 21);
    assert_eq!(saved.patch, Some(serde_json::json!({"flags": flags})));
}

/// A channel of `kind` open in the settings of the room `id`, as Discord
/// answers for it.
fn open_as(app: &mut App, id: &str, kind: u8, threads: Option<ThreadOptions>) {
    use yapfast_core::application::Action;
    app.client.dispatch(Action::OpenChannelSettings(id.into()));
    let voice = matches!(kind, 2 | 13);
    app.client.apply(Event::ChannelLoaded {
        room: id.into(),
        result: Ok(ChannelSettings {
            name: "it".into(),
            user_limit: voice.then_some(0),
            bitrate: voice.then_some(64_000),
            extras: ChannelExtras {
                kind,
                video_quality: voice.then_some(1),
                archive: matches!(kind, 0 | 5 | 15 | 16).then_some(4320),
                forum: matches!(kind, 15 | 16).then(ForumOptions::default),
                thread: threads,
                ..Default::default()
            },
            ..Default::default()
        }),
    });
    let _ = app.sync();
    let core = app.client.state().channel_settings.as_ref();
    assert!(core.is_some_and(|core| core.overview.is_some()), "{id}");
}

/// Of these headings and switches, the ones Overview has, from the top.
fn has(app: &App) -> Vec<String> {
    const ROWS: [&str; 24] = [
        "CATEGORY NAME",
        "CHANNEL NAME",
        "THREAD NAME",
        "POST TITLE",
        "CHANNEL TOPIC",
        "POST GUIDELINES",
        "TAGS",
        "Require people to select tags when posting",
        "DEFAULT REACTION",
        "SLOWMODE",
        "POSTS SLOWMODE",
        "MESSAGES SLOWMODE",
        "DEFAULT LAYOUT",
        "SORT ORDER",
        "TAG MATCHING",
        "Anyone can invite",
        "CONTENT VISIBILITY",
        "Announcement Channel",
        "HIDE AFTER INACTIVITY",
        "Show Option to Save and Copy Embedded Media",
        "BITRATE",
        "VIDEO QUALITY",
        "USER LIMIT",
        "REGION OVERRIDE",
    ];
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let mut found = vec![];
    let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
        if let iced_test::selector::Candidate::Text { content, .. } = candidate
            && ROWS.contains(&content)
        {
            found.push(content.to_owned());
        }
        None::<()>
    });
    found
}

/// A forum's tag and default reaction take their emoji from the picker, which
/// has the characters and that server's own, and Escape closes it first.
#[test]
fn a_forums_emoji_come_from_the_picker() {
    use crate::{channel_settings::Event as Settings, picker::Event as Picker};
    let (mut app, _folder) = discord_server(permission::MANAGE_CHANNELS, |_, _| {});
    open_as(&mut app, GENERAL, 15, None);
    input(&mut app, ChannelInput::AddTag);
    let forum = |app: &App| {
        let settings = app.client.state().channel_settings.as_ref().expect("open");
        let (_, draft) = settings.overview.as_ref().expect("loaded");
        draft.extras.forum.clone().expect("a forum")
    };
    let pick = |app: &mut App, tag| {
        let _ = app.update(Message::ChannelSettings(Settings::PickEmoji(tag)));
        let _ = app.sync();
        let tile = (0..500).find(|at| {
            let picker = app.win.picker.get().expect("the picker");
            picker.emoji_tile(*at).is_some()
        });
        let _ = app.update(Message::Picker(Picker::Pick(tile.expect("an emoji"))));
        let _ = app.sync();
        assert!(!app.win.picker.is_open(), "one is enough");
    };
    pick(&mut app, Some(0));
    assert!(!forum(&app).tags[0].emoji.is_empty());
    assert!(forum(&app).reaction.is_empty());
    pick(&mut app, None);
    assert_eq!(forum(&app).reaction, forum(&app).tags[0].emoji);

    let _ = app.update(Message::ChannelSettings(Settings::PickEmoji(None)));
    assert!(app.win.picker.is_open() && shows(&app, "Pick an emoji to react with."));
    let escape = iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape);
    let _ = app.update(Message::Key(escape, Default::default()));
    assert!(!app.win.picker.is_open(), "the picker goes");
    assert!(app.client.state().channel_settings.is_some(), "alone");
}

/// Overview has Discord's rows for each kind of channel, in its order.
#[test]
fn overview_has_discords_rows_for_every_kind_of_channel() {
    let (mut app, _folder) = discord_server(
        permission::MANAGE_CHANNELS | permission::MANAGE_THREADS,
        |server, _| {
            server.announces = true;
            server.voice_channels.push(Channel {
                channel_type: Some(13),
                id: "16".into(),
                name: "Stage".into(),
                position: 2,
                stage: true,
                ..Default::default()
            });
            let made = ready::server(&serde_json::json!({
                "id": "10", "owner_id": "99", "properties": {"name": "Test"},
                "roles": [], "channels": [{"id": "11", "type": 0, "name": "general"}],
                "threads": [{"id": "45", "type": 12, "name": "Plans", "parent_id": "11",
                             "owner_id": "1", "guild_id": "10",
                             "thread_metadata": {"archived": false, "locked": false}}],
            }))
            .expect("the thread");
            std::sync::Arc::make_mut(&mut server.threads)
                .extend(std::sync::Arc::unwrap_or_clone(made.threads));
        },
    );
    open_as(&mut app, GENERAL, 0, None);
    let text = [
        "CHANNEL NAME",
        "CHANNEL TOPIC",
        "SLOWMODE",
        "CONTENT VISIBILITY",
        "Announcement Channel",
        "HIDE AFTER INACTIVITY",
    ];
    assert_eq!(has(&app), text);
    // An announcement channel has no slowmode.
    input(&mut app, ChannelInput::Announcement(true));
    assert_eq!(has(&app), [&text[..2], &text[3..]].concat());
    input(&mut app, ChannelInput::Undo);
    input(&mut app, ChannelInput::Close);

    let voice = [
        "CHANNEL NAME",
        "SLOWMODE",
        "CONTENT VISIBILITY",
        "BITRATE",
        "VIDEO QUALITY",
        "USER LIMIT",
        "REGION OVERRIDE",
    ];
    open_as(&mut app, "discord:10:14", 2, None);
    assert_eq!(has(&app), voice);
    input(&mut app, ChannelInput::Close);
    // Discord chooses a stage's region itself.
    open_as(&mut app, "discord:10:16", 13, None);
    assert_eq!(has(&app), voice[..6]);
    input(&mut app, ChannelInput::Close);

    let forum = [
        "CHANNEL NAME",
        "POST GUIDELINES",
        "TAGS",
        "Require people to select tags when posting",
        "DEFAULT REACTION",
        "POSTS SLOWMODE",
        "MESSAGES SLOWMODE",
        "DEFAULT LAYOUT",
        "SORT ORDER",
        "TAG MATCHING",
        "CONTENT VISIBILITY",
        "HIDE AFTER INACTIVITY",
    ];
    open_as(&mut app, GENERAL, 15, None);
    assert_eq!(has(&app), forum);
    input(&mut app, ChannelInput::Close);
    // A media channel always shows a gallery.
    open_as(&mut app, GENERAL, 16, None);
    let media = [
        &forum[..7],
        &forum[8..],
        &["Show Option to Save and Copy Embedded Media"],
    ];
    assert_eq!(has(&app), media.concat());
    input(&mut app, ChannelInput::Close);

    let options = ThreadOptions {
        archive: 1440,
        invitable: Some(true),
    };
    open_as(&mut app, "discord:10:45", 12, Some(options));
    let thread = [
        "THREAD NAME",
        "SLOWMODE",
        "HIDE AFTER INACTIVITY",
        "Anyone can invite",
    ];
    assert_eq!(has(&app), thread);
    for words in ["Spoiler Channel", "Delete Thread", "24 Hours"] {
        assert!(super::present(&app, words), "{words}");
    }
    assert!(!super::present(&app, "Permissions"), "its channel's");
}

/// A slowmode Discord doesn't list is typed over the ones it does, taken as
/// seconds, minutes and hours.
#[test]
fn a_slowmode_of_ones_own_is_typed() {
    let (mut app, _folder) = discord_server(permission::MANAGE_CHANNELS, |_, _| {});
    open_as(&mut app, GENERAL, 0, None);
    interact(&mut app, |ui| {
        ui.click("Off").expect("the slowmode");
    });
    for offered in ["5 seconds", "1 minute"] {
        assert!(super::present(&app, offered), "{offered}");
    }
    interact(&mut app, |ui| {
        ui.click(Id::new(crate::channel_settings::OWN_SLOWMODE))
            .expect("the field over them");
        ui.typewrite("3");
    });
    for offered in ["3 seconds", "3 minutes", "3 hours"] {
        assert!(shows(&app, offered), "{offered}");
    }
    interact(&mut app, |ui| {
        ui.click("3 minutes").expect("the choice");
    });
    assert!(!shows(&app, "3 hours"), "the list closes");
    app.client.sent.clear();
    interact(&mut app, |ui| {
        ui.click("Save Changes").expect("the bar");
    });
    let saved = app.client.sent.iter().find_map(|command| match command {
        Command::Discord(DiscordCommand::EditChannel { settings, .. }) => Some(settings.slowmode),
        _ => None,
    });
    assert_eq!(saved, Some(180));
}
