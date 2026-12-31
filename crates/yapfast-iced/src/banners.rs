//! The lines across the top of the conversation: the preview's note that
//! its data is sample data, and what the core says needs saying
//! (`AppState::notice`), until dismissed.

use iced::{
    Alignment, Element, Length,
    widget::{container, row, text},
};
use yapfast_core::application::Action;

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    fonts::MEDIUM,
    pictures::Icon,
};
use yapfast_core::i18n::tr;

pub fn dismiss_notice(app: &mut App) -> iced::Task<Message> {
    app.client.dispatch(Action::DismissNotice);
    app.sync()
}

/// The preview's note, that the GPU failed to start, Matrix's verification
/// and the core's notice, stacked over the conversation or the call.
pub fn view<'a>(ctx: crate::ctx::Ctx<'a>) -> impl Iterator<Item = Element<'a, Message>> {
    [
        preview_banner(ctx),
        gpu_banner(ctx),
        discord_stopped(ctx),
        crate::signin::verify_banner(ctx),
        crate::onboarding::banner(ctx),
        notice_banner(ctx),
    ]
    .into_iter()
    .flatten()
    .chain(plugin_strips(ctx))
    // Whole pixels tall, so what's under them (a call's tiles) stays on
    // the pixel grid.
    .map(|banner| crate::widgets::Whole::new(banner).into())
    .chain(updates(ctx))
}

/// What plugins say over the conversation (their notices and toasts) and
/// Yapfast's warning about a plugin and Discord's limits, as the strips
/// Yapfast's own notices are.
#[cfg(feature = "plugins")]
fn plugin_strips<'a>(ctx: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    crate::plugin_slots::strips(ctx)
}

#[cfg(not(feature = "plugins"))]
fn plugin_strips<'a>(_: crate::ctx::Ctx<'a>) -> Vec<Element<'a, Message>> {
    Vec::new()
}

/// That the GPU failed to start, so Yapfast draws on the CPU, until
/// dismissed.
pub fn gpu_banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    ctx.gpu_notice.then(|| {
        banner(
            ctx,
            tr(crate::graphics::NOTICE),
            Message::Shell(crate::shell::Event::DismissGpuNotice),
        )
    })
}

/// What to say of updates, on the screens without a conversation too: the
/// friends list and signing in.
pub fn updates<'a>(ctx: crate::ctx::Ctx<'a>) -> impl Iterator<Item = Element<'a, Message>> {
    [update_banner(ctx), updated_banner(ctx)]
        .into_iter()
        .flatten()
        .map(|banner| crate::widgets::Whole::new(banner).into())
}

/// That a downloaded update waits for a restart, outside calls.
fn update_banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let ready = crate::desktop::desktop()
        .updates()
        .is_some_and(|updates| updates.ready());
    if !ready || ctx.update_later || ctx.state.voice.active() {
        return None;
    }
    Some(update_strip(
        ctx,
        true,
        tr("An update is ready.").to_owned(),
        [
            (
                tr("Restart to update"),
                Kind::Primary,
                Message::Updates(crate::updates::Event::Restart),
            ),
            (
                tr("Later"),
                Kind::Ghost,
                Message::Updates(crate::updates::Event::Later),
            ),
        ],
    ))
}

/// Once after an update: which version this is, and what it brought.
fn updated_banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let version = ctx.updated_to?;
    Some(update_strip(
        ctx,
        false,
        yapfast_core::i18n::fill(tr("Updated to {}."), &[&version]),
        [
            (
                tr("What's new"),
                Kind::Plain,
                Message::WhatsNew(crate::whats_new::Event::Open),
            ),
            (
                tr("Dismiss"),
                Kind::Ghost,
                Message::Updates(crate::updates::Event::Seen),
            ),
        ],
    ))
}

/// A strip about updates, its buttons under the words where a narrow chat
/// has no room for them beside.
fn update_strip<'a>(
    ctx: crate::ctx::Ctx<'a>,
    icon: bool,
    words: String,
    buttons: [(&'static str, Kind, Message); 2],
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    iced::widget::responsive(move |size| {
        let lead = icon.then(|| ctx.look.glyph(Icon::Download, LEAD, theme.accent).into());
        let words = text(words.clone())
            .size(15)
            .font(MEDIUM)
            .color(theme.text)
            .width(Length::Fill);
        let buttons = buttons
            .clone()
            .map(|(label, kind, press)| action(theme, label, kind, Some(press)).small().into());
        if size.width >= BESIDE {
            strip(ctx, lead, words.into(), buttons)
        } else {
            let below = iced::widget::Row::with_children(buttons).spacing(SPACING);
            stack(ctx, lead, words.into(), Some(below.into()), [])
        }
    })
    .height(Length::Shrink)
    .into()
}

/// A stopped connection needs attention even on Friends or before the
/// first channel loads, when there is no composer to explain the problem.
pub fn discord_stopped<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let stopped = ctx.state.discord_stopped.as_ref()?;
    if ctx
        .state
        .selected_room()
        .is_some_and(|room| room.network != yapfast_core::network::Network::Discord)
    {
        return None;
    }
    let theme = ctx.look.theme;
    let relink = stopped.relink.then(|| {
        action(
            theme,
            tr("Link again"),
            Kind::Primary,
            Some(Message::Accounts(crate::accounts::Event::Relink)),
        )
        .small()
        .into()
    });
    Some(strip(
        ctx,
        Some(
            ctx.look
                .glyph(Icon::TriangleAlert, LEAD, theme.accent)
                .into(),
        ),
        text(&stopped.reason)
            .size(15)
            .color(theme.text)
            .width(Length::Fill)
            .into(),
        relink,
    ))
}

