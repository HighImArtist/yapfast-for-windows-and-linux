//! A settings page built on a form, drawn from the items the core lists
//! for it (`yapfast_core::application::Form`): AutoMod, Community,
//! Onboarding, Server Widget and Custom Invite Link in a server's
//! settings, Invites and Integrations in a channel's. The settings it's in
//! keep which dropdown is open and say what its events become.

use std::hash::{Hash, Hasher};

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, container, row, text},
};
use yapfast_core::application::{Form, FormButton, FormInput, FormItem, FormLook};

use crate::{
    app::Message,
    controls::{Kind, action},
    ctx::Ctx,
    fonts::BOLD,
    form,
    style::rounded,
};

const CONFIRM_DIALOG: f32 = 440.0;

/// What a form's events become in the settings it's in.
#[derive(Clone, Copy)]
pub struct Wires {
    pub input: fn(FormInput) -> Message,
    /// Opens the dropdown of this [`key`], or closes it.
    pub drop: fn(u64) -> Message,
    pub copy: fn(String) -> Message,
    /// Opens the menu of the row this item is, by its place in the form.
    pub menu: fn(usize) -> Message,
}

/// What names an item's dropdown among the open ones.
pub fn key(name: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

/// The first thing a form shows, which changes as it goes from a list to
/// the editor of one of its rows: the page scrolls back up then.
pub fn head(form: Option<&Form>) -> Option<FormItem> {
    form?.items.first().cloned()
}

fn button<'a>(
    cx: Ctx<'a>,
    button: &'a FormButton,
    ready: bool,
    wires: Wires,
) -> Element<'a, Message> {
    let kind = match button.look {
        FormLook::Primary => Kind::Primary,
        FormLook::Plain => Kind::Plain,
        FormLook::Danger => Kind::Danger,
    };
    let message = match &button.copy {
        Some(text) => Some((wires.copy)(text.clone())),
        None => (ready && button.enabled)
            .then(|| (wires.input)(FormInput::Press(button.key.clone()))),
    };
    action(cx.look.theme, button.label.as_str(), kind, message).into()
}

/// The form's page: "Loading..." till Discord sends it, then its items.
pub fn view<'a>(
    cx: Ctx<'a>,
    shown: &'a Form,
    open: Option<u64>,
    wires: Wires,
) -> Element<'a, Message> {
    let look = cx.look;
    let theme = look.theme;
    if !shown.loaded {
        return form::page([match &shown.error {
            Some(error) => form::error(theme, error.as_str()).into(),
            None => form::note(theme, "Loading..."),
        }]);
    }
    let ready = !shown.busy;
    let input = wires.input;
    let mut parts: Vec<Element<'a, Message>> = Vec::with_capacity(shown.items.len() + 1);
    for (place, item) in shown.items.iter().enumerate() {
        parts.push(match item {
            FormItem::Title(words) => form::title(theme, words.as_str()),
            FormItem::Heading(words) => form::heading(theme, words.as_str()),
            FormItem::Note(words) => form::note(theme, words.as_str()),
            FormItem::Rule => form::rule(theme),
            FormItem::Text {
                key: name,
                placeholder,
                value,
                enabled,
            } => form::entry(
                theme,
                iced::widget::Id::from(format!("form-{name}")),
                placeholder,
                value,
            )
            .on_input_maybe(
                (ready && *enabled)
                    .then_some(move |text| input(FormInput::Text(name.clone(), text))),
            )
            .into(),
            FormItem::Switch {
                key: name,
                label,
                description,
                on,
                enabled,
            } => form::switch(
                label.as_str(),
                *on,
                (ready && *enabled).then(|| input(FormInput::Toggle(name.clone()))),
            )
            .description(description.as_str())
            .view(look),
            FormItem::Choice {
                key: name,
                options,
                chosen,
                enabled,
            } => {
                let id = key(name);
                form::dropdown(
                    options.clone(),
                    *chosen,
                    ready && open == Some(id),
                    (wires.drop)(id),
                    move |index| input(FormInput::Choose(name.clone(), index)),
                )
                .enabled(ready && *enabled && !options.is_empty())
                .view(look)
            }
            FormItem::Checks {
                key: name,
                options,
                enabled,
            } => {
                if options.is_empty() {
                    form::note(theme, "Nothing to choose from here.")
                } else {
                    let mut chips = row![].spacing(6);
                    for (at, (label, on)) in options.iter().enumerate() {
                        chips = chips.push(action(
                            theme,
                            label.as_str(),
                            if *on { Kind::Primary } else { Kind::Plain },
                            (ready && *enabled)
                                .then(|| input(FormInput::Check(name.clone(), at))),
                        ));
                    }
                    container(chips.wrap().vertical_spacing(6))
                        .width(Length::Fill)
                        .into()
                }
            }
            FormItem::Buttons(buttons) => form::buttons(
                buttons
                    .iter()
                    .map(|known| button(cx, known, ready, wires)),
            ),
            FormItem::Card {
                title,
                detail,
                buttons,
                menu,
            } => {
                let surface = theme.raised;
                let mut words = column![
                    text(title.as_str())
                        .size(14)
                        .font(BOLD)
                        .color(theme.text)
                        .wrapping(text::Wrapping::WordOrGlyph)
                ]
                .spacing(2)
                .width(Length::Fill);
                if !detail.is_empty() {
                    words = words.push(text(detail.as_str()).size(12).color(theme.muted));
                }
                let card = container(
                    row![
                        words,
                        form::buttons(
                            buttons
                                .iter()
                                .map(|known| button(cx, known, ready, wires))
                        ),
                    ]
                    .spacing(12)
                    .align_y(Alignment::Center),
                )
                .padding([10, 12])
                .width(Length::Fill)
                .style(move |_| rounded(surface, 8));
                if menu.is_empty() || !ready {
                    card.into()
                } else {
                    crate::widgets::RightPress::new(card, move |_| (wires.menu)(place)).into()
                }
            }
        });
    }
    if let Some(error) = &shown.error {
        parts.push(form::error(theme, error.as_str()).into());
    }
    form::page(parts)
}

/// The question the form asks before something that can't be undone.
pub fn dialog<'a>(cx: Ctx<'a>, shown: &'a Form, wires: Wires) -> Option<Element<'a, Message>> {
    let ask = shown.ask.as_ref()?;
    let theme = cx.look.theme;
    let body = column![
        text(ask.title.as_str()).size(20).font(BOLD).color(theme.text),
        text(ask.body.as_str()).size(15).color(theme.secondary),
        row![
            Space::new().width(Length::Fill),
            action(
                theme,
                "Cancel",
                Kind::Ghost,
                Some((wires.input)(FormInput::Cancel)),
            ),
            action(
                theme,
                ask.confirm.as_str(),
                Kind::Danger,
                Some((wires.input)(FormInput::Confirm)),
            ),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .padding(16);
    Some(crate::theme_art::panel_dialog(
        cx,
        body,
        CONFIRM_DIALOG,
        None,
        (wires.input)(FormInput::Cancel),
    ))
}
