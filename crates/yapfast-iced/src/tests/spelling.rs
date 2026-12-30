//! Spelling in the message fields: the words underlined, and the fields'
//! right-click menu, row for row as Discord's client has it.

use std::sync::Arc;

use iced::{Point, Settings, keyboard, keyboard::key, mouse, widget::Id};
use iced_test::Simulator;
use yapfast_core::spell::small;

use super::{interact, preview, shows, start, writing::with_commands};
use crate::{
    app::{App, Message},
    composer::{COMPOSER, Writing, open_menu},
    controls::Check,
    field::MenuEdit,
    menus::Event,
    spell::{self, Act},
};

/// The window with a small English dictionary.
fn spelt(mut app: App) -> App {
    let words = ["see", "you", "tomorrow", "and", "bring", "snacks"];
    app.spelling.speller.add(Arc::new(small("en_US", &words)));
    app
}

fn write(app: &mut App, text: &str) {
    interact(app, |ui| {
        ui.click(Id::new(COMPOSER)).expect("the composer");
        ui.typewrite(text);
    });
}

/// The words underlined in the composer.
fn marked(app: &App) -> Vec<String> {
    let text = app.composer.draft.text();
    spell::marked(app.ctx(), Writing::Draft)
        .into_iter()
        .map(|word| text[word].to_owned())
        .collect()
}

/// A right click `along` px into the composer's text, with the corrections
/// its task would work out.
fn right_click(app: &mut App, along: f32) {
    interact(app, |ui| {
        let field = ui.find(Id::new(COMPOSER)).expect("the composer");
        let bounds = field.visible_bounds().expect("in view");
        ui.point_at(Point::new(bounds.x + 6.0 + along, bounds.center_y()));
        ui.simulate([iced::Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Right,
        ))]);
    });
    let draft = &app.composer.draft;
    let word = app
        .spelling
        .speller
        .misspelt_at(&draft.text(), draft.caret());
    let corrections = word.map_or_else(Vec::new, |word| {
        app.spelling.speller.corrections(&draft.text()[word])
    });
    let _ = open_menu(app, Writing::Draft, Point::new(400.0, 300.0), corrections);
}

/// The menu's rows, with a line where a new group starts.
fn rows(app: &App) -> Vec<String> {
    let mut rows = Vec::new();
    for row in &app.win.menu.as_ref().expect("the menu").rows {
        if row.separated {
            rows.push("-".to_owned());
        }
        rows.push(row.label.to_string());
    }
    rows
}

fn choose(app: &mut App, label: &str) {
    let at = app
        .win
        .menu
        .as_ref()
        .expect("the menu")
        .rows
        .iter()
        .position(|row| row.label == label)
        .unwrap_or_else(|| panic!("no {label}"));
    let _ = app.update(Message::Menu(Event::Choose(at)));
}

#[test]
fn a_misspelt_word_is_marked_once_its_finished() {
    let (app, _folder) = preview();
    let mut app = spelt(app);
    write(&mut app, "see yuo");
    assert!(marked(&app).is_empty(), "still being typed");
    write(&mut app, " tomorrow");
    assert_eq!(marked(&app), ["yuo"]);
    write(&mut app, " tomorow");
    interact(&mut app, |ui| {
        ui.click(Id::new(COMPOSER)).expect("the composer");
        ui.tap_key(keyboard::Key::Named(key::Named::ArrowLeft));
    });
    assert_eq!(marked(&app), ["yuo", "tomorow"], "left with the caret");
}

#[test]
fn the_menu_corrects_the_word_clicked() {
    let (app, _folder) = preview();
    let mut app = spelt(app);
    write(&mut app, "yuo and snaks ");
    right_click(&mut app, 10.0);
    let shown = rows(&app);
    let first = shown.iter().position(|row| row == "you").expect("you");
    assert_eq!(
        shown[first..],
        [
            "you",
            "-",
            "Add to Dictionary",
            "Spellcheck",
            "Languages",
            "-",
            "Paste",
            "Paste as Plain Text",
            "Select All"
        ]
    );
    assert!(shows(&app, "Ctrl+V"));
    choose(&mut app, "you");
    assert_eq!(app.composer.draft.text(), "you and snaks ");
    assert_eq!(app.composer.draft.caret(), 3);
    assert_eq!(app.client.state().draft(), "you and snaks ");
    assert!(app.win.menu.is_none());
    assert_eq!(marked(&app), ["snaks"]);
}

