//! Suggestions over the field being written in: the people, roles or
//! channels an `@` or `#` word may mention (the core's
//! `mention_suggestions`), or the emoji a `:name` word may be
//! (`yapfast_core::emoji::suggestions`). Up and Down light one, Tab, Enter
//! or a click takes it, Escape closes them until the word is left. They
//! follow the field typed in last: the composer or a message's edit.

use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{Space, button, column, container, operation, row, scrollable::AbsoluteOffset, text},
};
use std::sync::Arc;

use yapfast_core::{
    application::{Action, AppState},
    chat::{ChatMember, ChatMessage},
    emoji::{self, Found},
    i18n::{self, tr},
    mention,
};

use crate::{
    app::{App, Message},
    client::Client,
    composer::{Event, Writing},
    controls::lit_style,
    fonts::{BOLD, SEMIBOLD},
    pictures::Icon,
    style::{faded, hex},
    widgets::Pic,
};

/// The most emoji a `:name` suggests.
const EMOJI_SUGGESTIONS: usize = 10;
/// A suggestion's row, and its heading's.
const ROW: f32 = 36.0;
const HEADING: f32 = 24.0;
/// A suggested emoji's picture, in its slot.
const EMOJI: u32 = 20;
/// The most of the mentions' list in view, its last row cut to show that it
/// goes on.
const MENTIONS_SHOWN: f32 = 2.0 * HEADING + 9.5 * ROW;
/// The scrollable of the commands' or the mentions' list, which the arrows
/// move to keep the lit row in view.
pub const LIST: &str = "suggestions";

/// What the suggestions are for, and which is lit.
#[derive(Default)]
pub struct Suggest {
    /// The field typed in last.
    pub field: Writing,
    /// Where the `@` or `#` word starts, and the one whose suggestions
    /// Escape closed.
    mention_at: Option<usize>,
    mention_dismissed: Option<usize>,
    /// The `:name` word: where its colon is, and the name; the one Escape
    /// closed; the emoji it suggests.
    emoji_word: Option<(usize, String)>,
    emoji_dismissed: Option<usize>,
    pub emoji: Vec<Found>,
    /// Each one's picture's address, for a custom emoji.
    emoji_pictures: Vec<Option<String>>,
    /// What a plugin's own suggestion writes, and its line; none for an
    /// emoji.
    emoji_inserts: Vec<Option<(String, String)>>,
    /// The core's mention suggestions for the `@` or `#` word, and what
    /// they were worked out from: every member and author, so once per
    /// change, not per view.
    mentions: Vec<mention::Candidate>,
    mentions_for: Option<MentionsFrom>,
    /// The suggestion lit.
    index: usize,
    /// How far the commands' or the mentions' list is scrolled, for the
    /// rows to build.
    pub offset: f32,
}

/// What the core's mention suggestions come from: the word, the room,
/// its members and those found by name, its authors, its roles and
/// groups. The lists are held, so one let go can't be mistaken for a new
/// one made where it was.
struct MentionsFrom {
    query: Option<(char, String)>,
    selected: Option<String>,
    members: Option<Arc<Vec<ChatMember>>>,
    messages: Arc<Vec<Arc<ChatMessage>>>,
    found: u64,
}

impl MentionsFrom {
    fn of(state: &AppState) -> Self {
        use std::hash::{Hash, Hasher};
        let mut found = std::hash::DefaultHasher::new();
        for member in &state.found_members {
            (&member.id, &member.name, &member.avatar).hash(&mut found);
        }
        for group in &state.mention_groups {
            (&group.name, &group.mention).hash(&mut found);
        }
        Self {
            query: state.mention_query.clone(),
            selected: state.selected.clone(),
            members: state
                .members
                .as_ref()
                .and_then(|members| members.as_ref().ok())
                .cloned(),
            messages: state.messages.clone(),
            found: found.finish(),
        }
    }

