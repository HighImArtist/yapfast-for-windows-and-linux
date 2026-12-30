//! Right-click menus for participants and streams, including their audio controls.

use iced::{Point, Task, widget::operation};
use yapfast_core::{
    application::MenuChoice,
    chat::MemberChange,
    i18n::tr,
    voice::Command,
    volume::{self, Kind, MAX_PERCENT},
};

use crate::{
    app::{App, Message, NOBODY},
    call::{Focus, popout},
    controls::Check,
    menu_order::{FOCUS, OWN, STAGE, VOLUME},
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
};

fn volume_row(kind: Kind, person: &str) -> MenuRow {
    let label = match kind {
        Kind::Voice => tr("User Volume"),
        Kind::Stream => tr("Stream Volume"),
    };
    let value = volume::to_slider(volume::get(kind, person)).round() as u32;
    MenuRow::plain(MenuAct::Volume(kind, value), label)
}

/// Play changes immediately, snapping near the default, and save on release.
pub(in crate::call) fn person_volume(app: &mut App, kind: Kind, value: u32, done: bool) {
    let Some(Menu {
        voice: Some((_, person)),
        rows,
        ..
    }) = &mut app.win.menu
    else {
        return;
    };
    let Some(row) = rows
        .iter_mut()
        .find(|row| matches!(row.act, MenuAct::Volume(k, _) if k == kind))
    else {
        return;
    };
    let value = value.min(u32::from(MAX_PERCENT));
    row.act = MenuAct::Volume(kind, value);
    let default = kind.default_gain();
    let gain = if (value as f32 - volume::to_slider(default)).abs() < 1.0 {
        default
    } else {
        volume::from_slider(value as f32)
    };
    volume::set(kind, person, gain);
    if done {
        let voice = &mut app.layout.voice;
        let (kept, key) = if kind == Kind::Stream {
            (&mut voice.stream_volumes, "stream_volumes")
        } else {
            (&mut voice.volumes, "volumes")
        };
        if gain == default {
            kept.remove(person);
        } else {
            kept.insert(person.clone(), gain);
        }
        crate::layout::store(app.client.root(), key, &*kept);
    }
}