/// The core's notice, while there's one.
pub fn notice_banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    let notice = ctx.state.notice.as_deref()?;
    Some(banner(ctx, notice, Message::DismissNotice))
}

/// The preview's note, which stays.
pub fn preview_banner<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Element<'a, Message>> {
    if !ctx.state.preview {
        return None;
    }
    let theme = ctx.look.theme;
    let raised = banner_ground(ctx);
    let note = container(
        row![
            ctx.look.glyph(Icon::TriangleAlert, 16, theme.accent),
            text(tr(
                "Local preview: sample data. Nothing leaves this computer."
            ))
            .size(14)
            .font(MEDIUM)
            .color(theme.secondary)
            .width(Length::Fill),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([7, 16])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(raised),
        ..Default::default()
    });
    Some(note.into())
}

/// A notice with its Dismiss button (`dismissed`).
pub fn banner<'a>(
    ctx: crate::ctx::Ctx<'a>,
    words: &'a str,
    dismissed: Message,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    strip(
        ctx,
        Some(
            ctx.look
                .glyph(Icon::TriangleAlert, LEAD, theme.accent)
                .into(),
        ),
        text(words)
            .size(15)
            .color(theme.text)
            .width(Length::Fill)
            .into(),
        [action(theme, tr("Dismiss"), Kind::Ghost, Some(dismissed))
            .small()
            .into()],
    )
}

/// How large a strip's leading icon is.
pub const LEAD: u32 = 18;

/// A line across the top of the conversation, as every notice there is
/// drawn: its icon (`lead`, none when the body starts with a picture of its
/// own), what it says taking the room there is, and its buttons at the end
/// (Dismiss last), on the raised ground, no frame. A plugin's toasts and
/// notices are drawn with it too, so they read as Yapfast's own notices do.
pub fn strip<'a>(
    ctx: crate::ctx::Ctx<'a>,
    lead: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
    ends: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    stack(ctx, lead, body, None, ends)
}

/// [`strip`] over several lines: `body` is the first, with the icon before
/// it and the buttons at its end, and `below` the lines after it, under the
/// first line's words, so the buttons answer the first line and not the
/// middle of the stack.
pub fn stack<'a>(
    ctx: crate::ctx::Ctx<'a>,
    lead: Option<Element<'a, Message>>,
    body: Element<'a, Message>,
    below: Option<Element<'a, Message>>,
    ends: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    let raised = banner_ground(ctx);
    let indent = if lead.is_some() {
        LEAD as f32 + SPACING
    } else {
        0.0
    };
    let mut line = row![].spacing(SPACING).align_y(Alignment::Center);
    if let Some(lead) = lead {
        line = line.push(lead);
    }
    line = line.push(container(body).width(Length::Fill));
    for end in ends {
        line = line.push(end);
    }
    let lines: Element<'a, Message> = match below {
        Some(below) => iced::widget::column![
            line,
            container(below).padding(iced::Padding {
                left: indent,
                right: 8.0,
                ..iced::Padding::ZERO
            }),
        ]
        .spacing(4)
        .into(),
        None => line.into(),
    };
    container(lines)
        .padding(iced::Padding {
            top: 6.0,
            bottom: 6.0,
            left: 16.0,
            right: 8.0,
        })
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(raised),
            ..Default::default()
        })
        .into()
}

/// How wide a strip about updates is for its buttons to stand beside the words.
const BESIDE: f32 = 440.0;

/// How far apart a strip's icon, words and buttons are.
const SPACING: f32 = 12.0;

/// A banner's ground: the raised paint, a theme's gradient included, as
/// Slint's `Banner` (`Theme.raised-fill`).
fn banner_ground(ctx: crate::ctx::Ctx<'_>) -> iced::Background {
    ctx.look.theme.surface_paint("raised")
}
