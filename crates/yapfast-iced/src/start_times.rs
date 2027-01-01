//! Writes to the log how long a start took, and opening the window again from
//! the tray: until the first picture, the account's lists, Discord's
//! connection and the open chat's messages. Also when one message held the
//! window up. Times and kinds only, nothing of what was said or where.

use std::time::{Duration, Instant};

use iced::Task;

use crate::{
    after,
    app::{App, Message},
    shell::Event,
};

/// When the line is written with what there is.
const WITHIN: Duration = Duration::from_secs(60);
/// What counts as holding the window up.
const HELD: Duration = Duration::from_millis(250);

/// One start, or one opening of the window.
#[derive(Debug)]
pub(crate) struct Times {
    how: &'static str,
    from: Instant,
    /// Whether a window is part of it.
    window: bool,
    picture: Option<u64>,
    account: Option<u64>,
    discord: Option<u64>,
    messages: Option<u64>,
}

/// What's there at one moment.
#[derive(Clone, Copy, Debug, Default)]
struct There {
    account: bool,
    discord: bool,
    messages: bool,
    /// A chat is open, so messages are still to come.
    chat: bool,
}

impl Times {
    fn new(how: &'static str, from: Instant, window: bool) -> Self {
        Self {
            how,
            from,
            window,
            picture: None,
            account: None,
            discord: None,
            messages: None,
        }
    }

    fn ms(&self) -> u64 {
        u64::try_from(self.from.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Notes what came; true once nothing is left to wait for.
    fn note(&mut self, there: There) -> bool {
        let now = self.ms();
        let mut mark = |at: &mut Option<u64>, came| {
            if came {
                at.get_or_insert(now);
            }
        };
        mark(&mut self.account, there.account);
        mark(&mut self.discord, there.discord);
        mark(&mut self.messages, there.messages && self.picture.is_some());
        self.account.is_some()
            && self.discord.is_some()
            && (!self.window || self.picture.is_some() && (self.messages.is_some() || !there.chat))
    }

    fn write(&self) {
        tracing::info!(
            how = self.how,
            picture_ms = self.picture,
            account_ms = self.account,
            discord_ms = self.discord,
            messages_ms = self.messages,
            "how long it took to open"
        );
    }
}

/// A start of Yapfast, with its window or in the tray.
pub(crate) fn began(app: &mut App, window: bool) -> Task<Message> {
    let how = if window { "start" } else { "start in the tray" };
    let from = yapfast_core::startup::beginning().unwrap_or_else(Instant::now);
    follow(app, Times::new(how, from, window))
}

/// The window opens again, from the tray or by another start.
pub(crate) fn reopens(app: &mut App) -> Task<Message> {
    follow(app, Times::new("window again", Instant::now(), true))
}

fn follow(app: &mut App, times: Times) -> Task<Message> {
    // One opened, closed and opened within a minute counts as the last.
    app.start_times.retain(|before| before.how != times.how);
    app.start_times.push(times);
    after(WITHIN, Message::Shell(Event::TimesDue))
}

/// The window drew.
pub(crate) fn drew(app: &mut App) {
    for times in app.start_times.iter_mut().filter(|times| times.window) {
        let now = times.ms();
        times.picture.get_or_insert(now);
    }
}

/// Whether a first picture is still to come, which [`drew`] is told of.
pub(crate) fn wants_picture(app: &App) -> bool {
    app.shell.window.is_some()
        && app
            .start_times
            .iter()
            .any(|times| times.window && times.picture.is_none())
}

/// What came since the last message, after each.
pub(crate) fn note(app: &mut App) {
    if app.start_times.is_empty() {
        return;
    }
    let state = app.client.state();
    let there = There {
        account: state.account.is_some() && !state.busy,
        discord: state.discord_online,
        messages: !state.messages.is_empty(),
        chat: state.selected.is_some(),
    };
    app.start_times.retain_mut(|times| {
        let done = times.note(there);
        if done {
            times.write();
        }
        !done
    });
}

/// Writes what has been waiting for a minute, with what's missing left out.
pub(crate) fn due(app: &mut App) {
    app.start_times.retain(|times| {
        let wait = times.from.elapsed() < WITHIN;
        if !wait {
            times.write();
        }
        wait
    });
}

/// Writes to the log when what it's kept for took the window's thread long.
pub(crate) struct Watch {
    what: &'static str,
    from: Instant,
}

impl Watch {
    pub(crate) fn new(what: &'static str) -> Self {
        Self {
            what,
            from: Instant::now(),
        }
    }

    /// Over `message`, by its kind.
    pub(crate) fn over(message: &Message) -> Self {
        Self::new(match message {
            Message::Events(_) => "news from Discord",
            Message::Shell(_) => "the desktop",
            Message::Timeline(_) => "the chat",
            _ => "another message",
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let took = self.from.elapsed();
        if took >= HELD {
            tracing::info!(
                what = self.what,
                held_ms = took.as_millis() as u64,
                "the window was held up"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: There = There {
        account: true,
        discord: true,
        messages: true,
        chat: true,
    };

    #[test]
    fn a_start_ends_when_the_chat_shows() {
        let mut times = Times::new("start", Instant::now(), true);
        assert!(!times.note(There::default()));
        assert!(!times.note(There {
            account: true,
            chat: true,
            ..There::default()
        }));
        assert!(times.account.is_some() && times.discord.is_none());
        // Messages without a window drawn aren't shown yet.
        assert!(!times.note(ALL));
        assert!(times.messages.is_none());
        times.picture = Some(1);
        assert!(times.note(ALL));
        assert!(times.messages.is_some());
    }

    #[test]
    fn a_start_in_the_tray_waits_for_no_window_and_friends_for_no_messages() {
        let mut tray = Times::new("start in the tray", Instant::now(), false);
        assert!(tray.note(ALL));
        let mut friends = Times::new("start", Instant::now(), true);
        friends.picture = Some(1);
        assert!(friends.note(There {
            messages: false,
            chat: false,
            ..ALL
        }));
    }
}