/// A right click on a stage tile, its pop-out, or a participant in a list,
/// or a tile's own More Options button, whose menu is `short`: this call's
/// controls, with the rest under a More Options of its own. Discord's rows
/// in its order, with Yapfast's own under them.
#[allow(
    clippy::too_many_arguments,
    reason = "one menu, by where it was opened and on what"
)]
pub(in crate::call) fn open_voice_menu(
    app: &mut App,
    window: Option<(iced::window::Id, iced::Size)>,
    tile: Option<Focus>,
    room: String,
    user: String,
    at: Point,
    short: bool,
) -> Task<Message> {
    use MenuChoice as C;
    let core = &app.client.app;
    let state = app.client.state();
    let voice = &state.voice;
    let in_call = voice
        .participants
        .iter()
        .find(|p| p.person == user || p.id == user);
    let participant = in_call.map(|p| p.id.clone());
    let person = in_call.map_or(user, |p| p.person.clone());
    let listed = core.voice_person(&room, &person);
    let local = in_call.is_some_and(|p| p.local) || state.discord_user.as_ref() == Some(&person);
    let target = tile
        .as_ref()
        .or_else(|| window.and_then(|(id, _)| popout::find(app, id).map(|p| &p.tile)));
    let stream = matches!(target, Some(Focus::Stream(_) | Focus::OwnScreen));
    let watching = in_call.is_some_and(|p| voice.watching.iter().any(|w| w.user == p.id));
    let live = in_call.map_or_else(|| listed.is_some_and(|p| p.streaming), |p| p.streaming);
    let name = listed
        .map(|p| p.name.clone())
        .or_else(|| in_call.map(|p| p.user.clone()))
        .unwrap_or_default();

    let choice_row = |choice| {
        let ticked = match choice {
            C::LocalMute => Some(volume::muted(Kind::Voice, &person)),
            C::StreamMute => Some(volume::muted(Kind::Stream, &person)),
            C::SoundboardMute => Some(volume::soundboard_muted(&person)),
            C::DisableVideo => Some(app.layout.voice.video_disabled_people.contains(&person)),
            C::SelfMute => Some(voice.muted),
            C::SelfDeafen => Some(voice.deafened),
            C::ServerMute => Some(listed.is_some_and(|p| p.server_muted)),
            C::ServerDeafen => Some(listed.is_some_and(|p| p.server_deafened)),
            _ => None,
        };
        let mut row = MenuRow {
            danger: crate::person_menu::danger(choice),
            check: ticked.map_or(Check::None, Check::Box),
            icon: Some(crate::place_menus::icon(choice)),
            ..MenuRow::plain(
                MenuAct::Person(choice),
                crate::person_menu::named(choice, &name),
            )
        };
        if choice == C::MoveTo {
            crate::person_menu::submenu(
                core,
                &mut row,
                choice,
                Some(&person),
                state.selected.as_deref(),
                Some((&room, &person)),
            );
        }
        row
    };
    if !stream && !short {
        // Everything someone's menu has elsewhere, and the call's own.
        let mut rows = Vec::new();
        if local {
            if tile.is_some() {
                rows.push((STAGE, non_video_row(app)));
                rows.push((STAGE, own_camera_row(app)));
            }
        } else {
            rows.push((VOLUME, volume_row(Kind::Voice, &person)));
            if live {
                rows.push((OWN, volume_row(Kind::Stream, &person)));
                if watching {
                    rows.push((OWN, choice_row(C::StreamMute)));
                }
            }
            if tile.is_some() {
                rows.push((STAGE, non_video_row(app)));
            }
        }
        if let Some(tile) = &tile {
            rows.insert(
                0,
                (
                    STAGE,
                    MenuRow::new(
                        MenuAct::PopOut,
                        popout::pop_out_label(app, tile),
                        Icon::Link,
                    )
                    .key(popout::key(tile)),
                ),
            );
            // Someone who shows a picture can take the whole stage.
            let filmed = participant.as_ref().is_some_and(|id| {
                voice
                    .participants
                    .iter()
                    .any(|p| p.id == *id && crate::call::stage::camera_shown(app, p))
            });
            if filmed && state.selected.as_deref() == Some(room.as_str()) {
                let large = app.call.focus.as_ref() == Some(tile);
                let label = if large {
                    tr("Unfocus This Person")
                } else {
                    tr("Focus This Person")
                };
                rows.push((
                    FOCUS,
                    MenuRow::new(MenuAct::FocusTile, label, Icon::Maximize).key(popout::key(tile)),
                ));
            }
        }
        let call = crate::person_menu::Call {
            room,
            rows,
            window,
            tile: tile.is_some() || window.is_some(),
        };
        return crate::person_menu::open_menu(
            app,
            &person,
            at,
            crate::person_menu::CONTEXT_MENU,
            Some(call),
        );
    }
    let choices = if stream {
        Vec::new()
    } else {
        core.voice_person_choices(&room, &person)
    };
    let offered = |of: &[C]| -> Vec<MenuRow> {
        of.iter()
            .filter(|choice| choices.contains(choice))
            .map(|&choice| choice_row(choice))
            .collect()
    };
    let named_row = |choice, label: &'static str| MenuRow {
        label: label.into(),
        ..choice_row(choice)
    };

    // What of a stream's encryption can be compared, and whether the own
    // screen's tile pauses: under a short menu's More Options.
    let mut about_stream = Vec::new();
    if stream {
        if state.stream_code(&person).is_some() {
            about_stream.push(
                MenuRow::new(
                    MenuAct::StreamCode,
                    tr("View Stream Privacy Code"),
                    Icon::Lock,
                )
                .key(person.clone()),
            );
        }
        if core.may_verify(&person) {
            about_stream.push(choice_row(C::VerificationCode));
        }
    }
    let mut groups: Vec<Vec<MenuRow>> = Vec::new();
    // Yapfast's own, under Discord's.
    let mut own = Vec::new();
    match target {
        Some(Focus::OwnScreen) => {
            let mut first = vec![MenuRow {
                danger: true,
                ..MenuRow::new(
                    MenuAct::StopSharing,
                    tr("Stop Streaming"),
                    Icon::ScreenShareOff,
                )
            }];
            if !short {
                first.append(&mut about_stream);
            }
            groups.push(first);
            let submenu = super::share::live_quality_rows(voice);
            if !submenu.is_empty() {
                groups.push(vec![MenuRow {
                    submenu,
                    ..MenuRow::plain(MenuAct::Event, tr("Stream Quality"))
                }]);
            }
        }
        Some(Focus::Stream(id)) => {
            let action = if watching {
                MenuRow::new(MenuAct::StopWatching, tr("Stop Watching"), Icon::EyeOff)
            } else {
                MenuRow::new(
                    MenuAct::WatchStream {
                        alongside: window.is_some(),
                    },
                    tr("Watch Stream"),
                    Icon::Eye,
                )
            };
            let mut first = vec![action.key(id)];
            if watching {
                first.push(named_row(C::StreamMute, tr("Mute")));
            }
            if !short {
                first.append(&mut about_stream);
            }
            groups.push(first);
            groups.push(vec![volume_row(Kind::Stream, &person)]);
            let id = window.map(|(id, _)| id);
            if watching && let Some(zoom) = large_zoom(app, id, &person) {
                groups.push(zoom_rows(zoom));
            }
            if watching {
                groups.push(attenuation_rows(&app.layout.voice));
            }
            // Their stream can take their only tile, so their voice stays
            // within reach of it.
            own.push(volume_row(Kind::Voice, &person));
            own.push(named_row(C::LocalMute, tr("Mute Voice")));
        }
        _ => {
            let mut about = offered(&[C::Profile, C::Message]);
            for row in &mut about {
                if row.act == MenuAct::Person(C::Profile) {
                    row.label = tr("View Profile").into();
                }
            }
            groups.push(about);
            let mut call = Vec::new();
            if local {
                call = offered(&[C::SelfMute, C::SelfDeafen]);
                if in_call.is_some() {
                    call.push(own_camera_row(app));
                    if !voice.cameras.is_empty()
                        && voice.camera_phase == yapfast_core::voice::CameraPhase::Off
                    {
                        call.push(MenuRow::new(
                            MenuAct::PreviewCamera,
                            tr("Preview Camera"),
                            Icon::Eye,
                        ));
                    }
                    call.push(MenuRow::new(
                        MenuAct::VoiceSettings,
                        tr("Voice & Video Settings"),
                        Icon::Settings,
                    ));
                }
            } else {
                call.push(volume_row(Kind::Voice, &person));
                call.push(choice_row(C::LocalMute));
                call.extend(offered(&[C::SoundboardMute, C::DisableVideo]));
                if live {
                    own.push(volume_row(Kind::Stream, &person));
                    if watching {
                        own.push(choice_row(C::StreamMute));
                    }
                }
            }
            groups.push(call);
            let id = if app.layout.developer_mode {
                offered(&[C::CopyId])
            } else {
                Vec::new()
            };
            if local {
                groups.push(id);
            } else {
                let more = grouped(vec![
                    offered(&[C::Ignore, C::Unignore, C::Block, C::Unblock]),
                    offered(&[
                        C::ServerMute,
                        C::ServerDeafen,
                        C::Disconnect,
                        C::Timeout,
                        C::RemoveTimeout,
                        C::Kick,
                        C::Ban,
                    ]),
                    id,
                ]);
                if !more.is_empty() {
                    groups.push(vec![MenuRow {
                        submenu: more,
                        ..MenuRow::new(MenuAct::OpenSide, tr("More Options"), Icon::Ellipsis)
                    }]);
                }
            }
            own.extend(offered(&[C::MoveTo]));
        }
    }
    if let Some(tile) = &tile {
        let pop_out = MenuRow::new(
            MenuAct::PopOut,
            popout::pop_out_label(app, tile),
            Icon::Link,
        )
        .key(popout::key(tile));
        // On a stream it's Discord's, on someone's own tile Yapfast's.
        if stream && short {
            about_stream.push(pop_out);
            groups.push(vec![MenuRow {
                submenu: about_stream,
                ..MenuRow::new(MenuAct::OpenSide, tr("More Options"), Icon::Ellipsis)
            }]);
        } else if stream {
            groups.push(vec![pop_out]);
        } else {
            own.insert(0, pop_out);
        }
    }
    if matches!(target, Some(Focus::OwnScreen)) {
        groups.push(vec![MenuRow {
            check: Check::Box(!app.call.hide_own_screen),
            ..MenuRow::plain(MenuAct::ToggleOwnScreen, tr("Show My Screen Share"))
        }]);
        if let Some(last) = groups.last_mut() {
            let pauses = app.layout.voice.pause_own_screen.unwrap_or(true);
            last.push(MenuRow {
                check: Check::Box(pauses),
                ..MenuRow::plain(
                    MenuAct::TogglePauseOwnScreen,
                    tr("Pause Preview When Yapfast Isn't Focused"),
                )
            });
        }
    }
    groups.push(own);
    let rows = grouped(groups);
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        voice: Some((room, person)),
        window,
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    operation::focus(NOBODY)
}