    fn same(&self, other: &Self) -> bool {
        self.query == other.query
            && self.selected == other.selected
            && self.found == other.found
            && Arc::ptr_eq(&self.messages, &other.messages)
            && match (&self.members, &other.members) {
                (Some(this), Some(that)) => Arc::ptr_eq(this, that),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Suggest {
    /// The light moves `step` rows among `count`, going round both ways.
    pub fn step(&mut self, step: i32, count: usize) {
        if count == 0 {
            return;
        }
        let count = count as i64;
        self.index = (self.lit(count as usize) as i64 + step as i64).rem_euclid(count) as usize;
    }

    pub fn set_index(&mut self, index: usize) {
        self.index = index;
    }

    /// Sending or switching rooms closes them all.
    pub fn clear(&mut self, client: &mut Client) {
        self.mention_at = None;
        self.mentions.clear();
        self.mentions_for = None;
        self.emoji_word = None;
        self.emoji.clear();
        self.emoji_pictures.clear();
        self.offset = 0.0;
        if client.state().mention_query.is_some() {
            client.dispatch(Action::MentionQuery(None));
        }
    }

    /// The lit one of `count`, the arrows going round.
    pub fn lit(&self, count: usize) -> usize {
        if count == 0 { 0 } else { self.index % count }
    }
}

/// One list's rows: an app's commands or an option's values, mentions, or
/// emoji.
enum Shown<'a> {
    Commands(Vec<yapfast_core::application::CommandRow>, String),
    Mentions(&'a [mention::Candidate]),
    /// Nobody known fits, and Discord is looking for more people.
    Finding,
    Emoji,
}

/// How many suggestions show, for the arrows to go round.
pub fn suggestion_count(app: &App) -> usize {
    match shown_suggestions(app.ctx()) {
        Some(Shown::Commands(rows, _)) => rows.len(),
        Some(Shown::Mentions(found)) => found.len(),
        Some(Shown::Emoji) => app.composer.suggest.emoji.len(),
        Some(Shown::Finding) | None => 0,
    }
}

/// The caret moved in `which`: the `@`, `#` or `:name` word at it is
/// found, unless Escape closed its suggestions.
pub fn caret_moved(app: &mut App, which: Writing, text: &str, caret: usize) {
    let suggest = &mut app.composer.suggest;
    if suggest.field != which {
        suggest.field = which;
        suggest.mention_dismissed = None;
        suggest.emoji_dismissed = None;
    }
    let word = emoji::query(text, caret);
    if word.is_none() {
        suggest.emoji_dismissed = None;
    }
    let word = word
        .filter(|(at, _)| suggest.emoji_dismissed != Some(*at))
        .map(|(at, name)| (at, name.to_owned()));
    if suggest.emoji_word != word {
        suggest.index = 0;
        suggest.emoji.clear();
        suggest.emoji_pictures.clear();
        suggest.emoji_inserts.clear();
        if let Some((_, name)) = &word {
            #[cfg_attr(
                not(feature = "plugins"),
                allow(unused_mut, reason = "only a plugin narrows the sets")
            )]
            let mut sets = app.client.app.chat_usable_emoji();
            #[cfg(feature = "plugins")]
            crate::plugin_slots::filter_emoji(app.client.state(), &mut sets, true);
            suggest.emoji =
                emoji::suggestions(name, &sets, crate::picker::drawn, EMOJI_SUGGESTIONS);
            suggest.emoji_pictures = suggest
                .emoji
                .iter()
                .map(|found| {
                    let (_, id) = found.key.split_once(':')?;
                    sets.iter()
                        .flat_map(|set| &set.emoji)
                        .find(|emoji| emoji.id == id)
                        .map(|emoji| emoji.picture.clone())
                })
                .collect();
            #[cfg(feature = "plugins")]
            {
                suggest.emoji_inserts = crate::plugin_slots::plugin_suggestions(
                    app.client.state(),
                    name,
                    &mut suggest.emoji,
                    &mut suggest.emoji_pictures,
                );
            }
        }
        suggest.emoji_word = word;
    }
    // An app command's option offers its own people, roles and
    // channels.
    let commanding = which == Writing::Draft && app.client.state().command_draft().is_some();
    let found = mention::query(text, caret, |words| app.client.app.mention_goes_on(words))
        .filter(|_| !commanding);
    if found.is_none() {
        suggest.mention_dismissed = None;
    }
    let found = found.filter(|(at, ..)| suggest.mention_dismissed != Some(*at));
    suggest.mention_at = found.map(|(at, ..)| at);
    let query = found.map(|(_, sigil, query)| (sigil, query.to_owned()));
    if app.client.state().mention_query != query {
        app.composer.suggest.index = 0;
        app.composer.suggest.offset = 0.0;
        app.client.dispatch(Action::MentionQuery(query));
    }
    mentions_sync(app);
    // With neither a `/` word nor a command, the commands' list is gone,
    // and opens again at its top.
    let state = app.client.state();
    if state.slash_query().is_none() && state.command_draft().is_none() {
        app.composer.suggest.offset = 0.0;
    }
}

/// Works the mention suggestions out again when what they come from
/// changed; on each sync and as the caret moves.
pub fn mentions_sync(app: &mut App) {
    let state = app.client.state();
    if app.composer.suggest.mention_at.is_none() || state.mention_query.is_none() {
        app.composer.suggest.mentions.clear();
        app.composer.suggest.mentions_for = None;
        return;
    }
    let from = MentionsFrom::of(state);
    if app
        .composer
        .suggest
        .mentions_for
        .as_ref()
        .is_some_and(|known| known.same(&from))
    {
        return;
    }
    app.composer.suggest.mentions = state.mention_suggestions();
    app.composer.suggest.mentions_for = Some(from);
}

/// Escape with suggestions open closes them until their word is left;
/// whether it did.
pub fn dismiss_suggestions(app: &mut App) -> bool {
    match shown_suggestions(app.ctx()) {
        Some(Shown::Commands(..)) => {
            app.composer.suggest.offset = 0.0;
            crate::commands::close_command(app, false)
        }
        Some(Shown::Mentions(_) | Shown::Finding) => {
            app.composer.suggest.mention_dismissed = app.composer.suggest.mention_at.take();
            app.client.dispatch(Action::MentionQuery(None));
            mentions_sync(app);
            true
        }
        Some(Shown::Emoji) => {
            app.composer.suggest.emoji_dismissed =
                app.composer.suggest.emoji_word.take().map(|(at, _)| at);
            app.composer.suggest.emoji.clear();
            app.composer.suggest.emoji_pictures.clear();
            app.composer.suggest.emoji_inserts.clear();
            true
        }
        None => false,
    }
}

/// The lit suggestion goes in place of the word typed, with a space
/// after it.
pub fn choose_suggestion(app: &mut App, which: Writing) -> Task<Message> {
    let text = crate::composer::writing(app.ctx(), which).text();
    let (at, end, inserted) = match shown_suggestions(app.ctx()) {
        Some(Shown::Commands(rows, _)) => {
            if rows.is_empty() {
                return Task::none();
            }
            let lit = app.composer.suggest.lit(rows.len());
            app.composer.suggest.set_index(0);
            let top = to_top(app);
            app.client.dispatch(Action::PickCommand(lit));
            return Task::batch([app.sync(), top]);
        }
        Some(Shown::Mentions(found)) => {
            let state = app.client.state();
            let (Some(at), Some((sigil, query))) =
                (app.composer.suggest.mention_at, state.mention_query.clone())
            else {
                return Task::none();
            };
            let chosen = found[app.composer.suggest.lit(found.len())].clone();
            let end = at + 1 + query.len();
            if text.get(at..end) != Some(format!("{sigil}{query}").as_str()) {
                return Task::none();
            }
            let written = format!("{}{} ", chosen.sigil(), state.mention_text(&chosen));
            if let Some(room) = state.selected.clone() {
                app.client.dispatch(Action::PickMention {
                    room,
                    candidate: chosen,
                });
            }
            app.composer.suggest.mention_at = None;
            app.client.dispatch(Action::MentionQuery(None));
            mentions_sync(app);
            (at, end, written)
        }
        Some(Shown::Emoji) => {
            let Some((at, name)) = app.composer.suggest.emoji_word.take() else {
                return Task::none();
            };
            let lit = app.composer.suggest.lit(app.composer.suggest.emoji.len());
            let chosen = app.composer.suggest.emoji[lit].clone();
            let insert = app
                .composer
                .suggest
                .emoji_inserts
                .get(lit)
                .cloned()
                .flatten();
            app.composer.suggest.emoji.clear();
            app.composer.suggest.emoji_pictures.clear();
            app.composer.suggest.emoji_inserts.clear();
            let end = at + 1 + name.len();
            if text.get(at..end) != Some(format!(":{name}").as_str()) {
                return Task::none();
            }
            match insert {
                // A plugin's own suggestion writes what it gave.
                Some((insert, _)) => (at, end, format!("{insert} ")),
                None => {
                    #[cfg(feature = "plugins")]
                    app.client.app.plugins_picked(
                        "emoji",
                        &chosen.key,
                        chosen.name.trim_matches(':'),
                        None,
                        true,
                    );
                    (at, end, format!("{} ", emoji::composer_text(&chosen.key)))
                }
            }
        }
        Some(Shown::Finding) | None => return Task::none(),
    };
    let text = format!("{}{inserted}{}", &text[..at], &text[end..]);
    crate::composer::replace_text(app, which, text, at + inserted.len());
    Task::none()
}

/// The pictures the suggestions show, to ask for.
pub fn suggestion_pictures(app: &App) -> Vec<String> {
    let mut urls = Vec::new();
    match shown_suggestions(app.ctx()) {
        Some(Shown::Commands(..)) => urls.extend(crate::commands::command_pictures(app)),
        Some(Shown::Mentions(found)) => {
            urls.extend(
                found
                    .iter()
                    .filter_map(|candidate| candidate.avatar.clone()),
            );
        }
        Some(Shown::Emoji) => urls.extend(
            app.composer
                .suggest
                .emoji_pictures
                .iter()
                .flatten()
                .cloned(),
        ),
        Some(Shown::Finding) | None => {}
    }
    urls
}

/// A list's heading.
fn heading<'a>(theme: &crate::theme::Theme, label: String) -> Element<'a, Message> {
    container(text(label).size(11).font(BOLD).color(theme.muted))
        .padding([0, 6])
        .height(HEADING)
        .align_y(Alignment::Center)
        .into()
}

/// An emoji as a button `side` across, its picture `glyph` across (its
/// text where there's no picture), on `rest` and `lit` under the
/// pointer: the menu's quick reactions, the hover bar's.
pub fn emoji_button<'a>(
    ctx: crate::ctx::Ctx<'a>,
    key: &str,
    glyph: u32,
    side: f32,
    (rest, lit): (Option<iced::Color>, iced::Color),
    press: Message,
) -> Element<'a, Message> {
    button(container(face(ctx, key, glyph, true)).center(side))
        .padding(0)
        .width(side)
        .height(side)
        .style(lit_style(rest, lit, 6.0))
        .on_press(press)
        .into()
}

