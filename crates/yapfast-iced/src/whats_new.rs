//! What's new: the dialog saying what this version of Yapfast brought,
//! opened from the line shown after an update (`banners`), and the texts of
//! the page in Settings with every version. The text comes with the program (`assets/whats-new.md`), so it shows
//! without a connection, and it is drawn as plain words: nothing in it is a
//! link or a picture. After an update that skipped versions, theirs follow.

use std::sync::LazyLock;

use iced::{
    Alignment, Element, Length, Task,
    widget::{Id, Space, column, container, row, text},
};

use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::Ctx,
    fonts::BOLD,
    theme::Theme,
    widgets::scroll_view,
};
use yapfast_core::i18n::{self, tr};

/// Every version's notes, the newest first: `## 0.5.1-3 2026-12-29`, its
/// groups as `### Voice` and their points as `- `. Over the versions that led
/// to a stable release stands `# 0.5.2` with what they brought together. A
/// release's page on GitHub has the same text (`docs/packaging.md`).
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
    /// Settings' page with every version.
    All,
}

/// What one version brought.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notes<'a> {
    pub version: &'a str,
    /// The day it came out, as `2026-12-30`; empty when unknown.
    pub date: &'a str,
    pub groups: Vec<Group<'a>>,
}

impl Notes<'_> {
    pub fn stable(&self) -> bool {
        !self.version.contains('-')
    }
}

/// A stable release, or the one being worked on, with the versions that led
/// to it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line<'a> {
    pub title: &'a str,
    pub summary: Vec<Group<'a>>,
    pub versions: Vec<Notes<'a>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group<'a> {
    title: &'a str,
    pub(crate) points: Vec<&'a str>,
}

/// Every line of releases, the newest first.
pub fn lines() -> &'static [Line<'static>] {
    static LINES: LazyLock<Vec<Line<'static>>> = LazyLock::new(|| parse(NOTES));
    &LINES
}

fn parse(text: &str) -> Vec<Line<'_>> {
    let mut all: Vec<Line<'_>> = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(title) = line.strip_prefix("# ") {
            all.push(Line {
                title,
                ..Line::default()
            });
            continue;
        }
        if all.is_empty() {
            all.push(Line::default());
        }
        let last = all.last_mut().expect("just made");
        if let Some(version) = line.strip_prefix("## ") {
            let (version, date) = version.split_once(' ').unwrap_or((version, ""));
            last.versions.push(Notes {
                version,
                date,
                groups: Vec::new(),
            });
            continue;
        }
        let groups = match last.versions.last_mut() {
            Some(notes) => &mut notes.groups,
            None => &mut last.summary,
        };
        if let Some(title) = line.strip_prefix("### ") {
            groups.push(Group {
                title,
                points: Vec::new(),
            });
        } else if let Some(point) = line.strip_prefix("- ")
            && let Some(group) = groups.last_mut()
        {
            group.points.push(point);
        }
    }
    all
}

