use super::{preview, start};
use crate::{
    app::Message,
    settings::{self, Section},
    shortcuts::{self, Shortcut},
};

#[test]
fn built_in_shortcuts_show_the_list_and_respect_dialogs_and_recording() {
    let (mut app, _folder) = preview();
    let _ = shortcuts::update(&mut app, Shortcut::Inbox);
    assert!(app.inbox.is_some());
    let _ = shortcuts::update(&mut app, Shortcut::Inbox);
    assert!(app.inbox.is_none());
    let _ = shortcuts::update(&mut app, Shortcut::Help);
    assert_eq!(app.win.settings_section, Section::Keybinds);
    assert!(app.win.settings.get().is_some());
    let _ = shortcuts::update(&mut app, Shortcut::Inbox);
    assert!(app.inbox.is_none(), "settings keep chat shortcuts out");
    let deafened = app.layout.deafen_on_join;
    let _ = shortcuts::update(&mut app, Shortcut::Deafen);
    assert_eq!(
        app.layout.deafen_on_join, !deafened,
        "voice works in settings"
    );
    let _ = app.update(crate::app::settings(settings::Event::Record(
        settings::keybinds::Target::Talk,
        true,
    )));
    let _ = shortcuts::update(&mut app, Shortcut::Deafen);
    assert_eq!(
        app.layout.deafen_on_join, !deafened,
        "recording suppresses built-ins"
    );
}

#[test]
fn built_in_shortcuts_do_nothing_before_signin() {
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    let mut app = start(&folder, false);
    let _ = shortcuts::update(&mut app, Shortcut::Help);
    assert!(app.win.settings.get().is_none());
}

#[test]
fn alt_arrows_switch_channels_even_when_captured_by_a_widget() {
    use iced::{
        event::Status,
        keyboard::{
            Key, Modifiers,
            key::{Code, Named, Physical},
        },
    };

    let (mut app, _folder) = preview();
    let window = app.shell.window.expect("preview window");
    let selected = |app: &crate::app::App| app.client.state().selected.clone();
    let up = || {
        shortcuts::heard(
            &Key::Named(Named::ArrowUp),
            Physical::Code(Code::ArrowUp),
            Modifiers::ALT,
            Status::Captured,
            window,
        )
        .expect("previous channel")
    };
    let down = || {
        shortcuts::heard(
            &Key::Named(Named::ArrowDown),
            Physical::Code(Code::ArrowDown),
            Modifiers::ALT,
            Status::Ignored,
            window,
        )
        .expect("next channel")
    };

    assert_eq!(selected(&app).as_deref(), Some("general"));
    let _ = app.update(up());
    assert_eq!(selected(&app).as_deref(), Some("general"));
    let _ = app.update(down());
    assert_eq!(selected(&app).as_deref(), Some("games"));
    let _ = app.update(down());
    let _ = app.update(down());
    assert_eq!(selected(&app).as_deref(), Some("weekend"));
    assert!(!app.client.state().voice.active());
    let _ = app.update(up());
    assert_eq!(selected(&app).as_deref(), Some("games"));
}

#[test]
fn configured_keybinds_take_priority_over_built_ins() {
    use iced::keyboard::{
        Key, Location, Modifiers,
        key::{Code, Named, Physical},
    };
    use yapfast_core::keybinds::{Action, Shortcut as Keys, Watched};
    let (mut app, _folder) = preview();
    let record = |key, code, location| {
        settings::keybinds::recorded(&key, Physical::Code(code), location).expect("recorded key")
    };
    let keys = Keys::new(vec![
        record(
            Key::Named(Named::Control),
            Code::ControlLeft,
            Location::Left,
        ),
        record(Key::Named(Named::Shift), Code::ShiftLeft, Location::Left),
        record(Key::Character("m".into()), Code::KeyM, Location::Standard),
    ])
    .expect("chord");
    app.keybinds.watched = vec![Watched {
        id: "test".into(),
        action: Action::ToggleMute,
        keys,
    }];
    let physical = Physical::Code(Code::KeyM);
    let chord = Modifiers::CTRL | Modifiers::SHIFT;
    assert!(shortcuts::custom_owns(&app, physical, chord));
    assert!(!shortcuts::custom_owns(&app, physical, Modifiers::CTRL));
    assert!(!shortcuts::custom_owns(
        &app,
        Physical::Code(Code::KeyD),
        chord
    ));
    app.keybinds.status = Some(yapfast_core::keybinds::Status {
        reach: yapfast_core::keybinds::Reach::Desktop,
        given: Default::default(),
    });
    assert!(
        !shortcuts::custom_owns(&app, physical, chord),
        "an unapproved portal shortcut cannot suppress a built-in"
    );
}