/// An emoji's picture by its key: Twemoji's, or a custom emoji's once
/// it has come (a quiet square until then).
pub fn emoji_face<'a>(ctx: crate::ctx::Ctx<'a>, key: &str, size: u32) -> Element<'a, Message> {
    face(ctx, key, size, false)
}

/// [`emoji_face`]; with `plays`, an animated custom emoji this account may
/// use here plays.
fn face<'a>(ctx: crate::ctx::Ctx<'a>, key: &str, size: u32, plays: bool) -> Element<'a, Message> {
    let side = size as f32;
    let handle = match key.split_once(':') {
        Some((_, id)) => {
            let emoji = custom(ctx, id);
            let playing = emoji
                .as_ref()
                .filter(|emoji| plays && emoji.usable)
                .and_then(|emoji| ctx.playing_emoji(&emoji.picture, size, &ctx.pictures.players));
            if let Some(playing) = playing {
                return playing.into();
            }
            emoji.and_then(|emoji| ctx.picture(&emoji.picture, size, size, false))
        }
        None => emoji::unicode_glyph(key).and_then(|glyph| ctx.emoji_picture(glyph, size)),
    };
    match handle {
        Some(handle) => Pic::square(handle, side).into(),
        None => Space::new().width(side).height(side).into(),
    }
}

