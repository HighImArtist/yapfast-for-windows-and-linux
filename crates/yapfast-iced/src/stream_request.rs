//! The card under a message that asks someone in a voice channel to stream
//! the game they play, as Discord's client shows it: Stream Request, the
//! game, who asked, and for everyone else a button that opens what to
//! share, or says why it can't.

use iced::{
    Alignment, Element, Length, Padding,
    widget::{column, container, row, text},
};
use yapfast_core::{
    application::{StreamAnswer, StreamAsk},
    chat::{ChatMessage, RequestedGame},
    i18n::{self, tr},
};

use crate::{
    app::Message,
    controls::{Kind, action},
    fonts::{BOLD, SEMIBOLD},
    pictures::Icon,
    style::{outlined, rounded},
};

/// The card's height with the room above it, for a row worked out before
/// it's built.
pub const HEIGHT: f32 = 104.0;
const WIDTH: f32 = 432.0;
const ICON: u16 = 48;

/// Ask to Stream's row in someone's menu.
pub fn row_label(ask: Option<&StreamAsk>) -> String {
    match ask {
        Some(ask) => i18n::fill(tr("Ask to Stream {}"), &[&ask.game]),
        None => tr("Ask to Stream").to_owned(),
    }
}

/// The card of the message at `index`.
pub fn view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    message: &'a ChatMessage,
    game: &'a RequestedGame,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let side = f32::from(ICON);
    let icon: Element<'a, Message> = match game
        .icon
        .as_deref()
        .and_then(|url| ctx.picture(url, ICON.into(), ICON.into(), true))
    {
        Some(handle) => crate::widgets::Pic::new(handle, iced::Size::new(side, side))
            .radius(12.0)
            .into(),
        None => container(ctx.look.glyph(Icon::ScreenShare, 24, theme.muted))
            .center(side)
            .style(move |_| rounded(theme.raised, 12))
            .into(),
    };
    let said = if message.own {
        tr("You asked someone to stream").to_owned()
    } else {
        i18n::fill(tr("{} asked you to stream"), &[&message.author])
    };
    let info = column![
        crate::elide::elide(game.name.as_str())
            .size(15)
            .font(SEMIBOLD)
            .color(theme.text),
        text(said).size(13).color(theme.muted),
    ]
    .spacing(3)
    .width(Length::Fill);
    let mut body = row![icon, info].spacing(12).align_y(Alignment::Center);
    if !message.own {
        let state = ctx.state;
        let room = if index >= crate::timeline::ASIDE {
            state.aside.as_ref().map(|aside| aside.room.as_str())
        } else {
            state.selected.as_deref()
        };
        let answer = state.stream_answer(
            room.unwrap_or_default(),
            game,
            message.timestamp,
            ctx.minute,
        );
        let (label, press) = match answer {
            StreamAnswer::Stream => (
                tr("Stream"),
                Some(Message::Call(crate::call::Event::Open(
                    crate::call::Popup::Share,
                ))),
            ),
            StreamAnswer::Refused(why) => (why, None),
        };
        body = body.push(action(theme, label, Kind::Success, press));
    }
    let card = container(
        column![
            text(tr("Stream Request"))
                .size(11)
                .font(BOLD)
                .color(theme.muted),
            body,
        ]
        .spacing(10),
    )
    .padding(14)
    .width(Length::Fill)
    .max_width(WIDTH)
    .style({
        let (ground, line) = (theme.panel, theme.line);
        move |_| outlined(ground, line, 8.0)
    });
    ctx.cover_message(container(card).padding(Padding::ZERO.top(4)))
}
