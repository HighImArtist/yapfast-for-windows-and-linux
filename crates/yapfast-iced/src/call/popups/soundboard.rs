//! The soundboard (`Soundboard`): the sounds of each server this
//! account may play, which also lists the entrance sounds to choose from.

use crate::widgets::scroll_view;
use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{Space, button, column, container, row, text},
};
use yapfast_core::voice::{self};

use crate::call::Event;
use crate::{
    app::{App, Message},
    controls::{self},
    fonts::BOLD,
    pictures::Icon,
    widgets::Pic,
};
use yapfast_core::{
    application::Action,
    i18n::{self, tr},
};

pub(crate) const SOUNDBOARD_WIDTH: f32 = 372.0;

pub(super) const SOUNDBOARD_TALLEST: f32 = 440.0;

/// A soundboard row, and a sound's button in it.
pub(super) const SOUND_ROW: f32 = 42.0;

pub(super) const SOUND: f32 = 36.0;

/// The call's soundboard and the entrance sound picker in Settings.
/// A note disables selection. Only the call has preview and favourite buttons.
pub(crate) fn sound_board<'a>(
    ctx: crate::ctx::Ctx<'a>,
    title: &'a str,
    groups: &'a [voice::SoundGroup],
    note: Option<&'a str>,
    extras: bool,
    chosen: impl Fn(&voice::SoundChoice) -> Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let mut top = column![text(title).size(16).font(BOLD).color(theme.text)]
        .spacing(4)
        .padding(Padding {
            top: 14.0,
            left: 14.0,
            right: 14.0,
            bottom: 4.0,
        });
    if let Some(note) = note {
        top = top.push(text(note).size(13).color(theme.muted));
    }
    if groups.is_empty() {
        top = top.push(text(tr("Loading sounds...")).size(13).color(theme.muted));
    }
    // Leave room beside each name for Preview and Favorite. Neither should
    // cover the name when the pointer moves onto it.
    let columns = if extras { 2 } else { 3 };
    let gap = 6.0;
    let cell = (SOUNDBOARD_WIDTH - 20.0 - gap * (columns - 1) as f32) / columns as f32;
    let mut rows = column![].padding([0, 10]);
    let mut count = 0;
    for group in groups {
        rows = rows.push(
            container(
                text(group.name.to_uppercase())
                    .size(12)
                    .font(BOLD)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None),
            )
            .height(SOUND_ROW)
            .padding(Padding {
                bottom: 8.0,
                ..Padding::ZERO
            })
            .align_y(Alignment::End),
        );
        count += 1;
        for chunk in group.sounds.chunks(columns) {
            let mut line = row![].spacing(gap);
            for sound in chunk {
                let press = note.is_none().then(|| chosen(sound));
                line = line.push(sound_button(ctx, sound, cell, press, extras));
            }
            rows = rows.push(container(line).height(SOUND_ROW).align_y(Alignment::Center));
            count += 1;
        }
    }
    let listed = (count.max(1) as f32) * SOUND_ROW + 10.0;
    let room = (SOUNDBOARD_TALLEST - 80.0).max(SOUND_ROW);
    column![
        top,
        scroll_view(rows).height(if listed > room {
            Length::Fixed(room)
        } else {
            Length::Shrink
        })
    ]
    .width(SOUNDBOARD_WIDTH)
    .padding(Padding {
        bottom: 10.0,
        ..Padding::ZERO
    })
    .into()
}

