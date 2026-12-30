//! What's new: the dialog saying what this version of Yapfast brought,
//! opened from the line shown after an update (`banners`) and from About.
//! The text comes with the program (`assets/whats-new.md`), so it shows
//! without a connection, and it is drawn as plain words: nothing in it is a
//! link or a picture. After an update that skipped versions, theirs follow.

use iced::{
    Alignment, Element, Length, Task,
    widget::{Id, Space, column, container, row, text},
};

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::Ctx,
    fonts::BOLD,
    widgets::scroll_view,
};
use yapfast_core::i18n::{self, tr};

/// Every version's notes, the newest first: `## 0.5.1-3`, its groups as
/// `### Voice` and their points as `- `. A release's page on GitHub has the
/// same text (`docs/packaging.md`).
const NOTES: &str = include_str!("../../../assets/whats-new.md");

/// Where a version's page is, with its downloads.
const PAGE: &str = "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/tag/v";

/// The dialog's list, which Page Up and Page Down scroll.
pub const LIST: &str = "whats-new";

const WIDTH: f32 = 520.0;
/// What the dialog's head, its buttons and the space around it take of the
/// window's height; the list has the rest and scrolls in it.
const AROUND: f32 = 184.0;
/// The least the list keeps in a very low window.
const LEAST: f32 = 60.0;

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Open,
    Close,
    /// The version's page, in the browser.
    Page,
}

/// What one version brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notes<'a> {
    pub version: &'a str,
    groups: Vec<Group<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Group<'a> {
    title: &'a str,
    points: Vec<&'a str>,
}

fn parse(text: &str) -> Vec<Notes<'_>> {
    let mut all: Vec<Notes<'_>> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(version) = line.strip_prefix("## ") {
            all.push(Notes {
                version,
                groups: Vec::new(),
            });
        } else if let Some(title) = line.strip_prefix("### ")
            && let Some(notes) = all.last_mut()
        {
            notes.groups.push(Group {
                title,
                points: Vec::new(),
            });
        } else if let Some(point) = line.strip_prefix("- ")
            && let Some(group) = all.last_mut().and_then(|notes| notes.groups.last_mut())
        {
            group.points.push(point);
        }
    }
    all
}

/// The notes of `version`, then of the versions between it and `since`, the
/// one that ran before the update. A build without notes of its own, such as
/// a nightly, has the newest there are.
fn brought<'a>(text: &'a str, version: &str, since: Option<&str>) -> Vec<Notes<'a>> {
    let mut all = parse(text);
    let place = |wanted: &str| all.iter().position(|notes| notes.version == wanted);
    let first = place(version).unwrap_or(0);
    let end = since
        .and_then(place)
        .filter(|end| *end > first)
        .unwrap_or(first + 1);
    all.truncate(end);
    all.drain(..first.min(all.len()));
    all
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Open => {
            app.updated_to = None;
            app.whats_new = Some(brought(
                NOTES,
                &app.build.version,
                app.layout.prefs.updated_from.as_deref(),
            ));
        }
        Event::Close => app.whats_new = None,
        Event::Page => {
            if let Some(newest) = app.whats_new.as_ref().and_then(|notes| notes.first()) {
                crate::browser::open(&format!("{PAGE}{}", newest.version));
            }
        }
    }
    Task::none()
}

pub fn view<'a>(shown: Option<&'a [Notes<'static>]>, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let shown = shown?;
    let theme = cx.look.theme;
    let close = Message::WhatsNew(Event::Close);
    let mut list = column![].spacing(20);
    for (at, notes) in shown.iter().enumerate() {
        // The newest is in the dialog's title.
        if at > 0 {
            list = list
                .push(crate::form::rule(theme))
                .push(cx.look.dialog_title(notes.version, None));
        }
        for group in &notes.groups {
            let mut part = column![text(group.title).size(15).font(BOLD).color(theme.text)];
            for point in &group.points {
                part = part.push(
                    row![
                        text("\u{2022}").size(15).color(theme.muted),
                        text(*point)
                            .size(15)
                            .color(theme.secondary)
                            .width(Length::Fill)
                    ]
                    .spacing(8),
                );
            }
            list = list.push(part.spacing(6));
        }
    }
    let list = scroll_view(container(list).padding([0, 20]))
        .id(Id::new(LIST))
        .width(Length::Fill)
        .height(Length::Shrink)
        .style(crate::style::scrollbar(theme));
    let version = shown.first().map_or("", |notes| notes.version);
    let title = i18n::fill(tr("What's new in {}"), &[&version]);
    let body = column![
        container(cx.look.dialog_head(title, close.clone())).padding([0, 20]),
        container(list).max_height((cx.look.window.height - AROUND).max(LEAST)),
        container(
            row![
                crate::search::link(cx, tr("View on GitHub"), Message::WhatsNew(Event::Page)),
                Space::new().width(Length::Fill),
                action(theme, tr("Close"), Kind::Primary, Some(close.clone())),
            ]
            .align_y(Alignment::Center)
        )
        .padding([0, 20]),
    ]
    .spacing(16)
    .padding([20, 0]);
    Some(crate::theme_art::dialog(cx, body, WIDTH, close))
}

#[cfg(test)]
mod tests {
    use super::*;

    const THREE: &str = "## 3\n\n### Voice\n\n- Third.\n\n## 2\n\n### Chat\n\n- Second.\n- And more.\n\n## 1\n\n### Chat\n\n- First.\n";

    fn versions(version: &str, since: Option<&str>) -> Vec<String> {
        brought(THREE, version, since)
            .iter()
            .map(|notes| notes.version.to_owned())
            .collect()
    }

    #[test]
    fn a_skipped_version_shows_after_the_one_that_runs() {
        assert_eq!(versions("3", Some("2")), ["3"]);
        assert_eq!(versions("3", Some("1")), ["3", "2"]);
        assert_eq!(versions("2", Some("1")), ["2"]);
    }

    #[test]
    fn without_a_known_version_before_it_only_the_one_that_runs_shows() {
        assert_eq!(versions("2", None), ["2"]);
        assert_eq!(versions("2", Some("0.4.0-nightly.1")), ["2"]);
        // Put back after an update that didn't start.
        assert_eq!(versions("2", Some("3")), ["2"]);
        assert_eq!(versions("4-nightly.1", None), ["3"], "no notes of its own");
        assert!(brought("", "3", Some("1")).is_empty());
    }

    #[test]
    fn a_versions_groups_keep_their_points() {
        assert_eq!(
            brought(THREE, "2", None)[0].groups,
            [Group {
                title: "Chat",
                points: vec!["Second.", "And more."]
            }]
        );
    }

    /// The text is shown as it is, so it has no Markdown beyond its
    /// headings and points, no HTML and no links, and nothing is left out.
    #[test]
    fn the_notes_are_plain_words() {
        for line in NOTES.lines().filter(|line| !line.is_empty()) {
            let words = ["## ", "### ", "- "]
                .iter()
                .find_map(|mark| line.strip_prefix(mark))
                .unwrap_or_else(|| panic!("neither a heading nor a point: {line}"));
            for mark in ["**", "`", "<", "](", "://"] {
                assert!(!words.contains(mark), "{mark} in {line}");
            }
            // A deeper heading; a #channel in a sentence is only its name.
            assert!(!words.starts_with('#'), "{line}");
        }
        for notes in parse(NOTES) {
            assert!(!notes.groups.is_empty(), "{} has groups", notes.version);
            for group in &notes.groups {
                assert!(!group.points.is_empty(), "{} has points", group.title);
            }
        }
    }
}
