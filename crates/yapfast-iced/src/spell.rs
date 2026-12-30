//! Spelling in the message fields: the dictionaries read or fetched as they
//! are first needed, the words underlined, and what the fields' right-click
//! menu offers for them, laid out as Discord's client does. The checking is
//! the core's (`yapfast_core::spell`).

use std::{collections::BTreeSet, ops::Range, sync::Arc};

use iced::{
    Point, Task,
    widget::{Id, operation},
};
use yapfast_core::{
    i18n::tr,
    runtime::BackgroundRuntime,
    spell::{self, Dictionary, Offered, Speller},
};

use crate::{
    app::{App, Message},
    composer::{Writing, writing},
    controls::Check,
    layout::Layout,
    menus::{MenuAct, MenuRow},
};

/// The dictionaries read, and those on their way.
#[derive(Default)]
pub struct Spelling {
    pub speller: Speller,
    waiting: BTreeSet<&'static str>,
    failed: BTreeSet<&'static str>,
    /// The field typed in last and where its caret was then: the word that
    /// ends there isn't finished, so it isn't misspelt yet.
    pub typing: Option<(Writing, usize)>,
}

/// What the text fields' menu does besides editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The misspelt word at the caret becomes the row's key.
    Correct,
    /// The row's key joins this person's own words, or leaves them.
    Learn,
    Unlearn,
    /// Spelling is checked, or isn't.
    Toggle,
    /// The row's key is a language to check, or not to.
    Language,
    /// The list of commands opens as `/` is typed.
    Commands,
    /// The Send button shows.
    SendButton,
    /// The + menu's: the message becomes a file to go with it, the list of
    /// commands opens, a voice message is recorded.
    AsFile,
    UseApps,
    RecordVoice,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// A dictionary was read or fetched, or couldn't be.
    Ready(&'static str, Result<Arc<Dictionary>, String>),
    /// A field's menu opens there, with what the misspelt word at its caret
    /// may have been meant as.
    Menu(Writing, Point, Vec<String>),
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Ready(code, result) => {
            app.spelling.waiting.remove(code);
            match result {
                // It may have been turned off meanwhile.
                Ok(dictionary) => {
                    if on(&app.layout) && languages(&app.layout).contains(&code) {
                        app.spelling.speller.add(dictionary);
                    }
                }
                Err(_) => {
                    tracing::warn!("no dictionary for {code}");
                    app.spelling.failed.insert(code);
                }
            }
            Task::none()
        }
        Event::Menu(which, at, corrections) => {
            crate::composer::open_menu(app, which, at, corrections)
        }
    }
}

/// Whether spelling is checked, as it is until it's turned off.
pub fn on(layout: &Layout) -> bool {
    layout.prefs.spellcheck.unwrap_or(true)
}

/// The languages checked: the ones chosen, or the usual ones.
fn languages(layout: &Layout) -> Vec<&'static str> {
    match &layout.prefs.spell_languages {
        Some(chosen) => chosen
            .iter()
            .filter_map(|code| Some(spell::offered(code)?.code))
            .collect(),
        None => spell::usual(),
    }
}

/// Reads the dictionaries the languages chosen need, fetching the ones the
/// computer doesn't have, and lets go of the others. Asked as a field is
/// typed in, so nothing is read or fetched before.
pub fn wake(app: &mut App) -> Task<Message> {
    let wanted = if on(&app.layout) {
        languages(&app.layout)
    } else {
        Vec::new()
    };
    let spelling = &mut app.spelling;
    let loaded: Vec<_> = spelling.speller.languages().collect();
    if loaded.iter().any(|code| !wanted.contains(code)) {
        spelling.speller.retain(|code| wanted.contains(&code));
    }
    let missing: Vec<_> = wanted
        .into_iter()
        .filter(|code| {
            !loaded.contains(code)
                && !spelling.waiting.contains(code)
                && !spelling.failed.contains(code)
        })
        .collect();
    if missing.is_empty() {
        return Task::none();
    }
    spelling
        .speller
        .set_own(app.layout.prefs.dictionary.clone());
    let (runtime, root) = (app.client.shared_runtime(), app.client.root().to_owned());
    Task::batch(missing.into_iter().filter_map(|code| {
        spelling.waiting.insert(code);
        Some(Task::perform(
            ready(runtime.clone(), root.clone(), spell::offered(code)?),
            move |result| Message::Spelling(Event::Ready(code, result)),
        ))
    }))
}