#[test]
fn a_built_in_chord_does_not_also_act_on_the_focused_message() {
    use iced::keyboard::{
        Key, Modifiers,
        key::{Code, Named, Physical},
    };
    let (mut app, _folder) = preview();
    app.keyed = Some(
        app.timeline
            .messages
            .iter()
            .find(|message| message.own && message.can_edit)
            .expect("own message")
            .item
            .clone(),
    );
    let keyed = app.keyed.clone();
    let _ = app.update(Message::Pressed(
        Key::Character("e".into()),
        Modifiers::CTRL,
        Physical::Code(Code::KeyE),
        None,
    ));
    assert!(
        app.client.state().edit().is_none(),
        "Ctrl+E must not also edit"
    );
    let _ = app.update(Message::Pressed(
        Key::Named(Named::Enter),
        Modifiers::CTRL,
        Physical::Code(Code::Enter),
        None,
    ));
    assert!(
        app.win.menu.is_none(),
        "Ctrl+Enter must not open the message menu"
    );
    let _ = app.update(Message::Pressed(
        Key::Named(Named::ArrowUp),
        Modifiers::CTRL | Modifiers::ALT,
        Physical::Code(Code::ArrowUp),
        None,
    ));
    assert_eq!(
        app.keyed, keyed,
        "server navigation must not step through messages"
    );
    let _ = app.update(Message::Shortcut(
        Shortcut::Emoji,
        Physical::Code(Code::KeyE),
        Modifiers::CTRL,
        iced::window::Id::unique(),
    ));
    assert_eq!(
        app.win.picker.get().map(|picker| picker.tab),
        Some(crate::picker::Tab::Emoji)
    );
}

#[test]
fn recording_does_not_type_into_or_navigate_messages() {
    use iced::keyboard::{
        Key, Modifiers,
        key::{Code, Physical},
    };
    let (mut app, _folder) = preview();
    let _ = shortcuts::update(&mut app, Shortcut::Help);
    let _ = app.update(crate::app::settings(settings::Event::Record(
        settings::keybinds::Target::Talk,
        true,
    )));
    let draft = app.composer.draft.text();
    let _ = app.update(Message::Pressed(
        Key::Character("x".into()),
        Modifiers::default(),
        Physical::Code(Code::KeyX),
        yapfast_iced_kit::field::Typed::of(&Key::Character("x".into()), Modifiers::default()),
    ));
    assert_eq!(app.composer.draft.text(), draft);
    assert!(app.recording_keybind());
}

/// The shortcut Discord's keys press.
fn keys(
    named: iced::keyboard::key::Named,
    modifiers: iced::keyboard::Modifiers,
) -> Option<Shortcut> {
    use iced::keyboard::{
        Key,
        key::{NativeCode, Physical},
    };
    let physical = Physical::Unidentified(NativeCode::Unidentified);
    shortcuts::pressed(&Key::Named(named), physical, modifiers)
}