/// The emoji and name play the sound. Only the speaker previews it.
fn sound_button<'a>(
    ctx: crate::ctx::Ctx<'a>,
    sound: &'a voice::SoundChoice,
    width: f32,
    press: Option<Message>,
    extras: bool,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let enabled = press.is_some();
    let picture = match &sound.picture {
        Some(url) => ctx.picture(url, 18, 18, false),
        None => emojis::get(&sound.emoji).and_then(|emoji| ctx.emoji_picture(emoji.as_str(), 18)),
    };
    let mut face = row![].spacing(8).align_y(Alignment::Center);
    if let Some(picture) = picture {
        face = face.push(Pic::square(picture, 18.0));
    } else if sound.picture.is_some() {
        face = face.push(Space::new().width(18).height(18));
    }
    face = face.push(
        text(sound.name.as_str())
            .size(14)
            .color(theme.text)
            .wrapping(text::Wrapping::None)
            .width(Length::Fill),
    );
    let (rest, lit) = (theme.button_default, theme.button_default_hover);
    let opacity = if enabled { 1.0 } else { 0.5 };
    let base = button(
        container(face)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .clip(true)
            .style(move |_| container::Style {
                text_color: None,
                ..Default::default()
            }),
    )
    .padding(Padding::ZERO.left(10).right(if extras { 2 } else { 10 }))
    .width(Length::Fill)
    .height(SOUND)
    .on_press_maybe(press)
    .style(move |_, status| button::Style {
        background: if enabled && controls::lights(status) {
            Some(lit.into())
        } else if extras {
            None
        } else {
            Some(crate::style::faded(rest, opacity).into())
        },
        border: crate::style::round(8),
        ..Default::default()
    });
    if !extras {
        return base.width(width).into();
    }
    let small = |icon, label: String, tint, message| {
        let face = button(ctx.look.glyph(icon, 15, tint).boxed(26))
            .padding(0)
            .width(26)
            .height(26)
            .on_press(message)
            .style(move |_, status| button::Style {
                background: controls::lights(status).then(|| lit.into()),
                border: crate::style::round(6),
                ..Default::default()
            });
        iced::widget::tooltip(
            face,
            controls::tip(theme, label),
            iced::widget::tooltip::Position::Top,
        )
        .gap(6)
    };
    let (icon, label, tint) = if sound.favorite {
        (
            Icon::StarFilled,
            tr("Remove from Favorites"),
            crate::style::hex(crate::style::CROWN),
        )
    } else {
        (Icon::Star, tr("Add to Favorites"), theme.secondary)
    };
    let preview = small(
        Icon::Volume,
        i18n::fill(tr("Preview {}"), &[&sound.name]),
        theme.secondary,
        Message::Call(Event::Preview(sound.id.clone())),
    );
    let star = small(
        icon,
        label.to_owned(),
        tint,
        Message::Call(Event::Favorite(sound.id.clone(), !sound.favorite)),
    );
    let tile = container(
        row![base, preview, star]
            .spacing(2)
            .align_y(Alignment::Center)
            .padding(Padding::ZERO.right(4)),
    )
    .width(width)
    .style(move |_| container::Style {
        background: Some(crate::style::faded(rest, opacity).into()),
        border: crate::style::round(8),
        ..Default::default()
    });
    iced::widget::mouse_area(tile)
        .on_right_press(Message::Call(Event::SoundMenu(sound.id.clone())))
        .into()
}

/// What a sound's own menu does, as Discord's soundboard has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundAct {
    Edit,
    /// The sound this account joins with: in the call's server, or in every
    /// server without one of its own.
    ServerEntrance,
    GlobalEntrance,
    Download,
}

/// The id of the server the call is in, without its network's name.
fn call_server(app: &App) -> Option<String> {
    let room = app.client.state().voice.room.as_deref()?;
    let (guild, _) = yapfast_core::discord::parse_room(room)?;
    (guild != yapfast_core::discord::DM_GUILD).then(|| guild.to_owned())
}

/// A server of the rail by its id without its network's name.
fn listed_server(app: &App, guild: &str) -> Option<String> {
    let servers = &app.client.state().servers;
    let listed = servers
        .iter()
        .find(|server| yapfast_core::discord::parse_server(&server.id) == Some(guild));
    listed.map(|server| server.id.clone())
}

fn sound_of<'a>(app: &'a App, id: &str) -> Option<&'a voice::SoundChoice> {
    let groups = app.client.state().voice.soundboard.as_deref()?;
    groups
        .iter()
        .flat_map(|group| &group.sounds)
        .find(|sound| sound.id == id)
}