#[test]
fn a_word_of_ones_own_is_kept_and_taken_out_again() {
    let (app, folder) = preview();
    let mut app = spelt(app);
    write(&mut app, "yapfast tomorrow");
    assert_eq!(marked(&app), ["yapfast"]);
    right_click(&mut app, 10.0);
    choose(&mut app, "Add to Dictionary");
    assert!(marked(&app).is_empty());
    crate::layout::flush(folder.path());
    let again = spelt(start(&folder, true));
    assert!(again.layout.prefs.dictionary.contains("yapfast"));
    right_click(&mut app, 10.0);
    assert!(!rows(&app).contains(&"Add to Dictionary".to_owned()));
    choose(&mut app, "Remove from Dictionary");
    assert_eq!(marked(&app), ["yapfast"]);
}

#[test]
fn spellcheck_and_its_languages_turn_off_and_on() {
    let (app, _folder) = preview();
    let mut app = spelt(app);
    write(&mut app, "yuo tomorrow");
    right_click(&mut app, 200.0);
    let languages = |app: &App| {
        let menu = app.win.menu.as_ref().expect("the menu");
        let row = menu.rows.iter().find(|row| row.label == "Languages");
        row.map(|row| {
            row.submenu
                .iter()
                .filter(|row| row.check == Check::Box(true))
                .map(|row| row.label.to_string())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(languages(&app), Some(vec!["English (US)".to_owned()]));
    // The tick stays with the menu, as Discord's.
    choose(&mut app, "Spellcheck");
    assert!(app.win.menu.is_some());
    assert!(marked(&app).is_empty());
    assert!(app.spelling.speller.is_empty(), "nothing kept in memory");
    right_click(&mut app, 10.0);
    assert_eq!(languages(&app), None);
    choose(&mut app, "Spellcheck");
    let mut app = spelt(app);
    assert_eq!(marked(&app), ["yuo"]);
    let _ = spell::chosen(&mut app, Writing::Draft, Act::Language, "nl_NL".into());
    app.spelling.speller.add(Arc::new(small("nl_NL", &["yuo"])));
    assert!(marked(&app).is_empty(), "a word of either language");
    let _ = spell::chosen(&mut app, Writing::Draft, Act::Language, "nl_NL".into());
    assert_eq!(marked(&app), ["yuo"]);
    assert_eq!(
        app.layout.prefs.spell_languages,
        Some(vec!["en_US".to_owned()])
    );
}

#[test]
fn a_right_click_keeps_a_selection_and_offers_cut_and_copy() {
    let (app, _folder) = preview();
    let mut app = spelt(app);
    write(&mut app, "see you");
    app.composer.draft.act(MenuEdit::SelectAll, None);
    right_click(&mut app, 10.0);
    assert_eq!(app.composer.draft.selection().as_deref(), Some("see you"));
    let shown = rows(&app);
    let cut = shown.iter().position(|row| row == "Cut").expect("Cut");
    assert_eq!(shown[cut - 1..cut + 3], ["-", "Cut", "Copy", "Paste"]);
}

/// Whether a click right of the composer's field sends the message.
fn sends(app: &App) -> bool {
    let click = |x: f32| {
        let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
        let field = ui.find(Id::new(COMPOSER)).expect("the composer");
        let bounds = field.visible_bounds().expect("in view");
        ui.point_at(Point::new(bounds.x + bounds.width + x, bounds.center_y()));
        ui.simulate(iced_test::simulator::click());
        ui.into_messages().any(|message| {
            matches!(
                message,
                Message::Write(crate::composer::Event::Field(
                    Writing::Draft,
                    crate::field::Event::Send
                ))
            )
        })
    };
    (0..30).any(|step| click(step as f32 * 8.0))
}

#[test]
fn the_send_button_and_the_commands_list_follow_their_ticks() {
    let (mut app, _folder) = with_commands(3);
    assert!(shows(&app, "/ping"));
    let _ = spell::chosen(&mut app, Writing::Draft, Act::Commands, String::new());
    assert!(!shows(&app, "/ping"), "typing a slash opens no list");
    app.composer.draft.reset("");
    write(&mut app, "hello");
    right_click(&mut app, 300.0);
    assert_eq!(rows(&app)[..2], ["Suggestions", "Send Message Button"]);
    assert_eq!(
        app.win.menu.as_ref().expect("the menu").rows[0].submenu[0].check,
        Check::Box(false)
    );
    choose(&mut app, "Send Message Button");
    assert!(app.layout.prefs.send_button);
    app.win.menu = None;
    assert!(sends(&app));
    app.layout.prefs.send_button = false;
    assert!(!sends(&app));
}

#[test]
fn the_plus_menu_sends_the_message_as_a_file_and_opens_the_commands() {
    let (mut app, _folder) = with_commands(3);
    app.composer.draft.reset("");
    let _ = app.sync();
    let plus = |app: &mut App| {
        let _ = app.update(Message::Write(crate::composer::Event::Plus));
        rows(app)
    };
    assert_eq!(plus(&mut app), ["Use Apps"]);
    choose(&mut app, "Use Apps");
    assert_eq!(app.composer.draft.text(), "/");
    assert!(shows(&app, "/ping"));
}