/// A language's dictionary, from the computer or fetched to it.
async fn ready(
    runtime: Arc<BackgroundRuntime>,
    root: std::path::PathBuf,
    language: &'static Offered,
) -> Result<Arc<Dictionary>, String> {
    const STOPPED: &str = "reading it stopped partway";
    let folder = root.clone();
    let read = runtime
        .spawn_blocking(move || language.read(&folder))
        .await
        .map_err(|_| STOPPED.to_owned())?;
    if let Some(dictionary) = read {
        return Ok(Arc::new(dictionary));
    }
    let files = runtime
        .spawn(async move {
            let [(aff, aff_size), (dic, dic_size)] = language.files();
            Ok::<_, String>([
                crate::theme_remote::file(&aff, aff_size).await?,
                crate::theme_remote::file(&dic, dic_size).await?,
            ])
        })
        .await
        .map_err(|_| STOPPED.to_owned())??;
    runtime
        .spawn_blocking(move || language.keep(&root, &files))
        .await
        .map_err(|_| STOPPED.to_owned())?
        .map(Arc::new)
}

/// The words to underline in a field.
pub fn marked(ctx: crate::ctx::Ctx<'_>, which: Writing) -> Vec<Range<usize>> {
    let speller = &ctx.spelling.speller;
    let draft = writing(ctx, which);
    if speller.is_empty()
        || !on(ctx.layout)
        || draft.composing()
        // An app command's option isn't prose.
        || which == Writing::Draft && ctx.state.command_draft().is_some()
    {
        return Vec::new();
    }
    let typing = ctx.spelling.typing.filter(|(field, _)| *field == which);
    speller.misspelt(&draft.text(), typing.map(|(_, at)| at))
}

/// A right click in a field: its menu opens, once the corrections of the
/// word clicked are worked out.
pub fn menu(app: &mut App, which: Writing, at: Point) -> Task<Message> {
    // One that couldn't be fetched is tried again.
    app.spelling.failed.clear();
    let wake = wake(app);
    let Some(word) = misspelt(app, which) else {
        return Task::batch([wake, crate::composer::open_menu(app, which, at, Vec::new())]);
    };
    let word = writing(app.ctx(), which).text()[word].to_owned();
    let speller = app.spelling.speller.clone();
    let runtime = app.client.shared_runtime();
    let corrections = Task::perform(
        async move {
            runtime
                .spawn_blocking(move || speller.corrections(&word))
                .await
                .unwrap_or_default()
        },
        move |corrections| Message::Spelling(Event::Menu(which, at, corrections)),
    );
    Task::batch([wake, corrections])
}

/// The misspelt word at a field's caret.
fn misspelt(app: &App, which: Writing) -> Option<Range<usize>> {
    let caret = writing(app.ctx(), which).caret();
    marked(app.ctx(), which)
        .into_iter()
        .find(|word| (word.start..=word.end).contains(&caret))
}

/// The menu's rows about suggestions and spelling, over Cut, Copy and
/// Paste, in Discord's order and groups.
pub fn rows(app: &App, which: Writing, corrections: Vec<String>) -> Vec<MenuRow> {
    let act = |act| MenuAct::Write(which, act);
    let tick = |of, label, on| MenuRow {
        check: Check::Box(on),
        ..MenuRow::plain(act(of), label)
    };
    let prefs = &app.layout.prefs;
    let mut groups = vec![Vec::new()];
    if which == Writing::Draft {
        if app.client.state().selected.as_deref().is_some_and(discord) {
            groups[0].push(MenuRow {
                submenu: vec![tick(
                    Act::Commands,
                    tr("Slash Commands"),
                    prefs.command_suggestions.unwrap_or(true),
                )],
                ..MenuRow::plain(act(Act::Commands), tr("Suggestions"))
            });
        }
        groups[0].push(tick(
            Act::SendButton,
            tr("Send Message Button"),
            prefs.send_button,
        ));
    }
    let word = misspelt(app, which);
    let draft = writing(app.ctx(), which);
    let (text, caret) = (draft.text(), draft.caret());
    if word.is_some() {
        groups.push(
            corrections
                .into_iter()
                .map(|word| MenuRow::plain(act(Act::Correct), word.clone()).key(word))
                .collect(),
        );
    }
    let on = on(&app.layout);
    let mut dictionary = Vec::new();
    if let Some(word) = word {
        dictionary.push(
            MenuRow::plain(act(Act::Learn), tr("Add to Dictionary")).key(spell::plain(&text[word])),
        );
    } else if let Some(word) = app.spelling.speller.own_in(&text, caret).filter(|_| on) {
        dictionary.push(
            MenuRow::plain(act(Act::Unlearn), tr("Remove from Dictionary"))
                .key(spell::plain(&text[word])),
        );
    }
    dictionary.push(tick(Act::Toggle, tr("Spellcheck"), on));
    if on {
        let chosen = languages(&app.layout);
        let submenu = spell::OFFERED
            .iter()
            .map(|language| MenuRow {
                subtitle: state(app, language.code).map(Into::into),
                ..tick(
                    Act::Language,
                    language.name,
                    chosen.contains(&language.code),
                )
                .key(language.code)
            })
            .collect();
        dictionary.push(MenuRow {
            submenu,
            ..MenuRow::plain(act(Act::Toggle), tr("Languages"))
        });
    }
    groups.push(dictionary);
    let mut rows: Vec<MenuRow> = Vec::new();
    for group in groups {
        let first = rows.len();
        rows.extend(group);
        if first > 0
            && let Some(row) = rows.get_mut(first)
        {
            row.separated = true;
        }
    }
    rows
}