/// A custom emoji's picture's address, by its id, among those this
/// account has.
pub fn custom_emoji(ctx: crate::ctx::Ctx<'_>, id: &str) -> Option<String> {
    custom(ctx, id).map(|emoji| emoji.picture)
}

/// A custom emoji by its id, among those this account has.
fn custom(ctx: crate::ctx::Ctx<'_>, id: &str) -> Option<yapfast_core::chat::CustomEmoji> {
    let ids = std::collections::HashSet::from([id]);
    ctx.app.emoji_by_id(&ids).into_iter().next()
}

/// Whether suggestions over `which` take its arrow keys.
pub fn suggesting(ctx: crate::ctx::Ctx<'_>, which: Writing) -> bool {
    ctx.composer.suggest.field == which
        && match shown_suggestions(ctx) {
            Some(Shown::Commands(rows, _)) => !rows.is_empty(),
            Some(Shown::Finding) | None => false,
            Some(_) => true,
        }
}

/// The suggestions over `which`, as wide as it, in their frame; none
/// while they're for the other field.
pub fn suggestions_view<'a>(
    ctx: crate::ctx::Ctx<'a>,
    which: Writing,
) -> Option<Element<'a, Message>> {
    if ctx.composer.suggest.field != which {
        return None;
    }
    let theme = ctx.look.theme;
    let mut list = column![].padding(6);
    match shown_suggestions(ctx)? {
        Shown::Commands(rows, heading) => {
            list = crate::commands::command_list_view(
                ctx,
                &rows,
                heading,
                ctx.composer.suggest.lit(rows.len()),
            );
        }
        Shown::Mentions(found) => list = list.push(mention_list(ctx, found)),
        Shown::Finding => {
            list = list.push(heading(theme, tr("MEMBERS").to_owned())).push(
                container(text(tr("Searching…")).size(14).color(theme.secondary))
                    .padding([0, 6])
                    .height(ROW)
                    .align_y(Alignment::Center),
            );
        }
        Shown::Emoji => {
            let query = ctx
                .composer
                .suggest
                .emoji_word
                .as_ref()
                .map(|(_, name)| name.as_str())
                .unwrap_or_default();
            list = list.push(heading(
                theme,
                i18n::fill(tr("EMOJI MATCHING :{}"), &[&query]),
            ));
            let lit = ctx.composer.suggest.lit(ctx.composer.suggest.emoji.len());
            let pictures = &ctx.composer.suggest.emoji_pictures;
            let inserts = &ctx.composer.suggest.emoji_inserts;
            for (index, found) in ctx.composer.suggest.emoji.iter().enumerate() {
                let theirs = inserts.get(index).and_then(Option::as_ref);
                let face = match (theirs, pictures.get(index).and_then(Option::as_deref)) {
                    // A plugin's suggestion shows what it writes, cut short.
                    (Some((insert, _)), _) => text(insert.chars().take(3).collect::<String>())
                        .size(14)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None)
                        .into(),
                    (None, Some(url)) => picture_face(ctx, url, EMOJI),
                    (None, None) => emoji_face(ctx, &found.key, EMOJI),
                };
                let face = container(face).width(24).center_x(24);
                let mut line = row![
                    face,
                    text(found.name.clone())
                        .size(14)
                        .font(SEMIBOLD)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None),
                ];
                if let Some((_, detail)) = theirs.filter(|(_, detail)| !detail.is_empty()) {
                    line = line.push(
                        text(detail.clone())
                            .size(12)
                            .color(theme.muted)
                            .wrapping(text::Wrapping::None),
                    );
                }
                list = list.push(suggestion_row(ctx, index, line, index == lit));
            }
        }
    }
    let surface = yapfast_core::themes::package::art::ArtSurface::Popout;
    let decorated =
        ctx.themes.decorates(&theme.id, surface) || theme.package_paint(surface.ground()).is_some();
    let (ground, edge) = (
        if decorated {
            iced::Color::TRANSPARENT
        } else {
            theme.raised
        },
        theme.edge,
    );
    Some(crate::theme_art::surface(
        container(list)
            .width(Length::Fill)
            .style(move |_| crate::style::surface_panel(theme, "popout", ground, edge, 8.0)),
        ctx,
        surface,
    ))
}

