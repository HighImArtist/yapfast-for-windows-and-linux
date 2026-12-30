//! What's new (`whats_new`): where it opens from, and what closes it.

use iced::{
    Point, Size,
    keyboard::{Key, key::Named},
};

use super::{interact, last, local, present, preview, shows, start};
use crate::{
    app::{App, Message},
    settings::{Event as Settings, Section},
    whats_new::Event,
};

/// The dialog's title, which names the newest version with notes: a test's
/// program has none of its own.
fn title(app: &App) -> String {
    let notes = app.whats_new.as_ref().expect("the dialog is open");
    format!("What's new in {}", notes[0].version)
}

fn open(app: &mut App) {
    let _ = app.update(Message::WhatsNew(Event::Open));
}

fn click(app: &mut App, text: &str) {
    interact(app, |ui| {
        let at = last(ui, text);
        ui.point_at(at);
        ui.simulate(iced_test::simulator::click());
    });
}

#[test]
fn the_line_after_an_update_opens_it_and_goes() {
    let (mut app, _folder) = preview();
    app.updated_to = Some("9.9.9".into());
    click(&mut app, "What's new");
    let title = title(&app);
    assert!(shows(&app, &title));
    assert!(!present(&app, "Updated to 9.9.9."));
}

#[test]
fn it_opens_without_an_account_too() {
    let folder = tempfile::tempdir_in(local()).expect("test folder");
    let mut app = start(&folder, false);
    let _ = app.sync();
    app.updated_to = Some("9.9.9".into());
    click(&mut app, "What's new");
    let title = title(&app);
    assert!(shows(&app, &title));
    click(&mut app, "Close");
    assert!(!present(&app, &title));
}

#[test]
fn close_escape_and_a_click_beside_it_close_it() {
    let (mut app, _folder) = preview();
    open(&mut app);
    click(&mut app, "Close");
    assert!(app.whats_new.is_none(), "its button");

    open(&mut app);
    let _ = app.update(Message::Key(Key::Named(Named::Escape), Default::default()));
    assert!(app.whats_new.is_none(), "Escape");

    open(&mut app);
    let title = title(&app);
    click(&mut app, &title);
    assert!(app.whats_new.is_some(), "a click in it does nothing");
    interact(&mut app, |ui| {
        ui.point_at(Point::new(20.0, 380.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(app.whats_new.is_none(), "beside it");
}

#[test]
fn about_opens_it_over_settings() {
    let (mut app, _folder) = preview();
    let _ = app.update(crate::app::settings(Settings::Open(Section::About)));
    click(&mut app, "What's new");
    let title = title(&app);
    assert!(shows(&app, &title));
    let _ = app.update(Message::Key(Key::Named(Named::Escape), Default::default()));
    assert!(app.whats_new.is_none());
    assert!(shows(&app, "What's new"), "back on About");
}

#[test]
fn a_small_window_keeps_its_buttons() {
    let (mut app, _folder) = preview();
    app.shell.frame = Size::new(480.0, 320.0);
    let _ = app.sync();
    open(&mut app);
    let title = title(&app);
    for text in [title.as_str(), "View on GitHub", "Close"] {
        assert!(shows(&app, text), "{text}");
    }
}
