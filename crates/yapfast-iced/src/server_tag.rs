//! Server Tag, from the menu under a server's name: the tag the server
//! offers, worn beside this account's name everywhere with Adopt Tag, or
//! chosen with the rest of its profile in Settings. What it does is the
//! core's (`application::adopt_tag`).

use iced::{
    Alignment, Element, Length,
    widget::{column, container, row, tooltip},
};
use yapfast_core::{application::AdoptTag, i18n::tr};

use crate::{
    app::Message,
    controls::{Kind, action, tip},
    ctx::Ctx,
    elide::elide,
    fonts::SEMIBOLD,
    form,
    looks::Chip,
    server_dialogs::Event,
    style::rounded,
    widgets::Pic,
};

const WIDTH: f32 = 440.0;
const ICON: f32 = 32.0;

/// The window; `worn` when this account wears the tag already.
pub fn view<'a>(cx: Ctx<'a>, open: &'a AdoptTag, worn: bool) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let say = Message::ServerDialog;
    let server = cx
        .state
        .servers
        .iter()
        .find(|server| server.id == open.server);
    let mut line = row![].spacing(12).align_y(Alignment::Center);
    if let Some(server) = server {
        let side = ICON as u32;
        if let Some(icon) = server
            .icon
            .as_deref()
            .and_then(|url| cx.picture(url, side, side, true))
        {
            line = line.push(Pic::square(icon, ICON).radius(8.0));
        }
        line = line.push(
            container(
                elide(server.name.as_str())
                    .size(16)
                    .font(SEMIBOLD)
                    .color(theme.text),
            )
            .width(Length::Fill),
        );
        if let Some(tag) = &server.tag {
            let chip = Chip {
                size: 14.0,
                font: SEMIBOLD,
                height: 24.0,
                pad: 8.0,
                radius: 4.0,
                fill: theme.raised,
                ink: theme.text,
            };
            line = line.push(cx.tag_chip(&tag.text, tag.badge.as_deref(), chip, 1.0));
        }
    }
    let ready = !worn && !open.saving && cx.state.discord_online;
    let adopt = action(
        theme,
        tr("Adopt Tag"),
        Kind::Primary,
        ready.then(|| say(Event::AdoptTag)),
    )
    .wide(38.0);
    let adopt: Element<'a, Message> = if worn {
        let why = tip(theme, tr("You've already adopted this server's tag"));
        tooltip(adopt, why, tooltip::Position::Top).into()
    } else {
        adopt.into()
    };
    let sunken = theme.sunken;
    let mut body = vec![
        cx.look
            .dialog_head(tr("Adopt this server's tag"), say(Event::CloseTag)),
        form::note(
            theme,
            tr("Represent your favorite server, everywhere you go on Discord."),
        ),
        container(line)
            .padding(16)
            .width(Length::Fill)
            .style(move |_| rounded(sunken, 8))
            .into(),
    ];
    if let Some(error) = &open.error {
        body.push(form::note_in(error.as_str(), theme.danger));
    }
    body.push(
        column![
            adopt,
            action(
                theme,
                tr("Edit Profile"),
                Kind::Plain,
                Some(say(Event::EditTag)),
            )
            .wide(38.0),
        ]
        .spacing(8)
        .into(),
    );
    crate::theme_art::framed_dialog(cx, body, WIDTH, say(Event::CloseTag))
}