/// Whether a list of suggestions shows over `which`'s field.
pub fn shown(ctx: crate::ctx::Ctx<'_>, which: Writing) -> bool {
    ctx.composer.suggest.field == which && shown_suggestions(ctx).is_some()
}

fn shown_suggestions<'a>(ctx: crate::ctx::Ctx<'a>) -> Option<Shown<'a>> {
    let suggest = &ctx.composer.suggest;
    // The `/` list over the composer comes first, and with a command
    // being written, it's the only one.
    if suggest.field == Writing::Draft {
        if let Some((rows, heading)) = crate::commands::command_list(ctx) {
            return Some(Shown::Commands(rows, heading));
        }
        if ctx.state.command_draft().is_some() {
            return None;
        }
    }
    if suggest.mention_at.is_some() && !suggest.mentions.is_empty() {
        return Some(Shown::Mentions(&suggest.mentions));
    }
    // Past a space it's more likely a sentence than a name.
    if suggest.mention_at.is_some()
        && ctx.state.finding_members
        && matches!(&ctx.state.mention_query, Some(('@', name)) if !name.contains(char::is_whitespace))
    {
        return Some(Shown::Finding);
    }
    (suggest.emoji_word.is_some() && !suggest.emoji.is_empty()).then_some(Shown::Emoji)
}