#[test]
fn discords_keys_for_unread_channels_and_the_last_server_are_bound() {
    use iced::keyboard::{Modifiers as M, key::Named};
    let (alt, shift, ctrl) = (M::ALT, M::SHIFT, M::CTRL);
    for (named, modifiers, shortcut) in [
        (Named::ArrowDown, alt | shift, Shortcut::NextUnread),
        (Named::ArrowUp, alt | shift, Shortcut::PreviousUnread),
        (Named::ArrowDown, ctrl | alt | shift, Shortcut::NextMention),
        (
            Named::ArrowUp,
            ctrl | alt | shift,
            Shortcut::PreviousMention,
        ),
        (Named::ArrowRight, ctrl | alt, Shortcut::LastServer),
        (Named::Escape, shift, Shortcut::MarkServerRead),
        (Named::F1, M::empty(), Shortcut::GetHelp),
    ] {
        assert_eq!(keys(named, modifiers), Some(shortcut), "{shortcut:?}");
    }
    // Plain Escape and Shift with an arrow stay the window's and the text's.
    assert_eq!(keys(Named::Escape, M::empty()), None);
    assert_eq!(keys(Named::ArrowDown, shift), None);
}

#[test]
fn unread_channels_and_mentions_are_stepped_through_across_servers() {
    use yapfast_core::application::Navigation;
    let (mut app, _folder) = preview();
    let servers: Vec<_> = app
        .client
        .state()
        .servers
        .iter()
        .map(|s| (s.id.clone(), s.channels.clone()))
        .collect();
    let text = |app: &crate::app::App, ids: &[String]| -> Vec<String> {
        let rooms = &app.client.state().rooms;
        let listed = rooms
            .iter()
            .filter(|room| ids.contains(&room.id) && !room.voice);
        listed.map(|room| room.id.clone()).collect()
    };
    let (first, channels) = servers
        .iter()
        .map(|(id, channels)| (id.clone(), text(&app, channels)))
        .find(|(_, channels)| channels.len() > 2)
        .expect("a server with three channels");
    super::change(&mut app, |state| {
        for room in &mut state.rooms {
            let room = std::sync::Arc::make_mut(room);
            room.unread = 0;
            room.mentions = 0;
            room.muted = false;
        }
        state.navigation = Navigation::Server(first.clone());
        state.selected = Some(channels[1].clone());
    });
    let next = |app: &crate::app::App, forward, mentions| {
        app.client
            .state()
            .next_unread(forward, mentions)
            .map(str::to_owned)
    };
    assert_eq!(next(&app, true, false), None, "all read");
    let mark = |app: &mut crate::app::App, id: &str, unread, mentions, muted| {
        super::change(app, |state| {
            let room = state.rooms.iter_mut().find(|room| room.id == id).unwrap();
            let room = std::sync::Arc::make_mut(room);
            (room.unread, room.mentions, room.muted) = (unread, mentions, muted);
        });
    };
    mark(&mut app, &channels[0], 1, 0, false);
    mark(&mut app, &channels[2], 1, 0, false);
    assert_eq!(
        next(&app, true, false).as_deref(),
        Some(channels[2].as_str())
    );
    assert_eq!(
        next(&app, false, false).as_deref(),
        Some(channels[0].as_str())
    );
    // Muted it's passed over, and round it goes; a mention still counts.
    mark(&mut app, &channels[2], 1, 0, true);
    assert_eq!(
        next(&app, true, false).as_deref(),
        Some(channels[0].as_str())
    );
    assert_eq!(next(&app, true, true), None, "no mentions");
    mark(&mut app, &channels[2], 1, 1, true);
    assert_eq!(
        next(&app, true, true).as_deref(),
        Some(channels[2].as_str())
    );
    let _ = shortcuts::update(&mut app, Shortcut::NextMention);
    assert_eq!(
        app.client.state().selected.as_deref(),
        Some(channels[2].as_str())
    );
}