/// Opens a sound's menu where it was right clicked.
pub(in crate::call) fn open_sound_menu(app: &mut App, id: &str) -> Task<Message> {
    use crate::menus::{Menu, MenuAct, MenuRow};
    let Some(sound) = sound_of(app, id) else {
        return Task::none();
    };
    let core = &app.client.app;
    let row = |act, label, icon| MenuRow::new(MenuAct::Sound(act), label, icon).key(id.to_owned());
    let mut rows = Vec::new();
    let editable = sound
        .guild
        .as_deref()
        .and_then(|guild| listed_server(app, guild))
        .is_some_and(|server| {
            core.may_in_server(&server, yapfast_core::chat::Permission::ManageExpressions)
        });
    if editable {
        rows.push(row(SoundAct::Edit, tr("Edit Sound"), Icon::Pencil));
    }
    let chosen = core.state.join_sounds.iter().any(|join| join.sound == id);
    if core.discord_nitro() && !chosen && call_server(app).is_some() {
        rows.push(row(
            SoundAct::ServerEntrance,
            tr("Set as Server Entrance Sound"),
            Icon::Volume,
        ));
        rows.push(row(
            SoundAct::GlobalEntrance,
            tr("Set as Global Entrance Sound"),
            Icon::Globe,
        ));
    }
    if sound.guild.is_some() {
        rows.push(row(
            SoundAct::Download,
            tr("Download Sound"),
            Icon::Download,
        ));
    }
    if app.layout.developer_mode {
        rows.push(crate::menus::copy_id(tr("Copy Sound ID"), id));
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu::new(app.pressed.get(), rows));
    iced::widget::operation::focus(crate::app::NOBODY)
}

/// A row of a sound's menu was chosen.
pub fn sound_act(app: &mut App, act: SoundAct, id: String) -> Task<Message> {
    let Some(sound) = sound_of(app, &id).cloned() else {
        return Task::none();
    };
    let action = match act {
        SoundAct::Edit => {
            let server = sound.guild.and_then(|guild| listed_server(app, &guild));
            server.map(|server| Action::OpenServerPage {
                server,
                section: yapfast_core::chat::SettingsSection::Soundboard,
            })
        }
        SoundAct::ServerEntrance => call_server(app).map(|server| Action::SetJoinSound {
            server: Some(server),
            sound: Some(id),
        }),
        SoundAct::GlobalEntrance => Some(Action::SetJoinSound {
            server: None,
            sound: Some(id),
        }),
        SoundAct::Download => {
            let name = crate::image_viewer::suggested_name(&sound.name.replace(['/', '\\'], "-"));
            let name = format!("{name}.mp3");
            return Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_title(tr("Download Sound"))
                        .set_file_name(name)
                        .save_file()
                        .await
                        .map(|file| file.path().to_owned())
                },
                move |path| Message::Call(Event::SaveSound(id.clone(), path)),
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

/// Discord's soundboard in the call: the favourites, the call's
/// server's sounds, others', Discord's own. While deafened, server muted
/// or suppressed, why none plays.
pub(super) fn soundboard<'a>(ctx: crate::ctx::Ctx<'a>) -> Element<'a, Message> {
    let voice = &ctx.state.voice;
    let server_muted = voice
        .participants
        .iter()
        .any(|person| person.local && person.server_muted);
    let note = if voice.deafened {
        Some(tr("Soundboard disabled when deafened"))
    } else if server_muted {
        Some(tr("Soundboard disabled when server muted"))
    } else if voice.speaking_blocked() {
        Some(tr("Soundboard disabled when suppressed"))
    } else {
        None
    };
    let groups = voice.soundboard.as_deref().unwrap_or(&[]);
    sound_board(ctx, tr("Soundboard"), groups, note, true, |sound| {
        Message::Call(Event::Play(sound.id.clone()))
    })
}
