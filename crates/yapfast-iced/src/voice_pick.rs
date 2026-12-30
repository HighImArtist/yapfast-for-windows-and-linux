//! Select Channel: which voice channel the keybind Switch To Voice Channel
//! joins, as Discord's dialog chooses it. A search over a list the arrows
//! move through; Enter or a click takes one, Escape or a click outside
//! leaves it as it was. What it lists is the core's
//! (`AppState::voice_places`).

use crate::widgets::scroll_view;
use iced::{
    Alignment, Element, Length, Task,
    keyboard::key::Named,
    widget::{button, column, container, operation, row, scrollable, text},
};
use yapfast_core::{chat::ChatRoom, i18n::tr, keybinds::Binding};

use crate::{
    app::Message,
    controls::{Kind, action, lights},
    ctx::{Ctx, Cx, Focus, Pref, Request},
    dialog::dialog,
    fonts::{BOLD, MEDIUM},
    form,
    style::scrollbar,
};

/// The search, for focus, and the list, to keep the lit row in view.
pub(crate) const SEARCH: &str = "voice-pick-search";
const LIST: &str = "voice-pick-list";
const WIDTH: f32 = 440.0;
const ROW: f32 = 36.0;
const HEIGHT: f32 = 288.0;

/// The dialog, for the keybind with this id.
#[derive(Default)]
pub struct VoicePick {
    binding: u32,
    query: String,
    /// The row Enter takes, and how far down the list is.
    at: usize,
    offset: f32,
}

#[derive(Clone, Debug)]
pub enum Event {
    Open(u32),
    Search(String),
    /// Up or Down: the row Enter takes.
    Step(i32),
    Scrolled(f32),
    /// Enter: the lit row, or none where nothing was found.
    Take,
    Choose(Option<String>),
    Close,
}

fn message(event: Event) -> Message {
    Message::ServerDialog(crate::server_dialogs::Event::VoicePick(event))
}

/// What a key does while it's open.
pub fn key(named: Named) -> Option<Event> {
    match named {
        Named::Escape => Some(Event::Close),
        Named::ArrowDown => Some(Event::Step(1)),
        Named::ArrowUp => Some(Event::Step(-1)),
        Named::Enter => Some(Event::Take),
        _ => None,
    }
}

pub fn update(open: &mut Option<VoicePick>, event: Event, cx: &mut Cx<'_>) -> Task<Message> {
    if let Event::Open(binding) = event {
        *open = Some(VoicePick {
            binding,
            ..Default::default()
        });
        return operation::focus(SEARCH);
    }
    let Some(pick) = open else {
        return Task::none();
    };
    match event {
        Event::Open(_) => {}
        Event::Search(query) => {
            pick.query = query;
            pick.at = 0;
        }
        Event::Step(by) => {
            let count = cx.state().voice_places(&pick.query).len();
            if count > 0 {
                let at = pick.at.min(count - 1) as i32 + by;
                pick.at = at.rem_euclid(count as i32) as usize;
            }
            return pick.keep_in_view();
        }
        Event::Scrolled(offset) => pick.offset = offset,
        Event::Take => {
            let places = cx.state().voice_places(&pick.query);
            let taken = places.get(pick.at.min(places.len().saturating_sub(1)));
            let taken = taken.map(|room| room.id.clone());
            return update(open, Event::Choose(taken), cx);
        }
        Event::Choose(room) => {
            let mut bindings = cx.layout.keybinds.iter_mut();
            if let Some(binding) = bindings.find(|binding| binding.id == pick.binding) {
                binding.channel = room;
                cx.keep("keybinds", &cx.layout.keybinds);
                cx.request(Request::Changed(Pref::Keybinds));
            }
            return update(open, Event::Close, cx);
        }
        Event::Close => {
            *open = None;
            cx.request(Request::Focus(Focus::Default));
        }
    }
    Task::none()
}

