//! Updates: the desktop's `Updates` looks at the releases and installs one
//! (`desktop.rs`); this asks for a look once at start, on Check now and
//! every hour, and shows what it found. A newer release is downloaded
//! and checked in the background, outside calls; a line across the top then
//! offers the restart, as do a notification, the tray's menu and a button
//! beside Settings, and quitting puts it in place too. With that turned
//! off, it's told of once in a notification, and installs on Update and
//! restart. It runs with Settings closed; About only shows it
//! (`settings/updates.rs`).

use std::time::Duration;

use iced::Task;

use yapfast_core::application::Action;

use crate::{
    app::{App, Message},
    desktop::{self, ABOUT, UPDATE, UpdateChoices, UpdateStatus, UpdatesShown},
    layout::Layout,
    settings::Section,
};
use yapfast_core::i18n::{self, tr};

/// How long between looks while Yapfast runs. GitHub allows an address 60
/// requests an hour without an account.
pub const EVERY: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug)]
pub enum Event {
    /// An hour went by.
    Due,
    CheckNow,
    Install,
    /// The banner's Restart, with an update downloaded.
    Restart,
    Cancel,
    /// The banner's Later: quitting puts the update in place anyway.
    Later,
    /// The line saying what was updated, put away.
    Seen,
    Skip,
    /// The offered release's page, in the browser.
    View,
}

/// What the person chose of updates: nightlies or not, and the release
/// skipped.
pub fn choices(layout: &Layout) -> UpdateChoices {
    let prefs = &layout.prefs;
    UpdateChoices {
        nightlies: prefs.update_nightlies,
        skipped: prefs.skipped_update.clone(),
    }
}

/// What About shows of the updates, where the desktop offers them.
pub fn shown(layout: &Layout) -> Option<UpdatesShown> {
    Some(desktop::desktop().updates()?.shown(&choices(layout)))
}

pub fn update_choices(app: &App) -> UpdateChoices {
    choices(&app.layout)
}

/// Looks at the releases; `announce` tells of a newer one in a
/// notification, as a look nobody asked for does.
pub fn look_for_updates(app: &mut App, announce: bool) {
    let Some(updates) = desktop::desktop().updates() else {
        return;
    };
    app.announce_updates |= announce;
    updates.look();
}

/// The look or the update went further: a release to tell of, or an
/// update ready to finish.
pub fn updates_heard(app: &mut App) -> Task<Message> {
    let Some(updates) = desktop::desktop().updates() else {
        return Task::none();
    };
    if updates.ready() {
        // The tray's menu offers it, also when nothing else happens.
        app.dirty = true;
        // Asked for: now, unless a call began since. Downloaded by itself:
        // a notification and the banner ask.
        if app.restart_wanted && !app.client.state().voice.active() {
            return restart(app);
        }
        app.restart_wanted = false;
        remind(app);
        return Task::none();
    }
    let choices = update_choices(app);
    let shown = updates.shown(&choices);
    if app.layout.prefs.installs_updates()
        && installs_now(&shown, app.client.state().voice.active())
    {
        app.announce_updates = false;
        updates.install(&choices);
    } else if app.announce_updates && shown.status != UpdateStatus::Checking {
        app.announce_updates = false;
        announce_update(app, updates.offered(&choices));
    }
    Task::none()
}

/// Whether what's shown starts to install by itself. Never during a call,
/// which a share or a watched stream is part of, and not again after it
/// failed: the next look, which forgets the failure, tries again.
fn installs_now(shown: &UpdatesShown, in_call: bool) -> bool {
    shown.status == UpdateStatus::Available
        && shown.can_install
        && shown.install_error.is_empty()
        && !in_call
}

/// A call that starts stops a download that started by itself, so it takes
/// nothing from the voices; the call's end starts it again.
pub fn hold_for_calls(app: &mut App) {
    let Some(updates) = desktop::desktop().updates() else {
        return;
    };
    let busy = app.client.state().voice.active();
    let ended = std::mem::replace(&mut app.update_call, busy) && !busy;
    if ended && updates.ready() {
        remind(app);
    }
    if busy && !app.restart_wanted && !updates.ready() && updates.installing() {
        updates.cancel();
        app.update_held = true;
    } else if !busy && app.update_held {
        app.update_held = false;
        if app.layout.prefs.installs_updates() {
            updates.install(&update_choices(app));
        }
    }
}

