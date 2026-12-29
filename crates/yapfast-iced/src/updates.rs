//! Updates: the desktop's `Updates` looks at the releases and installs one
//! (`desktop.rs`); this asks for a look once at start, on Check now and
//! every six hours, and shows what it found. A newer release is downloaded
//! and checked in the background, outside calls; a line across the top then
//! offers the restart, and quitting puts it in place too. With that turned
//! off, it's told of once in a notification, and installs on Update and
//! restart. It runs with Settings closed; About only shows it
//! (`settings/updates.rs`).

use std::time::Duration;

use iced::Task;

use yapfast_core::application::Action;

use crate::{
    app::{App, Message},
    desktop::{self, ABOUT, UpdateChoices, UpdateStatus, UpdatesShown},
    layout::Layout,
    settings::Section,
};
use yapfast_core::i18n::{self, tr};

/// How long between looks while Yapfast runs. GitHub allows an address 60
/// requests an hour without an account.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Clone, Debug)]
pub enum Event {
    /// Six hours went by.
    Due,
    CheckNow,
    Install,
    /// The banner's Restart, with an update downloaded.
    Restart,
    Cancel,
    /// The banner's Later: quitting puts the update in place anyway.
    Later,
    /// The line saying what was updated, dismissed or followed.
    Seen(bool),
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
        // Asked for: now. Downloaded by itself: the banner asks.
        return if app.restart_wanted {
            restart(app)
        } else {
            Task::none()
        };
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
    if last.is_some() {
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
            if app.layout.prefs.checks_updates() {
                look_for_updates(app, true);
            }
        }
        Event::CheckNow => look_for_updates(app, false),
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
        Event::Seen(open) => {
            if let Some(version) = app.updated_to.take()
                && open
            {
                crate::browser::open(&format!(
                    "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/tag/v{version}"
                ));
            }
        }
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
}