impl VoicePick {
    fn keep_in_view(&mut self) -> Task<Message> {
        let top = self.at as f32 * ROW;
        let offset = if top < self.offset {
            top
        } else if top + ROW > self.offset + HEIGHT {
            top + ROW - HEIGHT
        } else {
            return Task::none();
        };
        self.offset = offset;
        operation::scroll_to(
            LIST,
            scrollable::AbsoluteOffset {
                x: None,
                y: Some(offset),
            },
        )
    }
}

/// A voice channel with its category and server, as Discord's rows name it.
fn place<'a>(cx: Ctx<'a>, room: &'a ChatRoom) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let servers = cx.state.servers.iter();
    let server = servers
        .filter(|server| server.channels.contains(&room.id))
        .map(|server| server.name.as_str())
        .next()
        .unwrap_or_default();
    let quiet = |words: &'a str| {
        text(words)
            .size(13)
            .color(theme.muted)
            .wrapping(text::Wrapping::None)
    };
    row![
        cx.look
            .glyph(crate::sidebar::room_icon(room), 18, theme.faint),
        text(room.name.as_str())
            .size(15)
            .font(MEDIUM)
            .color(theme.text)
            .wrapping(text::Wrapping::None),
        container(quiet(room.category.as_str()))
            .width(Length::Fill)
            .clip(true),
        cx.cover_server(true, quiet(server)),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// Under the keybind on the Keybinds page: the channel chosen, and the
/// button to choose one.
pub fn chosen<'a>(cx: Ctx<'a>, binding: &'a Binding) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let room = binding.channel.as_ref().and_then(|channel| {
        let mut rooms = cx.state.rooms.iter();
        rooms.find(|room| room.id == *channel)
    });
    let shown = match room {
        Some(room) => place(cx, room),
        None => text(tr("No voice channel selected"))
            .size(15)
            .font(MEDIUM)
            .color(theme.muted)
            .into(),
    };
    column![
        text(tr("Select the voice channel to join or switch to"))
            .size(14)
            .font(MEDIUM)
            .color(theme.text),
        row![
            container(shown).width(Length::Fill).clip(true),
            action(
                theme,
                tr("Select Channel"),
                Kind::Primary,
                Some(message(Event::Open(binding.id))),
            ),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    ]
    .spacing(6)
    .into()
}

pub fn view<'a>(pick: &'a VoicePick, cx: Ctx<'a>) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let places = cx.state.voice_places(&pick.query);
    let lit = pick.at.min(places.len().saturating_sub(1));
    let search = form::field(theme, SEARCH, tr("Search for a voice channel"), &pick.query)
        .on_input(|query| message(Event::Search(query)))
        .on_submit(message(Event::Take));
    let mut list = column![];
    for (index, room) in places.iter().enumerate() {
        let (active, hover) = (theme.active, theme.hover);
        list = list.push(
            button(
                container(place(cx, room))
                    .height(Length::Fill)
                    .align_y(Alignment::Center),
            )
            .padding([0, 8])
            .height(ROW)
            .width(Length::Fill)
            .on_press(message(Event::Choose(Some(room.id.clone()))))
            .style(move |_, status| button::Style {
                background: if index == lit {
                    Some(active.into())
                } else {
                    lights(status).then(|| hover.into())
                },
                border: crate::style::round(6),
                ..Default::default()
            }),
        );
    }
    if places.is_empty() {
        list = list.push(
            container(
                text(tr("No voice channels found, perhaps try another search"))
                    .size(14)
                    .color(theme.muted),
            )
            .padding(8),
        );
    }
    let body = column![
        column![
            text(tr("Select Channel"))
                .size(18)
                .font(BOLD)
                .color(theme.text),
            text(tr("Select the voice channel to join or switch to"))
                .size(14)
                .color(theme.secondary),
        ]
        .spacing(2),
        search,
        scroll_view(list)
            .id(LIST)
            .on_scroll(|viewport| message(Event::Scrolled(viewport.absolute_offset().y)))
            .height(HEIGHT)
            .style(scrollbar(theme)),
    ]
    .spacing(12)
    .padding(20);
    dialog(theme, body.into(), WIDTH, message(Event::Close))
}