/// Whether a room is Discord's, where `/` has commands.
fn discord(room: &str) -> bool {
    yapfast_core::network::Network::of(room) == yapfast_core::network::Network::Discord
}

/// Why a language chosen isn't checked yet.
fn state(app: &App, code: &str) -> Option<&'static str> {
    if app.spelling.waiting.contains(code) {
        Some(tr("Downloading..."))
    } else if app.spelling.failed.contains(code) {
        Some(tr("Couldn't be downloaded"))
    } else {
        None
    }
}

/// One of those rows was chosen.
pub fn chosen(app: &mut App, which: Writing, act: Act, key: String) -> Task<Message> {
    let root = app.client.root().to_owned();
    match act {
        Act::Correct => {
            let focus = operation::focus(Id::new(crate::thread::field_id(which)));
            let Some(word) = misspelt(app, which) else {
                return focus;
            };
            let draft = writing(app.ctx(), which);
            let mut text = draft.text();
            let caret = word.start + key.len();
            text.replace_range(word, &key);
            draft.replace(&text, caret);
            crate::composer::edited(app, which, text, caret);
            Task::batch([focus, app.sync()])
        }
        Act::Learn | Act::Unlearn => {
            let own = &mut app.layout.prefs.dictionary;
            if act == Act::Learn {
                own.insert(key);
            } else {
                own.remove(&key);
            }
            app.spelling.speller.set_own(own.clone());
            crate::layout::store(&root, "dictionary", &*own);
            operation::focus(Id::new(crate::thread::field_id(which)))
        }
        Act::Toggle => {
            let on = !on(&app.layout);
            app.layout.prefs.spellcheck = Some(on);
            crate::layout::store(&root, "spellcheck", on);
            wake(app)
        }
        Act::Language => {
            let mut chosen = languages(&app.layout);
            match chosen.iter().position(|code| *code == key) {
                Some(at) => {
                    chosen.remove(at);
                }
                None => chosen.extend(spell::offered(&key).map(|language| language.code)),
            }
            let chosen: Vec<String> = chosen.into_iter().map(str::to_owned).collect();
            crate::layout::store(&root, "spell_languages", &chosen);
            app.layout.prefs.spell_languages = Some(chosen);
            wake(app)
        }
        Act::Commands => {
            let on = !app.layout.prefs.command_suggestions.unwrap_or(true);
            app.layout.prefs.command_suggestions = Some(on);
            crate::layout::store(&root, "command_suggestions", on);
            Task::none()
        }
        Act::SendButton => {
            let on = !app.layout.prefs.send_button;
            app.layout.prefs.send_button = on;
            crate::layout::store(&root, "send_button", on);
            Task::none()
        }
        Act::AsFile => crate::uploads::draft_as_file(app),
        Act::UseApps => {
            app.composer.draft.replace("/", 1);
            crate::composer::edited(app, Writing::Draft, "/".into(), 1);
            Task::batch([
                app.sync(),
                operation::focus(Id::new(crate::composer::COMPOSER)),
            ])
        }
        Act::RecordVoice => {
            app.client
                .dispatch(yapfast_core::application::Action::StartVoiceRecording);
            app.sync()
        }
    }
}