/// The zoom of someone's stream where it's large: in a window of its own,
/// or alone on the stage.
fn large_zoom(
    app: &App,
    window: Option<iced::window::Id>,
    person: &str,
) -> Option<crate::media_zoom::StreamZoom> {
    match window {
        Some(id) => super::super::popout::find(app, id).map(|popout| popout.zoom),
        None => matches!(&app.call.focus, Some(Focus::Stream(id)) if id == person)
            .then_some(app.call.stream_zoom),
    }
}

/// How close a large stream is, and whether it fills its place.
fn zoom_rows(zoom: crate::media_zoom::StreamZoom) -> Vec<MenuRow> {
    let percent = (zoom.scale() * 100.0).round() as u32;
    vec![
        MenuRow::plain(MenuAct::StreamZoom(percent), tr("Stream Zoom")),
        MenuRow {
            check: Check::Box(zoom.fill),
            ..MenuRow::new(
                MenuAct::ToggleFill,
                tr("Fit stream to container"),
                Icon::Maximize,
            )
        },
    ]
}

/// The open menu's zoom rows say the zoom there is.
pub(in crate::call) fn show_zoom(app: &mut App, window: Option<iced::window::Id>) {
    let zoom = match window {
        Some(id) => super::super::popout::find(app, id).map(|popout| popout.zoom),
        None => Some(app.call.stream_zoom),
    };
    let (Some(zoom), Some(menu)) = (zoom, &mut app.win.menu) else {
        return;
    };
    for row in &mut menu.rows {
        for shown in zoom_rows(zoom) {
            match (&row.act, &shown.act) {
                (MenuAct::StreamZoom(_), MenuAct::StreamZoom(_))
                | (MenuAct::ToggleFill, MenuAct::ToggleFill) => {
                    row.act = shown.act;
                    row.check = shown.check;
                }
                _ => {}
            }
        }
    }
}