#[test]
fn the_last_server_key_goes_to_the_dms_and_back() {
    use yapfast_core::application::{Action, Navigation};
    let (mut app, _folder) = preview();
    let server = app.client.state().servers[0].id.clone();
    app.client
        .dispatch(Action::Navigate(Navigation::DirectMessages));
    app.client
        .dispatch(Action::Navigate(Navigation::Server(server.clone())));
    let _ = app.sync();
    let _ = shortcuts::update(&mut app, Shortcut::LastServer);
    assert_eq!(app.client.state().navigation, Navigation::DirectMessages);
    let _ = shortcuts::update(&mut app, Shortcut::LastServer);
    assert_eq!(app.client.state().navigation, Navigation::Server(server));
}

#[test]
fn the_group_key_opens_a_new_message_and_categories_fold_all_at_once() {
    let (mut app, _folder) = super::server::discord_server(0, |_, _| {});
    app.client
        .dispatch(yapfast_core::application::Action::Navigate(
            yapfast_core::application::Navigation::Server("discord:10".into()),
        ));
    let _ = app.sync();
    let folded = |app: &crate::app::App| crate::sidebar::tree::category_folded(app, "discord:10:4");
    assert!(!folded(&app));
    let _ = shortcuts::update(&mut app, Shortcut::CollapseCategories);
    assert!(folded(&app));
    let _ = shortcuts::update(&mut app, Shortcut::CollapseCategories);
    assert!(!folded(&app));
    let (key, modifiers) = (
        iced::keyboard::Key::Character("t".into()),
        iced::keyboard::Modifiers::CTRL | iced::keyboard::Modifiers::SHIFT,
    );
    let _ = app.key(key, modifiers, None);
    assert!(
        app.client.state().new_dm.is_some(),
        "no theme package is on"
    );
}

#[test]
fn new_message_chooses_people_with_the_mouse_and_enter() {
    use yapfast_core::{
        application::NewDm,
        chat::{Command, Contact, DiscordCommand},
    };
    let (mut app, _folder) = super::server::discord_server(0, |_, _| {});
    let friend = |id: &str, name: &str| Contact {
        id: id.into(),
        name: name.into(),
        avatar: None,
        detail: "Discord friend".into(),
        discord: true,
    };
    super::change(&mut app, |state| {
        state.new_dm = Some(NewDm {
            discord: vec![friend("5", "Sasha"), friend("6", "Milo")],
            ..NewDm::default()
        });
    });
    super::interact(&mut app, |ui| {
        ui.click("Milo").expect("the first");
    });
    assert!(super::shows(&app, "Create Message"));
    super::change(&mut app, |state| {
        if let Some(new_dm) = &mut state.new_dm {
            new_dm.query = "sa".into();
        }
    });
    super::interact(&mut app, |ui| {
        ui.click(iced::advanced::widget::Id::new(crate::switcher::NEW_DM))
            .expect("the field");
        ui.tap_key(iced::keyboard::key::Named::Enter);
    });
    app.client.sent.clear();
    super::interact(&mut app, |ui| {
        ui.click("Create Group Message").expect("the button");
    });
    assert!(matches!(
        &app.client.sent[..],
        [Command::Discord(DiscordCommand::AddToGroup { room: None, users }), ..]
            if users == &["6", "5"]
    ));
}

/// Presses a keybind of the person's own with `action`.
fn toggled(app: &mut crate::app::App, action: yapfast_core::keybinds::Action) {
    let told = crate::keybinds::Told::Toggled(action);
    let _ = app.update(Message::Keybinds(app.keybinds.count, told));
}

