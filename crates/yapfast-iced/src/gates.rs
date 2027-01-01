//! What shows in place of a channel this account hasn't agreed to see: that
//! it may hold spoilers or is age-restricted, with Continue and Go Back; and
//! the same asked before joining a voice channel. Which channels those are
//! is the core's (`application/gates.rs`); what was agreed to is kept in
//! `layout.json`.

use iced::{
    Alignment, Element, Length, Task,
    widget::{Space, column, container, row, text},
};
use yapfast_core::{
    application::{Action, Gate, GateKind},
    i18n::tr,
};

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::Ctx,
    fonts::BOLD,
    form,
    pictures::Icon,
    widgets::scroll_view,
};

/// The page's column, the tallest a channel's topic shows, and the
/// question's width.
const PAGE: f32 = 420.0;
const TOPIC: f32 = 120.0;
const ASKS: f32 = 420.0;

/// The page's buttons.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    Continue,
    Back,
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    app.client.dispatch(match event {
        Event::Continue => Action::PassGate,
        Event::Back => Action::LeaveGate,
    });
    let task = app.sync();
    Task::batch([task, crate::composer::refocus(app)])
}

/// Keeps what's agreed to on this device, when it changed.
pub fn keep(app: &mut App) {
    let passed = &app.client.state().gates_passed;
    if app.layout.gates_passed != *passed {
        app.layout.gates_passed = passed.clone();
        crate::layout::store(app.client.root(), "gates_passed", passed.clone());
    }
}

/// Its title and what it asks: before a conversation, or before a call.
fn words(cx: Ctx<'_>, gate: &Gate, joins: bool) -> (String, &'static str) {
    let room = cx.state.rooms.iter().find(|room| room.id == gate.place);
    let title = match gate.kind {
        GateKind::Spoiler => room.map_or(tr("Spoiler Channel"), |room| room.name.as_str()),
        GateKind::AdultServer => tr("Age-Restricted Server"),
        GateKind::AdultChannel | GateKind::TooYoung => tr("Age-Restricted Channel"),
    };
    let asks = match gate.kind {
        GateKind::Spoiler if joins => {
            tr("This channel may contain spoilers. Do you wish to join this voice channel?")
        }
        GateKind::Spoiler => tr(
            "This channel may contain spoilers. Do you wish to see the contents of this channel?",
        ),
        GateKind::AdultChannel => tr(
            "This channel contains adult content marked as age-restricted. Do you wish to proceed?",
        ),
        GateKind::AdultServer => tr(
            "This server contains sensitive content marked as age-restricted. Do you wish to proceed?",
        ),
        GateKind::TooYoung => tr(
            "You need to be 18 or older to see age-restricted channels. If Discord hasn't confirmed your age yet, do that in Discord's own app.",
        ),
    };
    (title.to_owned(), asks)
}

/// The page in place of the conversation on screen, if it's behind a gate.
pub fn view<'a>(cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let gate = cx.app.shown_gate()?;
    let theme = cx.look.theme;
    let (title, asks) = words(cx, &gate, false);
    let room = cx.state.rooms.iter().find(|room| room.id == gate.place);
    let icon = match (gate.kind, room) {
        (GateKind::Spoiler, Some(room)) => crate::sidebar::room_icon(room),
        _ => Icon::TriangleAlert,
    };
    let mut page = column![
        row![
            cx.look.glyph(icon, 24, theme.text),
            text(title)
                .size(20)
                .font(BOLD)
                .color(theme.text)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .align_x(Alignment::Center);
    let topic = cx.app.channel_topic(&gate.place);
    if let Some(topic) = topic.filter(|_| gate.kind == GateKind::Spoiler) {
        page = page.push(
            container(scroll_view(
                container(
                    text(topic)
                        .size(14)
                        .color(theme.muted)
                        .center()
                        .wrapping(text::Wrapping::WordOrGlyph),
                )
                .center_x(Length::Fill),
            ))
            .max_height(TOPIC),
        );
    }
    page = page.push(text(asks).size(15).color(theme.secondary).center());
    let press = Message::Gate;
    page = page.push(buttons(
        cx,
        &gate,
        press(Event::Back),
        press(Event::Continue),
    ));
    Some(
        scroll_view(
            container(container(page).max_width(PAGE))
                .padding(24)
                .center_x(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(crate::style::scrollbar(theme))
        .into(),
    )
}

fn buttons<'a>(cx: Ctx<'a>, gate: &Gate, back: Message, on: Message) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let press = |label, kind, message| action(theme, label, kind, Some(message));
    let mut row = row![press(tr("Go Back"), Kind::Plain, back)].spacing(10);
    if gate.kind != GateKind::TooYoung {
        row = row.push(press(tr("Continue"), Kind::Primary, on));
    }
    row.wrap().vertical_spacing(8).into()
}

/// What joining a voice channel behind a gate asks first.
pub fn call_view<'a>(cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let room = cx.state.gated_call.as_deref()?;
    let gate = cx.app.gate(room)?;
    let (title, asks) = words(cx, &gate, true);
    let answer = |agreed| Message::ServerDialog(crate::server_dialogs::Event::GatedCall(agreed));
    let close = || answer(false);
    let body = vec![
        cx.look.dialog_head(title, close()),
        form::note(cx.look.theme, asks),
        row![
            Space::new().width(Length::Fill),
            buttons(cx, &gate, answer(false), answer(true)),
        ]
        .into(),
    ];
    Some(crate::theme_art::framed_dialog(cx, body, ASKS, close()))
}