/// Stream Attenuation's tick, and while it's on, its strength.
fn attenuation_rows(voice: &crate::layout::Voice) -> Vec<MenuRow> {
    let on = voice.stream_attenuation.unwrap_or(true);
    let toggle = MenuRow {
        check: Check::Box(on),
        ..MenuRow::new(
            MenuAct::ToggleAttenuation,
            tr("Stream Attenuation"),
            Icon::Volume,
        )
    };
    let strength = MenuRow::plain(
        MenuAct::Attenuation(voice.attenuation_strength()),
        tr("Stream Attenuation Strength"),
    );
    std::iter::once(toggle)
        .chain(on.then_some(strength))
        .collect()
}

/// Turns Stream Attenuation on or off; its menu stays, with or without the
/// slider.
pub(in crate::call) fn toggle_attenuation(app: &mut App) {
    let voice = &mut app.layout.voice;
    let on = !voice.stream_attenuation.unwrap_or(true);
    voice.stream_attenuation = Some(on);
    volume::set_attenuation(voice.attenuation());
    let rows = attenuation_rows(voice);
    crate::layout::store(app.client.root(), "stream_attenuation", on);
    if let Some(menu) = &mut app.win.menu {
        let ours = |row: &MenuRow| {
            matches!(
                row.act,
                MenuAct::ToggleAttenuation | MenuAct::Attenuation(_)
            )
        };
        if let Some(at) = menu.rows.iter().position(ours) {
            let separated = menu.rows[at].separated;
            menu.rows.retain(|row| !ours(row));
            menu.rows.splice(at..at, rows);
            menu.rows[at].separated = separated;
        }
    }
}

pub(in crate::call) fn set_attenuation(app: &mut App, percent: u8, done: bool) {
    let percent = percent.min(100);
    let voice = &mut app.layout.voice;
    voice.stream_attenuation_strength = Some(percent);
    volume::set_attenuation(voice.attenuation());
    if let Some(menu) = &mut app.win.menu {
        for row in &mut menu.rows {
            if matches!(row.act, MenuAct::Attenuation(_)) {
                row.act = MenuAct::Attenuation(percent);
            }
        }
    }
    if done {
        crate::layout::store(app.client.root(), "stream_attenuation_strength", percent);
    }
}

/// Whether this account's own camera shows in the call's grid.
fn own_camera_row(app: &App) -> MenuRow {
    MenuRow {
        check: Check::Box(!app.call.hide_own_camera),
        ..MenuRow::new(
            MenuAct::ToggleOwnCamera,
            tr("Show My Own Camera"),
            Icon::Video,
        )
    }
}