#[test]
fn own_keybinds_switch_places_and_leave_calls_alone_out_of_one() {
    use yapfast_core::{application::Navigation, keybinds::Action};
    let (mut app, _folder) = preview();
    toggled(&mut app, Action::ToggleQuickSwitcher);
    assert!(app.client.state().switcher.is_some());
    toggled(&mut app, Action::ToggleQuickSwitcher);
    assert!(app.client.state().switcher.is_none());
    // Back to the room before, and forward again.
    let rooms: Vec<String> = {
        let state = app.client.state();
        let open = state.rooms_in(&state.navigation);
        let text = open.filter(|room| !room.voice).take(2);
        text.map(|room| room.id.clone()).collect()
    };
    for room in &rooms {
        let select = yapfast_core::application::Action::SelectRoom(room.clone());
        app.client.dispatch(select);
    }
    toggled(&mut app, Action::NavigateBack);
    assert_eq!(app.client.state().selected.as_ref(), Some(&rooms[0]));
    toggled(&mut app, Action::NavigateForward);
    assert_eq!(app.client.state().selected.as_ref(), Some(&rooms[1]));
    assert!(matches!(
        app.client.state().navigation,
        Navigation::Server(_)
    ));
    app.client
        .dispatch(yapfast_core::application::Action::Voice(
            yapfast_core::voice::Command::Leave,
        ));
    for action in [
        Action::ToggleCamera,
        Action::ToggleScreenShare,
        Action::OpenSoundboard,
        Action::HoldSoundboard,
        Action::CloseSoundboard,
        Action::LeaveVoice,
    ] {
        toggled(&mut app, action);
        assert!(app.call.popup.is_none(), "{action:?}");
    }
}

/// Open Soundboard (Hold) shows it while its keys are down, whatever else
/// opened or closed it meanwhile.
#[test]
fn a_held_keybind_shows_the_soundboard_while_its_down() {
    use crate::call::Popup;
    use yapfast_core::keybinds::Action;
    let (mut app, _folder) = preview();
    let join = yapfast_core::application::Action::SelectRoom("lounge".into());
    app.client.dispatch(join);
    let _ = app.sync();
    assert!(app.client.state().voice.active());
    for (action, shown) in [
        (Action::HoldSoundboard, true),
        (Action::CloseSoundboard, false),
        (Action::CloseSoundboard, false),
        (Action::OpenSoundboard, true),
        (Action::HoldSoundboard, true),
        (Action::CloseSoundboard, false),
    ] {
        toggled(&mut app, action);
        assert_eq!(
            app.call.popup == Some(Popup::Soundboard),
            shown,
            "{action:?}"
        );
    }
}

/// Alt+R records a voice message where Record Voice Message does, and
/// writes no letter; a letter Alt makes is still written.
#[test]
fn alt_r_records_a_voice_message_and_writes_nothing() {
    use iced::keyboard::{
        Key, Modifiers,
        key::{Code, Physical},
    };
    use yapfast_core::{
        chat::{Command, DiscordCommand},
        yapfast_discord::ready::permission,
    };
    use yapfast_iced_kit::field::Typed;
    let r = Key::Character("r".into());
    let heard = shortcuts::pressed(&r, Physical::Code(Code::KeyR), Modifiers::ALT);
    assert_eq!(heard, Some(Shortcut::RecordVoice));
    assert_eq!(Typed::from_key_text(&r, Modifiers::ALT, Some("r")), None);
    let made = Typed::from_key_text(&r, Modifiers::ALT, Some("®"));
    assert_eq!(made, Some(Typed::Text("®".into())));
    for (rights, records) in [(permission::SEND_VOICE_MESSAGES, true), (0, false)] {
        let rights = permission::SEND_MESSAGES | rights;
        let (mut app, _folder) = super::server::discord_server(rights, |_, _| {});
        super::change(&mut app, |state| {
            state.selected = Some("discord:10:11".into());
            state.room_ready = true;
        });
        app.client.sent.clear();
        let core = &app.client.app;
        assert_eq!(
            core.can_record_voice_messages(),
            records,
            "{:?}",
            core.state.selected
        );
        let _ = shortcuts::update(&mut app, Shortcut::RecordVoice);
        let started = app.client.sent.iter().any(|command| {
            matches!(
                command,
                Command::Discord(DiscordCommand::StartVoiceRecording { .. })
            )
        });
        assert_eq!(started, records);
    }
}