/// The notes of `version`, then of the versions between it and `since`, the
/// one that ran before the update. A build without notes of its own, such as
/// a nightly, has the newest there are. A stable release has its line's
/// summary instead, and those of the lines skipped.
fn brought<'a>(all: &[Line<'a>], version: &str, since: Option<&str>) -> Vec<Notes<'a>> {
    let place = |wanted: &str| {
        let has = |line: &Line<'_>| line.versions.iter().any(|notes| notes.version == wanted);
        all.iter().position(has)
    };
    if let Some(first) = place(version).filter(|_| !version.contains('-'))
        && !all[first].summary.is_empty()
    {
        let end = since
            .and_then(place)
            .filter(|end| *end > first)
            .unwrap_or(first + 1);
        let summed = all[first..end].iter().map(|line| Notes {
            version: line.title,
            date: "",
            groups: line.summary.clone(),
        });
        return summed.collect();
    }
    let every: Vec<&Notes<'a>> = all.iter().flat_map(|line| &line.versions).collect();
    let place = |wanted: &str| every.iter().position(|notes| notes.version == wanted);
    let first = place(version).unwrap_or(0);
    let end = since
        .and_then(place)
        .filter(|end| *end > first)
        .unwrap_or(first + 1);
    let shown = every.into_iter().take(end).skip(first);
    shown.cloned().collect()
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Open => {
            app.updated_to = None;
            app.whats_new = Some(brought(
                lines(),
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
        Event::All => {
            app.whats_new = None;
            return app.open_settings(crate::settings::Section::WhatsNew);
        }
    }
    Task::none()
}

/// Groups of points under their titles, in words `size` high.
pub fn groups<'a>(theme: &Theme, groups: &'a [Group<'a>], size: u32) -> Element<'a, Message> {
    let mut list = column![].spacing(size + 5).width(Length::Fill);
    for group in groups {
        let mut part = column![text(group.title).size(size).font(BOLD).color(theme.text)];
        for point in &group.points {
            part = part.push(
                row![
                    text("\u{2022}").size(size).color(theme.muted),
                    text(*point)
                        .size(size)
                        .color(theme.secondary)
                        .width(Length::Fill)
                ]
                .spacing(8),
            );
        }
        list = list.push(part.spacing(6));
    }
    list.into()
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
        list = list.push(groups(theme, &notes.groups, 15));
    }
    let list = scroll_view(container(list).padding([0, 20]))
        .id(Id::new(LIST))
        .width(Length::Fill)
        .height(Length::Shrink)
        .style(crate::style::scrollbar(theme));
    let version = shown.first().map_or("", |notes| notes.version);
    // Settings need an account.
    let signed_in = cx.state.preview || cx.state.account.is_some();
    let all = signed_in
        .then(|| crate::search::link(cx, tr("See all versions"), Message::WhatsNew(Event::All)));
    let title = i18n::fill(tr("What's new in {}"), &[&version]);
    let body = column![
        container(cx.look.dialog_head(title, close.clone())).padding([0, 20]),
        container(list).max_height((cx.look.window.height - AROUND).max(LEAST)),
        container(
            row![]
                .push(all)
                .push(crate::search::link(
                    cx,
                    tr("View on GitHub"),
                    Message::WhatsNew(Event::Page),
                ))
                .push(Space::new().width(Length::Fill))
                .push(action(
                    theme,
                    tr("Close"),
                    Kind::Primary,
                    Some(close.clone())
                ))
                .spacing(16)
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

    /// Two stable releases, each with the nightlies that led to it.
    const LINES: &str = "# 0.3\n\n### All\n\n- C.\n\n## 0.3\n\n### Same\n\n- As 0.2-2.\n\n## 0.2-2 2027-01-02\n\n### Chat\n\n- C.\n\n# 0.2\n\n### All\n\n- A and B.\n\n## 0.2\n\n### Same\n\n- As 0.1-2.\n\n## 0.1-2\n\n### Chat\n\n- B.\n\n## 0.1-1\n\n### Chat\n\n- A.\n";

    fn versions(text: &str, version: &str, since: Option<&str>) -> Vec<String> {
        brought(&parse(text), version, since)
            .iter()
            .map(|notes| notes.version.to_owned())
            .collect()
    }

    #[test]
    fn a_skipped_version_shows_after_the_one_that_runs() {
        assert_eq!(versions(THREE, "3", Some("2")), ["3"]);
        assert_eq!(versions(THREE, "3", Some("1")), ["3", "2"]);
        assert_eq!(versions(THREE, "2", Some("1")), ["2"]);
        assert_eq!(versions(LINES, "0.1-2", Some("0.1-1")), ["0.1-2"]);
        assert_eq!(
            versions(LINES, "0.2-2", Some("0.1-2")),
            ["0.2-2", "0.2"],
            "over the end of a line"
        );
    }

    #[test]
    fn without_a_known_version_before_it_only_the_one_that_runs_shows() {
        assert_eq!(versions(THREE, "2", None), ["2"]);
        assert_eq!(versions(THREE, "2", Some("0.4.0-nightly.1")), ["2"]);
        // Put back after an update that didn't start.
        assert_eq!(versions(THREE, "2", Some("3")), ["2"]);
        assert_eq!(
            versions(THREE, "4-nightly.1", None),
            ["3"],
            "no notes of its own"
        );
        assert!(brought(&parse(""), "3", Some("1")).is_empty());
    }

    #[test]
    fn a_stable_release_shows_its_summary_not_its_nightlies() {
        let all = parse(LINES);
        let shown = brought(&all, "0.3", Some("0.2"));
        assert_eq!(shown.len(), 1);
        assert_eq!(
            (shown[0].version, &shown[0].groups),
            ("0.3", &all[0].summary)
        );
        // From a nightly that led to it too, and over one that was skipped.
        assert_eq!(versions(LINES, "0.3", Some("0.2-2")), ["0.3"]);
        assert_eq!(versions(LINES, "0.3", Some("0.1-1")), ["0.3"]);
        assert_eq!(versions(LINES, "0.3", None), ["0.3"]);
        let third = LINES.replace("# 0.3", "# 0.4").replace("## 0.3", "## 0.4");
        let three =
            format!("{third}\n# 0.1\n\n### All\n\n- Old.\n\n## 0.1\n\n### Chat\n\n- Old.\n");
        assert_eq!(versions(&three, "0.4", Some("0.1")), ["0.4", "0.2"]);
    }

    #[test]
    fn a_versions_groups_keep_their_points() {
        assert_eq!(
            brought(&parse(THREE), "2", None)[0].groups,
            [Group {
                title: "Chat",
                points: vec!["Second.", "And more."]
            }]
        );
        let all = parse(LINES);
        assert_eq!((all[0].title, all[1].title), ("0.3", "0.2"));
        assert_eq!(all[0].versions[1].date, "2027-01-02");
        assert_eq!(all[1].summary[0].points, ["A and B."]);
    }

    /// The text is shown as it is, so it has no Markdown beyond its
    /// headings and points, no HTML and no links, and nothing is left out.
    #[test]
    fn the_notes_are_plain_words() {
        for line in NOTES.lines().filter(|line| !line.is_empty()) {
            let words = ["# ", "## ", "### ", "- "]
                .iter()
                .find_map(|mark| line.strip_prefix(mark))
                .unwrap_or_else(|| panic!("neither a heading nor a point: {line}"));
            for mark in ["**", "`", "<", "](", "://"] {
                assert!(!words.contains(mark), "{mark} in {line}");
            }
            // A deeper heading; a #channel in a sentence is only its name.
            assert!(!words.starts_with('#'), "{line}");
        }
        for line in lines() {
            let points: usize = line.summary.iter().map(|group| group.points.len()).sum();
            assert!((1..=15).contains(&points), "{}: {points}", line.title);
            assert!(!line.versions.is_empty(), "{}", line.title);
            let versions = line.versions.iter();
            let parts = versions.map(|notes| (notes.version, &notes.groups));
            for (of, groups) in parts.chain([(line.title, &line.summary)]) {
                assert!(!groups.is_empty(), "{of} has groups");
                for group in groups {
                    assert!(!group.points.is_empty(), "{} has points", group.title);
                }
            }
            for notes in &line.versions {
                assert!(
                    !yapfast_core::clock::calendar_day(notes.date).is_empty(),
                    "{} says when it came out",
                    notes.version
                );
                // Its line is named after it once it's out.
                assert!(
                    !notes.stable() || notes.version == line.title,
                    "{}",
                    notes.version
                );
            }
        }
    }
}