/// Whether the call's grid shows those without a picture.
fn non_video_row(app: &App) -> MenuRow {
    MenuRow {
        check: Check::Box(!app.call.hide_non_video),
        ..MenuRow::new(
            MenuAct::ToggleNonVideo,
            tr("Show Non-Video Participants"),
            Icon::Users,
        )
    }
}

/// A menu's groups as its rows, with a line between them.
fn grouped(groups: Vec<Vec<MenuRow>>) -> Vec<MenuRow> {
    let mut rows: Vec<MenuRow> = Vec::new();
    for mut group in groups {
        if let Some(first) = group.first_mut() {
            first.separated = !rows.is_empty();
        }
        rows.append(&mut group);
    }
    rows
}

pub(in crate::call) fn set_stream_muted(app: &mut App, person: String, muted: bool) {
    volume::mute(Kind::Stream, &person, muted);
    let people = &mut app.layout.voice.muted_streams;
    if muted {
        people.insert(person);
    } else {
        people.remove(&person);
    }
    crate::layout::store(app.client.root(), "muted_streams", &*people);
}

/// A row of someone's voice menu: a checkbox's new state, or what the
/// person menu does.
pub fn choose_voice(
    app: &mut App,
    room: String,
    user: String,
    choice: MenuChoice,
    ticked: Option<bool>,
) -> Task<Message> {
    use yapfast_core::application::Action;
    let keep = |key: &str, people: &mut std::collections::BTreeSet<String>, user: String, muted| {
        if muted {
            people.insert(user);
        } else {
            people.remove(&user);
        }
        crate::layout::store(app.client.root(), key, &*people);
    };
    let voice = &mut app.layout.voice;
    let member = |change| Action::ChangeMember {
        place: room.clone(),
        user: user.clone(),
        change,
    };
    let action = match (choice, ticked) {
        (MenuChoice::LocalMute, Some(muted)) => {
            volume::mute(Kind::Voice, &user, muted);
            keep("muted_people", &mut voice.muted_people, user, muted);
            None
        }
        (MenuChoice::StreamMute, Some(muted)) => {
            set_stream_muted(app, user, muted);
            None
        }
        (MenuChoice::SoundboardMute, Some(muted)) => {
            volume::mute_soundboard(&user, muted);
            keep(
                "soundboard_muted_people",
                &mut voice.soundboard_muted_people,
                user,
                muted,
            );
            None
        }
        (MenuChoice::DisableVideo, Some(disabled)) => {
            // The camera may have no stage slot after this change. Stop
            // every device for this person, including popped-out cameras.
            if disabled {
                for person in &app.client.state().voice.participants {
                    if !person.local
                        && person.person == user
                        && let Some(feed) = &person.video
                    {
                        feed.show_at(None);
                        feed.show_large(false);
                    }
                }
            }
            keep(
                "video_disabled_people",
                &mut voice.video_disabled_people,
                user,
                disabled,
            );
            // Checkbox clicks leave the menu open. Its Pop Out row now
            // refers to the avatar or the camera, whichever the tile shows.
            if let Some(mut menu) = app.win.menu.take() {
                if let Some(row) = menu.rows.iter_mut().find(|row| row.act == MenuAct::PopOut)
                    && let Some(tile) = popout::tile_of_key(&row.key)
                {
                    row.label = popout::pop_out_label(app, &tile).into();
                }
                app.win.menu = Some(menu);
            }
            crate::call::stage::keep_focus(app);
            crate::call::stage::place_videos(app);
            None
        }
        (MenuChoice::SelfMute, Some(muted)) => Some(Action::Voice(Command::Mute(muted))),
        (MenuChoice::SelfDeafen, Some(deafened)) => Some(Action::Voice(Command::Deafen(deafened))),
        (MenuChoice::ServerMute, Some(mute)) => Some(member(MemberChange::ServerMute(mute))),
        (MenuChoice::ServerDeafen, Some(deaf)) => Some(member(MemberChange::ServerDeafen(deaf))),
        (MenuChoice::Disconnect, _) => Some(member(MemberChange::Move(None))),
        _ => {
            // About the call's server, which needn't be the open one.
            return crate::person_menu::choose_in(
                app,
                Some(room),
                user,
                crate::person_menu::CONTEXT_MENU,
                choice,
                None,
            );
        }
    };
    match action {
        Some(action) => {
            app.client.dispatch(action);
            app.sync()
        }
        None => Task::none(),
    }
}