/// Whether a heading is over the row at `index`: the first of its kind.
fn headed(found: &[mention::Candidate], index: usize) -> bool {
    index == 0 || found[index - 1].group != found[index].group
}

/// Where each suggested mention's row starts, and where the last one ends.
fn mention_tops(found: &[mention::Candidate]) -> (Vec<f32>, f32) {
    let mut end = 0.0;
    let tops = (0..found.len())
        .map(|index| {
            let top = end + if headed(found, index) { HEADING } else { 0.0 };
            end = top + ROW;
            top
        })
        .collect();
    (tops, end)
}

/// The mentions suggested, the rows near those in view built: a server has
/// up to 250 roles. Each word's list starts at its top.
fn mention_list<'a>(
    ctx: crate::ctx::Ctx<'a>,
    found: &'a [mention::Candidate],
) -> Element<'a, Message> {
    use std::hash::{Hash, Hasher};
    let theme = ctx.look.theme;
    let suggest = &ctx.composer.suggest;
    let lit = suggest.lit(found.len());
    let (tops, total) = mention_tops(found);
    let view = total.min(MENTIONS_SHOWN);
    let near = suggest.offset.min(total - view) - view..suggest.offset + 2.0 * view;
    let mut rows = crate::widgets::Rows::new(total);
    for (index, (candidate, &top)) in found.iter().zip(&tops).enumerate() {
        if !near.contains(&top) {
            continue;
        }
        let key = 2 * index as u64;
        if headed(found, index) {
            let kind = match (candidate.group, candidate.channel) {
                (false, _) => tr("MEMBERS"),
                (true, false) => tr("ROLES"),
                (true, true) => tr("CHANNELS"),
            };
            rows.push(key, top - HEADING, HEADING, heading(theme, kind.to_owned()));
        }
        let row = mention_row(ctx, index, candidate, index == lit);
        rows.push(key + 1, top, ROW, row);
    }
    let list = crate::widgets::scroll_view(rows)
        .id(LIST)
        .height(view)
        .on_scroll(|viewport| {
            Message::Write(Event::SuggestionsScrolled(viewport.absolute_offset().y))
        })
        .style(crate::style::scrollbar(theme));
    let mut word = std::hash::DefaultHasher::new();
    ctx.state.mention_query.hash(&mut word);
    iced::widget::keyed_column([(word.finish(), list.into())]).into()
}

/// The arrows moved the light to `lit` in the mentions' list: its row is
/// kept in view, with the heading over it.
pub fn keep_lit_mention_in_view(app: &mut App, lit: usize) -> Task<Message> {
    let Some(Shown::Mentions(found)) = shown_suggestions(app.ctx()) else {
        return Task::none();
    };
    let (tops, total) = mention_tops(found);
    let Some(&top) = tops.get(lit) else {
        return Task::none();
    };
    let over = if headed(found, lit) { HEADING } else { 0.0 };
    keep_in_view(
        app,
        (top - over, top + ROW),
        total.min(MENTIONS_SHOWN),
        total,
    )
}

/// Scrolls a list `total` high, `view` of it shown, as little as shows what
/// is between `top` and `bottom` in it.
pub fn keep_in_view(
    app: &mut App,
    (top, bottom): (f32, f32),
    view: f32,
    total: f32,
) -> Task<Message> {
    let offset = app.composer.suggest.offset.min(total - view).max(0.0);
    let next = if top < offset {
        top
    } else if bottom > offset + view {
        bottom - view
    } else {
        return Task::none();
    };
    scroll_to(app, next)
}

