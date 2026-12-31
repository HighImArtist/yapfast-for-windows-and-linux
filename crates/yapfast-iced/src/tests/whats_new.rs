//! What's new (`whats_new`): where it opens from, and what closes it, and
//! Settings' page with every version.

use iced::{
    Point,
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
fn it_leads_to_every_version() {
    let (mut app, _folder) = preview();
    open(&mut app);
    click(&mut app, "See all versions");
    assert!(app.whats_new.is_none());
    let settings = app.win.settings.get().expect("Settings");
    assert_eq!(settings.section(), Section::WhatsNew);
}

/// Each line of releases with its summary, and its versions closed until one
/// is clicked, or opened from the keyboard.
#[test]
fn the_page_has_every_version_and_opens_one() {
    let (mut app, _folder) = preview();
    app.shell.frame = iced::Size::new(1100.0, 3000.0);
    crate::window_bar::fit_window(&mut app);
    app.build.version = "0.5.1-6".into();
    let _ = app.update(crate::app::settings(Settings::Open(Section::About)));
    click(&mut app, "What's new");
    let lines = crate::whats_new::lines();
    let count: usize = lines.iter().map(|line| line.versions.len()).sum();
    let summed = lines[0].summary[0].points[0];
    assert!(present(&app, lines[0].title) && present(&app, summed));
    for version in lines.iter().flat_map(|line| &line.versions) {
        let first = version.version == "0.5.1-linux.1";
        let name = if first {
            "First version"
        } else {
            version.version
        };
        assert!(present(&app, name), "{name}");
        assert!(
            !present(&app, version.groups[0].points[0]),
            "{name} is closed"
        );
    }
    let newest = &lines[0].versions[0];
    let point = newest.groups[0].points[0];
    click(&mut app, newest.version);
    assert!(present(&app, point));
    click(&mut app, newest.version);
    assert!(!present(&app, point));

    let key = |app: &mut App, key, modifiers| {
        let _ = app.update(Message::Key(Key::Named(key), modifiers));
    };
    key(&mut app, Named::Enter, Default::default());
    assert!(!present(&app, point), "none is chosen yet");
    key(&mut app, Named::Tab, Default::default());
    key(&mut app, Named::Enter, Default::default());
    assert!(present(&app, point));
    key(&mut app, Named::Space, Default::default());
    assert!(!present(&app, point));
    key(&mut app, Named::Tab, iced::keyboard::Modifiers::SHIFT);
    let settings = app.win.settings.get().expect("Settings");
    assert_eq!(settings.version, Some(count - 1), "round to the last");
}

#[test]
fn the_page_says_which_version_runs() {
    let (mut app, _folder) = preview();
    app.build.version = "0.5.1-6".into();
    let _ = app.update(crate::app::settings(Settings::Open(Section::WhatsNew)));
    let mut said = 0;
    interact(&mut app, |ui| {
        let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
            if let iced_test::selector::Candidate::Text { content, .. } = candidate {
                said += usize::from(content.contains("You have this version"));
            }
            None::<()>
        });
    });
    assert_eq!(said, 1);
}

#[test]
fn about_leads_to_the_page() {
    let (mut app, _folder) = preview();
    let _ = app.update(crate::app::settings(Settings::Open(Section::About)));
    click(&mut app, "What's new");
    let settings = app.win.settings.get().expect("Settings");
    assert_eq!(settings.section(), Section::WhatsNew);
}