/// Which keybinds are watched goes with the input mode: priority has one
/// for each.
#[test]
fn priority_keybinds_go_with_the_input_mode() {
    use crate::layout::InputMode;
    use yapfast_core::keybinds::{Action, Binding, Key, Shortcut as Keys};
    let (mut app, _folder) = preview();
    let bindings = [Action::PushToTalkPriority, Action::VoicePriority];
    app.layout.keybinds = bindings
        .into_iter()
        .zip(1..)
        .map(|(action, id)| Binding {
            id,
            action,
            enabled: true,
            keys: Keys::new(vec![Key {
                scancode: id,
                name: id.to_string(),
                trigger: None,
            }]),
            plugin: None,
            channel: None,
        })
        .collect();
    for (mode, action) in [
        (InputMode::PushToTalk, Action::PushToTalkPriority),
        (InputMode::VoiceActivity, Action::VoicePriority),
    ] {
        app.layout.voice.input_mode = mode;
        let watched = crate::keybinds::watched(&app.layout);
        let watched: Vec<_> = watched.iter().map(|watched| watched.action).collect();
        assert_eq!(watched, [action]);
    }
}

/// Switch To Voice Channel: its channel is chosen in Discord's dialog, by
/// a search and by the keys, kept, and joined when the keys are pressed.
#[test]
fn a_keybind_joins_the_voice_channel_chosen_for_it() {
    use super::{interact, server::discord_server, settings::stored, shows};
    use crate::settings::keybinds::Event as Row;
    use yapfast_core::{chat::Command, keybinds::Action, voice::Command as Voice};
    let lounge = "discord:10:14";
    let (mut app, folder) = discord_server(0, |_, _| {});
    super::settings::open(&mut app, Section::Keybinds);
    let keybind = |event| crate::app::settings(settings::Event::Keybind(event));
    interact(&mut app, |ui| {
        ui.click("Add a Keybind").expect("the button");
    });
    let switch = Action::OFFERED
        .iter()
        .position(|action| *action == Action::SwitchVoice)
        .expect("offered");
    let _ = app.update(keybind(Row::Action(0, switch)));
    assert!(shows(&app, "No voice channel selected"));
    // Its search's words are a placeholder, which no text reads.
    let picking = |app: &crate::app::App| {
        let mut ui =
            iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
        ui.find(iced::widget::Id::new(crate::voice_pick::SEARCH))
            .is_ok()
    };
    let pick = |app: &mut crate::app::App| {
        interact(app, |ui| {
            ui.click("Select Channel").expect("the button");
        });
        assert!(picking(app), "its dialog");
    };
    pick(&mut app);
    interact(&mut app, |ui| {
        ui.click(iced::widget::Id::new(crate::voice_pick::SEARCH))
            .expect("the search");
        let _ = ui.typewrite("nowhere at all");
    });
    assert!(shows(
        &app,
        "No voice channels found, perhaps try another search"
    ));
    // Escape leaves it as it was.
    let key = |app: &mut crate::app::App, named| {
        let key = iced::keyboard::Key::Named(named);
        let _ = app.update(crate::app::Message::Key(key, Default::default()));
    };
    key(&mut app, iced::keyboard::key::Named::Escape);
    assert!(!picking(&app));
    assert!(app.win.settings.get().is_some(), "Settings stay open");
    assert_eq!(app.layout.keybinds[0].channel, None);
    // With nothing searched for, the channels are listed; Enter takes the
    // one lit.
    pick(&mut app);
    key(&mut app, iced::keyboard::key::Named::Enter);
    assert_eq!(app.layout.keybinds[0].channel.as_deref(), Some(lounge));
    assert_eq!(stored(&folder)["keybinds"][0]["channel"], lounge);
    assert!(!shows(&app, "No voice channel selected"));
    app.client.sent.clear();
    toggled(&mut app, Action::SwitchVoiceBinding(1));
    let sent = std::mem::take(&mut app.client.sent);
    assert!(
        matches!(sent.as_slice(), [Command::Voice(Voice::Join(room))] if room == lounge),
        "it joins once"
    );
}
