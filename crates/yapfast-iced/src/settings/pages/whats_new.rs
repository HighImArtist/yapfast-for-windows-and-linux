//! What's new: every version of Yapfast and what it brought, a card for each
//! stable release or the one being worked on, with a short summary and the
//! versions that led to it, which open.

use iced::{Element, Task};

use crate::{
    app::{Message, settings},
    form,
    pictures::Icon,
    settings::{Event, FOUND, Page, Settings, ThemeKey, to_found},
    whats_new::{self, Notes},
};
use yapfast_core::i18n::tr;

/// The very first version, which had no number of its own.
const FIRST: &str = "0.5.1-linux.1";

fn count() -> usize {
    whats_new::lines()
        .iter()
        .map(|line| line.versions.len())
        .sum()
}

impl Settings {
    pub(in crate::settings) fn turn_version(&mut self, at: usize) {
        match self.versions.iter().position(|open| *open == at) {
            Some(open) => {
                self.versions.remove(open);
            }
            None => self.versions.push(at),
        }
    }

    /// Tab and Shift+Tab go from version to version, and Enter or Space opens
    /// or closes the one they're on.
    pub(in crate::settings) fn version_key(&mut self, key: ThemeKey) -> Task<Message> {
        let count = count();
        let next = match (key, self.version) {
            (ThemeKey::Activate, Some(at)) => {
                self.turn_version(at);
                at
            }
            (ThemeKey::Activate, None) => return Task::none(),
            (ThemeKey::Next, None) => 0,
            (ThemeKey::Next, Some(at)) => (at + 1) % count,
            (ThemeKey::Previous, None | Some(0)) => count - 1,
            (ThemeKey::Previous, Some(at)) => at - 1,
        };
        self.version = Some(next);
        to_found()
    }
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn whats_new_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let mut at = 0;
        let mut parts = vec![];
        for line in whats_new::lines() {
            let mut card = form::section(line.title).push(form::padded(whats_new::groups(
                look.theme,
                &line.summary,
                14,
            )));
            for notes in &line.versions {
                card = card.push(self.version(at, notes));
                at += 1;
            }
            parts.extend(card.view(look));
        }
        form::sections(parts)
    }

    fn version(self, at: usize, notes: &'static Notes<'static>) -> Element<'a, Message> {
        let look = self.cx.look;
        let open = self.s.versions.contains(&at);
        let day = yapfast_core::clock::calendar_day(notes.date);
        let mut hint = vec![day];
        let (name, kind) = if notes.version == FIRST {
            hint.insert(0, notes.version.to_owned());
            (tr("First version"), None)
        } else if notes.stable() {
            (notes.version, Some(tr("Stable")))
        } else {
            (notes.version, Some(tr("Nightly")))
        };
        if notes.version == self.cx.build.version {
            hint.push(tr("You have this version").to_owned());
        }
        let chevron = if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let mut line = form::setting(name)
            .badge(kind)
            .hint(hint.join(" \u{b7} "))
            .end(look.glyph(chevron, 16, look.theme.muted))
            .press(settings(Event::Version(at)));
        if self.s.version == Some(at) {
            line = line.found(true).id(FOUND);
        }
        if open {
            line = line.below(whats_new::groups(look.theme, &notes.groups, 14));
        }
        line.view(look)
    }
}