/// The list back at its top, as a command picked gives it over to the
/// values of its options: its rows are built from the top again, and
/// the list itself, still scrolled, is put there with them.
fn to_top(app: &mut App) -> Task<Message> {
    scroll_to(app, 0.0)
}

fn scroll_to(app: &mut App, offset: f32) -> Task<Message> {
    app.composer.suggest.offset = offset;
    operation::scroll_to(
        LIST,
        AbsoluteOffset {
            x: None,
            y: Some(offset),
        },
    )
}

fn mention_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    candidate: &mention::Candidate,
    lit: bool,
) -> Element<'a, Message> {
    let theme = ctx.look.theme;
    let color = candidate.color.map(hex);
    let mark: Element<'a, Message> = if candidate.group {
        let ink = color.unwrap_or(theme.secondary);
        let ground = faded(color.unwrap_or(theme.muted), 0.2);
        let face: Element<'a, Message> = if candidate.voice {
            ctx.look.glyph(Icon::Volume, 14, theme.secondary).into()
        } else {
            text(candidate.sigil().to_string())
                .size(13)
                .font(BOLD)
                .color(ink)
                .into()
        };
        container(face)
            .center(24)
            .style(move |_| crate::style::rounded(ground, 12))
            .into()
    } else {
        ctx.avatar(
            candidate.avatar.as_deref(),
            &candidate.name,
            24.0,
            12.0,
            1.0,
        )
    };
    let detail = match candidate.mention.as_str() {
        "@everyone" => tr("Everyone in this channel").to_owned(),
        "@here" => tr("Everyone online here").to_owned(),
        _ => candidate.username.clone().unwrap_or_default(),
    };
    suggestion_row(
        ctx,
        index,
        row![
            mark,
            // Streamer mode covers who is suggested: the name, and the
            // username after it.
            people(
                ctx,
                candidate,
                ctx.name_detail(&candidate.name, candidate.username.as_deref()),
                text(candidate.name.clone())
                    .size(14)
                    .font(SEMIBOLD)
                    .color(color.unwrap_or(theme.text))
                    .wrapping(text::Wrapping::None)
            ),
            people(
                ctx,
                candidate,
                crate::privacy::Detail::Usernames,
                text(detail)
                    .size(13)
                    .color(theme.muted)
                    .wrapping(text::Wrapping::None)
            ),
        ],
        lit,
    )
}

/// What a suggestion says of a person under streamer mode's cover for
/// `detail`; a role or everyone is no one's.
fn people<'a>(
    ctx: crate::ctx::Ctx<'a>,
    candidate: &mention::Candidate,
    detail: crate::privacy::Detail,
    child: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    if candidate.group {
        child.into()
    } else {
        ctx.cover(detail, child)
    }
}

/// A row of the list: lit by the keys, or lighter under the pointer.
fn suggestion_row<'a>(
    ctx: crate::ctx::Ctx<'a>,
    index: usize,
    face: iced::widget::Row<'a, Message>,
    lit: bool,
) -> Element<'a, Message> {
    let (active, hover) = (ctx.look.theme.active, ctx.look.theme.hover);
    button(
        container(face.spacing(10).align_y(Alignment::Center))
            .height(Length::Fill)
            .align_y(Alignment::Center),
    )
    .padding(Padding::ZERO.left(8).right(10))
    .width(Length::Fill)
    .height(ROW)
    .clip(true)
    .on_press(Message::Write(Event::Suggestion(index)))
    .style(lit_style(
        lit.then_some(active),
        if lit { active } else { hover },
        6.0,
    ))
    .into()
}

/// A picture by its address, `size` square once it has come (a quiet
/// square until then).
fn picture_face<'a>(ctx: crate::ctx::Ctx<'a>, url: &str, size: u32) -> Element<'a, Message> {
    let side = size as f32;
    match ctx.picture(url, size, size, false) {
        Some(handle) => Pic::square(handle, side).into(),
        None => Space::new().width(side).height(side).into(),
    }
}
