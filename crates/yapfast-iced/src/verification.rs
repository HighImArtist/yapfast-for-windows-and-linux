//! View Verification Code: the digits this account and someone else in an
//! end-to-end encrypted call compare, in Discord's words. What it's made of
//! is in the core (`application::verification`).

use iced::{
    Alignment, Element, Length,
    widget::{Column, Space, column, container, row, text},
};
use yapfast_core::{application::Verification, i18n, i18n::tr};

use crate::{
    app::Message,
    controls::{Kind, action},
    ctx::Ctx,
    dialog::buttons,
    fonts::SEMIBOLD,
    form,
    server_dialogs::Event,
    style::rounded,
};

const WIDTH: f32 = 440.0;
/// The digits come in groups of five, three groups across.
const GROUP: usize = 5;
const ACROSS: usize = 3;

/// The code's digits in groups.
fn groups(code: &str) -> Vec<String> {
    let digits: Vec<char> = code.chars().collect();
    digits
        .chunks(GROUP)
        .map(|group| group.iter().collect())
        .collect()
}

/// The groups, three across.
fn grid<'a>(cx: Ctx<'a>, code: &[String]) -> Column<'a, Message> {
    let mut digits = column![].spacing(8).width(Length::Fill);
    for line in code.chunks(ACROSS) {
        let mut across = row![].width(Length::Fill);
        for group in line {
            across = across.push(
                text(group.clone())
                    .size(18)
                    .font(iced::Font::MONOSPACE)
                    .color(cx.look.theme.text)
                    .width(Length::FillPortion(1))
                    .align_x(Alignment::Center),
            );
        }
        digits = digits.push(across);
    }
    digits
}

/// View Stream Privacy Code: the digits everyone in `user`'s stream sees,
/// read from the call as it draws, so they follow who comes and goes.
pub fn stream_view<'a>(cx: Ctx<'a>, user: &str) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let close = || Message::ServerDialog(Event::CloseStreamCode);
    let code = cx.state.stream_code(user).map(|code| groups(&code));
    let mut head = row![
        text(tr("Privacy Code"))
            .size(14)
            .font(SEMIBOLD)
            .color(theme.text),
        Space::new().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let digits = match &code {
        Some(code) => {
            let copied = Message::ServerDialog(Event::CopyCode(code.join(" ")));
            head = head.push(action(theme, tr("Copy"), Kind::Plain, Some(copied)).small());
            grid(cx, code)
        }
        None => column![form::note(theme, tr("Loading..."))],
    };
    let sunken = theme.sunken;
    let body = vec![
        cx.look.dialog_head(tr("Stream Privacy Code"), close()),
        form::note(
            theme,
            tr(
                "Compare the numbers below with your friends. If they match, this stream is end-to-end encrypted.",
            ),
        ),
        container(column![head, digits].spacing(12))
            .padding(16)
            .width(Length::Fill)
            .style(move |_| rounded(sunken, 8))
            .into(),
        form::note(
            theme,
            tr("A new code is generated when people join or leave this stream."),
        ),
    ];
    crate::theme_art::framed_dialog(cx, body, WIDTH, close())
}

pub fn view<'a>(cx: Ctx<'a>, open: &'a Verification) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let say = Message::ServerDialog;
    let code = open.code.as_deref().map(groups);
    let (badge, ink) = if open.verified {
        (tr("Verified"), theme.live)
    } else {
        (tr("New"), theme.danger)
    };
    let mut head = row![
        text(tr("Verification Code"))
            .size(14)
            .font(SEMIBOLD)
            .color(theme.text),
        Space::new().width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut digits = column![].spacing(8).width(Length::Fill);
    match &code {
        Some(code) => {
            head = head
                .push(text(badge).size(12).font(SEMIBOLD).color(ink))
                .push(
                    action(
                        theme,
                        tr("Copy"),
                        Kind::Plain,
                        Some(say(Event::CopyCode(code.join(" ")))),
                    )
                    .small(),
                );
            digits = grid(cx, code);
        }
        None => digits = digits.push(form::note(theme, tr("Loading..."))),
    }
    let sunken = theme.sunken;
    let body = vec![
        cx.look
            .dialog_head(tr("Verification Code"), say(Event::CloseVerification)),
        form::note(
            theme,
            i18n::fill(
                tr("Compare the numbers below with {}. If they match, mark them as verified."),
                &[&open.name],
            ),
        ),
        container(column![head, digits].spacing(12))
            .padding(16)
            .width(Length::Fill)
            .style(move |_| rounded(sunken, 8))
            .into(),
        form::note(
            theme,
            tr("A new code is generated when either of you join a call or change devices."),
        ),
        buttons([
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                Some(say(Event::CloseVerification)),
            )
            .into(),
            action(
                theme,
                if open.verified {
                    tr("Clear Verification")
                } else {
                    tr("Mark as Verified")
                },
                Kind::Primary,
                code.is_some()
                    .then(|| say(Event::MarkVerified(!open.verified))),
            )
            .into(),
        ]),
    ];
    crate::theme_art::framed_dialog(cx, body, WIDTH, say(Event::CloseVerification))
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_digits_come_in_fives() {
        let code = "123456789012345678901234567890123456789012345";
        let groups = super::groups(code);
        assert_eq!(groups.len(), 9);
        assert!(groups.iter().all(|group| group.len() == 5));
        assert_eq!(groups.concat(), code);
    }
}