/// Whether a downloaded update waits for a restart.
pub fn waits() -> bool {
    desktop::desktop()
        .updates()
        .is_some_and(|updates| updates.ready())
}

/// Tells of the downloaded update in a notification, whose click restarts
/// into it: once a day for each release, never in a call or in Do Not
/// Disturb, and not with notifications off. The line in the window and the
/// tray's menu say it as well.
fn remind(app: &mut App) {
    let Some(updates) = desktop::desktop()
        .updates()
        .filter(|updates| updates.ready())
    else {
        return;
    };
    let state = app.client.state();
    let prefs = &app.layout.prefs;
    if state.voice.active()
        || state.do_not_disturb()
        || !prefs.notifications.unwrap_or(true)
        || app.shell.notifier.is_none()
    {
        return;
    }
    let tag = updates.ready_tag().unwrap_or_default();
    let Some(told) = reminder(prefs.reminded_update.as_deref(), &tag, today()) else {
        return;
    };
    crate::layout::store(app.client.root(), "reminded_update", &told);
    app.layout.prefs.reminded_update = Some(told);
    let version = tag.trim_start_matches('v');
    if let Some(notifier) = &app.shell.notifier {
        notifier.show(
            yapfast_core::chat::Alert {
                room: UPDATE.into(),
                title: if version.is_empty() {
                    tr("An update is ready.").into()
                } else {
                    i18n::fill(tr("Yapfast {} is ready"), &[&version])
                },
                body: tr("Click to restart and update.").into(),
                picture: None,
                call: false,
                mention: false,
                quiet: false,
                volume: None,
                plugin: None,
            },
            true,
        );
    }
}

/// Days since 1970.
fn today() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() / (24 * 60 * 60))
}

/// What to keep once the update `tag` is told of on `day`, or none when
/// `told`, kept the last time, says it was that day already.
fn reminder(told: Option<&str>, tag: &str, day: u64) -> Option<String> {
    let now = format!("{tag} {day}");
    (told != Some(now.as_str())).then_some(now)
}

/// The notification of the downloaded update was clicked: Yapfast restarts
/// into it. In a call it only shows the window, and tells again after it.
pub fn notified_of_ready(app: &mut App) -> Task<Message> {
    if waits() && !app.client.state().voice.active() {
        return restart(app);
    }
    app.layout.prefs.reminded_update = None;
    app.open_window()
}

/// Where unsent messages wait while Yapfast restarts into a new version.
const DRAFTS: &str = "update-drafts.json";

/// Ends the window so `main` can put the update in place and start it, with
/// what was typed and not sent kept for it.
fn restart(app: &mut App) -> Task<Message> {
    let drafts: Vec<(&String, &String)> = app.client.state().drafts().collect();
    if !drafts.is_empty() {
        match serde_json::to_vec(&drafts) {
            Ok(bytes) => {
                if let Err(error) = write_private(&app.client.root().join(DRAFTS), &bytes) {
                    tracing::warn!(%error, "could not keep what was typed for after the update");
                }
            }
            Err(error) => tracing::warn!(%error, "could not keep what was typed"),
        }
    }
    tracing::info!("the update is ready; ending to finish it");
    crate::exit_for(crate::Exit::Update);
    app.quit()
}

/// Writes a file only its owner can read: unsent messages are private.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = std::fs::remove_file(path);
    let mut options = std::fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, bytes)
}

/// At start: brings back what was typed before an update's restart, and
/// notes the version, so that a new one is said once.
pub fn started(app: &mut App) {
    let path = app.client.root().join(DRAFTS);
    if let Ok(bytes) = std::fs::read(&path) {
        // Kept a little: a new version that dies now leaves it for the old one.
        let kept = path.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(12));
            let _ = std::fs::remove_file(kept);
        });
        if let Ok(drafts) = serde_json::from_slice::<Vec<(String, String)>>(&bytes) {
            app.client.dispatch(Action::RestoreDrafts(drafts));
        }
    }
    if desktop::desktop().updates().is_none() {
        return;
    }
    let version = app.build.version.clone();
    let last = app.layout.prefs.last_version.replace(version.clone());
    if last.as_deref() == Some(version.as_str()) {
        return;
    }
    crate::layout::store(app.client.root(), "last_version", &version);
    if let Some(last) = last {
        crate::layout::store(app.client.root(), "updated_from", &last);
        app.layout.prefs.updated_from = Some(last);
        app.updated_to = Some(version);
    }
}

/// Tells of the newest release in a notification, once for each release,
/// unless notifications are off or the person skipped it.
fn announce_update(app: &mut App, offered: Option<desktop::Offered>) {
    let Some(offered) = offered.filter(|offered| !offered.skipped) else {
        return;
    };
    let prefs = &mut app.layout.prefs;
    if prefs.announced_update.as_deref() == Some(offered.tag.as_str()) {
        return;
    }
    prefs.announced_update = Some(offered.tag.clone());
    crate::layout::store(app.client.root(), "announced_update", &offered.tag);
    if !app.layout.prefs.notifications.unwrap_or(true) {
        return;
    }
    if let Some(notifier) = &app.shell.notifier {
        notifier.show(
            yapfast_core::chat::Alert {
                room: ABOUT.into(),
                title: i18n::fill(tr("Yapfast {} is available"), &[&offered.tag]),
                body: tr("Click to see what's new.").into(),
                picture: None,
                call: false,
                mention: false,
                quiet: false,
                volume: None,
                plugin: None,
            },
            true,
        );
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    let Some(updates) = desktop::desktop().updates() else {
        return Task::none();
    };
    let choices = update_choices(app);
    match event {
        Event::Due => {
            remind(app);
            if app.layout.prefs.checks_updates() {
                look_for_updates(app, true);
            }
        }
        Event::CheckNow => look_for_updates(app, false),
        // Never out of a call: the update waits for its end.
        Event::Install | Event::Restart if app.client.state().voice.active() && updates.ready() => {
            app.client.dispatch(Action::Notice(
                tr("The update is ready. Restart to update after the call.").into(),
            ));
        }
        Event::Install | Event::Restart => {
            app.restart_wanted = true;
            if updates.ready() {
                return restart(app);
            }
            updates.install(&choices);
        }
        Event::Cancel => {
            app.restart_wanted = false;
            updates.cancel();
        }
        Event::Later => app.update_later = true,
        Event::Seen => app.updated_to = None,
        Event::Skip => {
            if let Some(offered) = updates.offered(&choices).filter(|offered| !offered.skipped) {
                crate::layout::store(app.client.root(), "skipped_update", &offered.tag);
                app.layout.prefs.skipped_update = Some(offered.tag);
            }
        }
        Event::View => {
            if let Some(offered) = updates.offered(&choices) {
                crate::browser::open(&offered.page);
            }
        }
    }
    Task::none()
}

/// An update downloads: About shows how far, a few times a second.
pub fn updates_installing(app: &App) -> bool {
    app.win.settings.is_open()
        && desktop::desktop()
            .updates()
            .is_some_and(|updates| updates.installing())
}

/// Settings on About, as the release's notification opens it.
pub fn open_about(app: &mut App) -> Task<Message> {
    app.open_settings(Section::About)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_update_waits_for_the_next_look() {
        let mut shown = UpdatesShown {
            status: UpdateStatus::Available,
            can_install: true,
            ..UpdatesShown::default()
        };
        assert!(installs_now(&shown, false));
        assert!(!installs_now(&shown, true), "not in a call");
        shown.install_error = "the connection ended".into();
        assert!(!installs_now(&shown, false), "not over and over");
    }

    #[test]
    fn a_waiting_update_is_told_of_once_a_day() {
        let told = reminder(None, "v0.5.1-7", 20_000).expect("the first time");
        assert_eq!(reminder(Some(&told), "v0.5.1-7", 20_000), None);
        assert!(
            reminder(Some(&told), "v0.5.1-7", 20_001).is_some(),
            "the next day"
        );
        assert!(
            reminder(Some(&told), "v0.5.1-8", 20_000).is_some(),
            "a newer one"
        );
    }
}
