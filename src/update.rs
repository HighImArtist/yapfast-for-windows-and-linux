//! Whether a newer Yapfast has been released, and how this one was installed.
//!
//! Yapfast looks the releases up on GitHub, and Settings' About page says what
//! it found. A newer one is downloaded and put in place ([`install`]).
//! The decisions are pure functions of the release list, this build and where
//! its program sits, so tests cover them without a network. [`check`] is the
//! one small request when a person turns the check on or presses Check now.
//!
//! The check is off until it's turned on: Yapfast makes no request of its own
//! to GitHub otherwise, and it installs only what a person asked for. See
//! docs/packaging.md.

use std::cmp::Ordering;

use yapfast_core::i18n::{later, tr};

use crate::build_info::Channel;

pub mod folder;
pub mod install;
pub mod signature;

/// Where Yapfast's newest releases are listed.
const RELEASES: &str =
    "https://api.github.com/repos/HighImArtist/yapfast-for-windows-and-linux/releases?per_page=30";

/// The newest stable release, which a run of nightlies can push off the list.
const LATEST: &str =
    "https://api.github.com/repos/HighImArtist/yapfast-for-windows-and-linux/releases/latest";

/// What the tag of a nightly starts with, where a stable release's has a `v`:
/// `nightly-0.5.3-1`. Copies up to 0.5.1-7 take any `v0.5.3-1` for a stable
/// release, and can't read this one, so it doesn't reach who never asked.
const NIGHTLY_TAG: &str = "nightly-";

/// Where a release's page is, for the browser to open: only this project's.
const PAGES: &str = "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/";

/// A SemVer version, as `scripts/set-version` allows them: a core of three
/// numbers and a dotted prerelease part. Build metadata is dropped, as it
/// doesn't take part in precedence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<Identifier>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Identifier {
    Number(u64),
    Text(String),
}

impl Ord for Identifier {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Identifier::Number(a), Identifier::Number(b)) => a.cmp(b),
            // A number sorts before text, as SemVer says.
            (Identifier::Number(_), Identifier::Text(_)) => Ordering::Less,
            (Identifier::Text(_), Identifier::Number(_)) => Ordering::Greater,
            (Identifier::Text(a), Identifier::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for Identifier {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Version {
    /// Reads `0.5.2`, and the tags `v0.5.2` and `nightly-0.5.3-1`; anything
    /// else is not a version of Yapfast's.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if let Some(text) = text.strip_prefix(NIGHTLY_TAG) {
            return Self::parse_number(text).filter(Self::is_nightly);
        }
        Self::parse_number(text.strip_prefix('v').unwrap_or(text))
    }

    fn parse_number(text: &str) -> Option<Self> {
        let text = text.split('+').next()?;
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut numbers = core.split('.');
        let mut next = || numbers.next()?.parse::<u64>().ok();
        let core = [next()?, next()?, next()?];
        if numbers.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|part| match part {
                    "" => None,
                    part => Some(
                        part.parse()
                            .map_or_else(|_| Identifier::Text(part.to_owned()), Identifier::Number),
                    ),
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Self { core, pre })
    }

    /// Whether this is a nightly: this project's have a number after the dash,
    /// `0.5.3-1`, and its upstream's say so, `0.5.0-nightly.20261107.12`.
    pub fn is_nightly(&self) -> bool {
        match &self.pre[..] {
            [Identifier::Number(_)] => true,
            [Identifier::Text(text), ..] => text == "nightly",
            _ => false,
        }
    }

    /// Whether this is only for who asked for nightlies, and signed with their
    /// key. The numbered 0.5.1 releases came before there was a choice: they
    /// lead everyone to 0.5.2, under the stable key.
    pub fn is_by_choice(&self) -> bool {
        self.is_nightly() && !(self.core == [0, 5, 1] && self.pre.len() == 1)
    }

    /// Whether this is numbered as releases for both systems are: `0.5.1`,
    /// `0.5.1-2` or a nightly. The first releases were made for one system
    /// each, such as `0.5.1-linux.1`, which sorts after `0.5.1-2`.
    fn is_for_every_system(&self) -> bool {
        self.is_nightly() || matches!(self.pre[..], [] | [Identifier::Number(_)])
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        self.core.cmp(&other.core).then_with(|| {
            // A release sorts after its own prereleases.
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A file on a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A published release of Yapfast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    /// The tag, such as `v0.4.0`, which Skip remembers.
    pub tag: String,
    /// The release's page, where its notes and files are.
    pub page: String,
    pub assets: Vec<Asset>,
    /// What's new, as plain lines ([`notes_of`]). Only the newest stable
    /// release and the newest nightly keep theirs, so the thirty listed don't
    /// stay in memory for hours.
    pub notes: String,
}

/// Reads GitHub's list of releases (`GET /repos/{owner}/{repo}/releases`),
/// leaving out drafts, tags that aren't versions and the first releases, which
/// were made for one system each.
pub fn parse_releases(json: &[u8]) -> Result<Vec<Release>, serde_json::Error> {
    #[derive(serde::Deserialize)]
    struct Listed {
        tag_name: String,
        #[serde(default)]
        draft: bool,
        #[serde(default)]
        html_url: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        assets: Vec<ListedAsset>,
    }
    #[derive(serde::Deserialize)]
    struct ListedAsset {
        name: String,
        browser_download_url: String,
        #[serde(default)]
        size: u64,
    }
    let listed: Vec<Listed> = serde_json::from_slice(json)?;
    let mut releases: Vec<Release> = listed
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| {
            // The page opens in a browser, so it is this project's or a guess
            // from the tag, whatever the listing says.
            let page = if release.html_url.starts_with(PAGES) {
                release.html_url
            } else {
                format!("{PAGES}tag/{}", release.tag_name)
            };
            Some(Release {
                version: Version::parse(&release.tag_name)
                    .filter(Version::is_for_every_system)?,
                tag: release.tag_name,
                page,
                assets: release
                    .assets
                    .into_iter()
                    .map(|asset| Asset {
                        name: asset.name,
                        url: asset.browser_download_url,
                        size: asset.size,
                    })
                    .collect(),
                notes: release.body.as_deref().map(notes_of).unwrap_or_default(),
            })
        })
        .collect();
    // Keep the notes of the two releases an update can offer: the newest of
    // each kind.
    let newest = |releases: &[Release], nightly: bool| {
        releases
            .iter()
            .enumerate()
            .filter(|(_, release)| release.version.is_by_choice() == nightly)
            .max_by(|(_, a), (_, b)| a.version.cmp(&b.version))
            .map(|(at, _)| at)
    };
    let keep = [newest(&releases, false), newest(&releases, true)];
    for (at, release) in releases.iter_mut().enumerate() {
        if !keep.contains(&Some(at)) {
            release.notes = String::new();
        }
    }
    Ok(releases)
}

/// The longest notes kept, in characters; the release's page has the rest.
const NOTES_LIMIT: usize = 4000;

/// A release's description as plain lines for About: without the install
/// instructions, the commit list's folded part, links and the footer, and
/// with a changelog line's `feat(scope): ` before and ` by @name in <sha>`
/// after it taken off. Headings of the release's own sections stay as lines.
pub fn notes_of(body: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut install = false;
    let mut folded = false;
    // The last line pushed was a heading, which its list follows closely.
    let mut heading = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with("All changes:") {
            break;
        }
        if line.starts_with("<details") {
            folded = true;
            continue;
        }
        if line.starts_with("</details") {
            folded = false;
            continue;
        }
        if folded {
            continue;
        }
        if line.starts_with('#') {
            let level = line.chars().take_while(|c| *c == '#').count();
            let title = line.trim_start_matches('#').trim();
            if level <= 2 {
                // The page names its own sections: "What's new" is its title.
                install = title.eq_ignore_ascii_case("install");
                continue;
            }
            if !install && !title.is_empty() {
                if lines.last().is_some_and(|last| !last.is_empty()) {
                    lines.push(String::new());
                }
                lines.push(title.to_owned());
                heading = true;
            }
            continue;
        }
        if install || line.starts_with("A nightly build of ") {
            continue;
        }
        let line = line.replace("**", "").replace('`', "");
        let line = match line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            Some(item) => format!("\u{2022} {}", entry(item)),
            None => line,
        };
        if line.is_empty() && (heading || lines.last().is_none_or(String::is_empty)) {
            continue;
        }
        heading = false;
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    while lines.first().is_some_and(String::is_empty) {
        lines.remove(0);
    }
    let mut notes = lines.join("\n");
    if notes.chars().count() > NOTES_LIMIT {
        let end = notes
            .char_indices()
            .nth(NOTES_LIMIT)
            .map_or(notes.len(), |(at, _)| at);
        // Cut at a line's end, not in the middle of a sentence.
        notes.truncate(notes[..end].rfind('\n').unwrap_or(end));
    }
    notes
}

/// Whether `kind` is a Conventional Commits prefix such as `fix` or `feat(ui)!`.
fn is_commit_kind(kind: &str) -> bool {
    const TYPES: [&str; 11] = [
        "feat", "fix", "perf", "refactor", "docs", "test", "build", "ci", "chore", "style",
        "revert",
    ];
    let kind = kind.strip_suffix('!').unwrap_or(kind);
    let word = match kind.split_once('(') {
        Some((word, scope)) if scope.ends_with(')') && !scope.contains(' ') => word,
        Some(_) => return false,
        None => kind,
    };
    TYPES.contains(&word)
}

/// A changelog entry as the release's page writes it, such as
/// `fix(ui): keep a link underlined by @name in 0a1b2c3`, without the type,
/// the scope and the credit.
fn entry(item: &str) -> String {
    let mut text = item;
    if let Some((kind, rest)) = text.split_once(": ")
        && is_commit_kind(kind)
    {
        text = rest;
    }
    if let Some((before, credit)) = text.rsplit_once(" by ") {
        let mut words = credit.split(' ');
        let who = words.next().unwrap_or_default();
        let commit_ok = match (words.next(), words.next(), words.next()) {
            // Without the commit only an account is a credit: a sentence
            // can end in "by itself".
            (None, ..) => who.starts_with('@'),
            (Some("in"), Some(sha), None) => {
                (7..=40).contains(&sha.len()) && sha.chars().all(|c| c.is_ascii_hexdigit())
            }
            _ => false,
        };
        if commit_ok && !who.is_empty() {
            text = before;
        }
    }
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What a look at the releases found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// This build is the newest, or newer than any release.
    UpToDate,
    /// A newer release, which the person hasn't skipped.
    Available(Release),
    /// A newer release, which the person skipped.
    Skipped(Release),
    /// A build from source says nothing about releases.
    FromSource,
}

/// Compares `current` with `releases`. Nightlies count only where
/// `nightlies` is set ([`Version::is_by_choice`]). A build from source isn't compared: its version is the
/// release it grew from, so every later release would look like news.
pub fn decide(
    releases: &[Release],
    current: &Version,
    channel: Channel,
    nightlies: bool,
    skipped: Option<&str>,
) -> Outcome {
    if channel == Channel::Development {
        return Outcome::FromSource;
    }
    let newest = releases
        .iter()
        .filter(|release| nightlies || !release.version.is_by_choice())
        .max_by(|a, b| a.version.cmp(&b.version))
        .filter(|release| release.version > *current);
    match newest {
        None => Outcome::UpToDate,
        Some(release) if skipped == Some(release.tag.as_str()) => Outcome::Skipped(release.clone()),
        Some(release) => Outcome::Available(release.clone()),
    }
}

/// How this copy of Yapfast was put on the computer, which decides who
/// updates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A Linux AppImage, which replaces itself with a newer file.
    AppImage,
    /// Windows' installer, whose newer installer replaces the program.
    Installer,
    /// A package manager owns the files, and updates them: its name.
    Manager(&'static str),
    /// A release the person unpacked, which lists its files and replaces
    /// them itself.
    Folder,
    /// A build of the person's own.
    Other,
}

impl Source {
    /// The package manager that updates this copy, if one does.
    pub fn manager(self) -> Option<&'static str> {
        match self {
            Source::Manager(name) => Some(name),
            _ => None,
        }
    }
}

/// The AppImage that `exe` runs from, never one its environment was inherited
/// from: a terminal packaged that way passes its own on.
pub(crate) fn appimage(exe: &std::path::Path) -> Option<std::path::PathBuf> {
    #[cfg(all(feature = "desktop", target_os = "linux"))]
    return crate::desktop_entry::appimage(exe);
    #[cfg(not(all(feature = "desktop", target_os = "linux")))]
    {
        let _ = exe;
        None
    }
}

/// Where the running program came from: `exe` is its path, `appimage` whether
/// it runs from an AppImage and `flatpak` whether `FLATPAK_ID` is set.
/// Paths are matched in lower case with `/` for `\`, so one list serves both
/// systems.
pub fn classify(exe: &str, appimage: bool, flatpak: bool) -> Source {
    if appimage {
        return Source::AppImage;
    }
    if flatpak {
        return Source::Manager("Flatpak");
    }
    let path = exe.replace('\\', "/").to_lowercase();
    let inside = |folder: &str| path.contains(folder);
    const MANAGERS: [(&str, &str); 9] = [
        ("/scoop/", "Scoop"),
        ("/chocolatey/", "Chocolatey"),
        ("/winget/packages/", "WinGet"),
        ("/windowsapps/", later("the Microsoft Store")),
        ("/nix/store/", "Nix"),
        ("/snap/", "Snap"),
        ("/homebrew/", "Homebrew"),
        ("/cellar/", "Homebrew"),
        ("/linuxbrew/", "Homebrew"),
    ];
    if let Some((_, name)) = MANAGERS.iter().find(|(folder, _)| inside(folder)) {
        return Source::Manager(name);
    }
    // Distribution packages install under /usr, which a person doesn't
    // unpack into.
    if path.starts_with("/usr/") && !path.starts_with("/usr/local/") {
        return Source::Manager(later("your package manager"));
    }
    if inside("/appdata/local/programs/") || inside("/program files") {
        return Source::Installer;
    }
    Source::Other
}

/// [`classify`] for the running program. A release's own folder is its own
/// wherever it was unpacked, unless a package manager or the installer keeps it.
pub fn source() -> Source {
    let exe = std::env::current_exe().unwrap_or_default();
    let found = classify(
        &exe.to_string_lossy(),
        appimage(&exe).is_some(),
        std::env::var_os("FLATPAK_ID").is_some(),
    );
    match (found, exe.parent()) {
        (Source::Installer | Source::Other, Some(beside))
            if folder::is_release(beside) && !beside.join("unins000.exe").is_file() =>
        {
            Source::Folder
        }
        _ => found,
    }
}

/// How long a new version's window runs before what it replaced is dropped.
const PROVEN: std::time::Duration = std::time::Duration::from_secs(8);

/// The window has started: if an update put this version here, it is kept once
/// it has run a while.
pub fn keep_once_up() {
    let Some(folder) = folder::release_folder().filter(|folder| folder::unproven(folder)) else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(PROVEN);
        folder::keep(&folder);
    });
}

/// The client every request here uses: the program's name and version, no
/// cookies, HTTPS only, and the same process-wide TLS provider the other
/// connections install. A download that stops for a minute is given up.
pub(crate) fn client() -> Result<reqwest::Client, String> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    reqwest::Client::builder()
        .user_agent(concat!("Yapfast/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(std::time::Duration::from_secs(20))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|error| error.to_string())
}

/// Maximum size accepted for GitHub's releases listing (30 entries).
const RELEASES_LIMIT: u64 = 4 << 20;

/// Reads a response body up to `limit` bytes, stripping the URL from errors.
async fn read_limited(mut response: reqwest::Response, limit: u64) -> Result<Vec<u8>, String> {
    const TOO_LARGE: &str = later("The release list is too large to be right.");
    if response
        .content_length()
        .is_some_and(|length| length > limit)
    {
        return Err(tr(TOO_LARGE).into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| error.without_url().to_string())?
    {
        if (bytes.len() as u64).saturating_add(chunk.len() as u64) > limit {
            return Err(tr(TOO_LARGE).into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Asks GitHub for the releases, with no account or identifier beyond the
/// program's name and version: one request, and a second for the stable
/// release if nightlies fill the list.
pub async fn check() -> Result<Vec<Release>, String> {
    let client = client()?;
    let read = async |address: &str| {
        let response = client
            .get(address)
            .header("Accept", "application/vnd.github+json")
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|error| error.without_url().to_string())?;
        read_limited(response, RELEASES_LIMIT).await
    };
    let mut releases = parse_releases(&read(RELEASES).await?).map_err(|error| error.to_string())?;
    if lacks_stable(&releases) {
        let latest = [b"[", &read(LATEST).await?[..], b"]"].concat();
        releases.extend(parse_releases(&latest).map_err(|error| error.to_string())?);
    }
    Ok(releases)
}

/// Whether everything in a list is a nightly, so that who didn't ask for them
/// would hear of nothing.
fn lacks_stable(releases: &[Release]) -> bool {
    !releases.is_empty()
        && releases
            .iter()
            .all(|release| release.version.is_by_choice())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn release(tag: &str) -> Release {
        Release {
            version: version(tag),
            tag: tag.into(),
            page: format!("https://github.com/yapfast/yapfast/releases/tag/{tag}"),
            assets: Vec::new(),
            notes: String::new(),
        }
    }

    #[test]
    fn notes_keep_what_changed_and_drop_the_rest() {
        let body = "A nightly build of main at abc, for testing.\n\n\
            ## Changes since v0.4.0-nightly.1\n\n### Features\n\n\
            - feat(ui): fold long messages with Show more by @6gah in f86b16852652dd9cad668958d3e66b4dceb50c0c\n\
            - feat: add Developer Mode by mistycalpi in ae6749c58741d437eb35003c42510dd6bc8163ad\n\n\
            ### Fixes\n\n- fix(voice)!: keep the call: all of it by @a in 1234567\n\
            - Add navigation, calls and extras by @Fayberr in 1eb921958c4e5b3b2e87d9f2d4330dbaedc9fb0b\n\n\
            <details><summary>Other changes (1)</summary>\n\n- docs: hidden by @a in 1234567\n\n</details>\n\n\
            All changes: https://github.com/yapfast/yapfast/compare/a...b\n\nOn Arch Linux, install it.";
        assert_eq!(
            notes_of(body),
            "Features\n\u{2022} Fold long messages with Show more\n\u{2022} Add Developer Mode\n\n\
             Fixes\n\u{2022} Keep the call: all of it\n\u{2022} Add navigation, calls and extras"
        );
    }

    #[test]
    fn a_stable_releases_notes_skip_the_install_instructions() {
        let body = "Go Live on your **graphics card**.\n\n## Install\n\nRun `setup.exe`.\n\n\
            ### Linux\n\nDownload it.\n\n## What's new\n\nGo Live\n- Streams go out on `NVENC`.\n\
            - the soundboard: hear it\n";
        assert_eq!(
            notes_of(body),
            "Go Live on your graphics card.\n\nGo Live\n\u{2022} Streams go out on NVENC.\n\u{2022} The soundboard: hear it"
        );
        assert_eq!(notes_of(""), "");
        assert_eq!(
            notes_of("- Yapfast downloads it by itself\n- Sort the list by name\n- A fix by @a"),
            "\u{2022} Yapfast downloads it by itself\n\u{2022} Sort the list by name\n\u{2022} A fix"
        );
        let long = format!("- {}\n", "word ".repeat(50)).repeat(40);
        assert!(notes_of(&long).chars().count() <= NOTES_LIMIT);
        assert!(!notes_of(&long).ends_with(' '));
    }

    /// What's new shows this file's text, so a release needs its part.
    #[test]
    fn this_version_says_what_it_brought() {
        let notes = include_str!("../assets/whats-new.md");
        let version = env!("CARGO_PKG_VERSION");
        let newest = notes.lines().find_map(|line| line.strip_prefix("## "));
        assert_eq!(
            newest.and_then(|line| line.split(' ').next()),
            Some(version),
            "the newest part of assets/whats-new.md is this version's"
        );
        let line = notes
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("# "));
        let line = line.expect("what the versions since the last stable one brought together");
        assert_eq!(
            line == version,
            !version.contains('-'),
            "a stable release's name is over its summary, a nightly's isn't"
        );
    }

    #[test]
    fn only_the_releases_an_update_can_offer_keep_their_notes() {
        let json = br#"[
            {"tag_name": "v0.3.0", "body": "old"},
            {"tag_name": "v0.2.0", "body": "older"},
            {"tag_name": "v0.4.0-nightly.1", "body": "first nightly"},
            {"tag_name": "v0.4.0-nightly.2", "body": "second nightly"}
        ]"#;
        let notes: Vec<_> = parse_releases(json)
            .unwrap()
            .into_iter()
            .map(|release| release.notes)
            .collect();
        assert_eq!(notes, ["old", "", "", "second nightly"]);
    }

    #[test]
    fn versions_read_as_semver_says() {
        assert_eq!(version("v0.4.0"), version("0.4.0"));
        assert!(version("0.5.0-nightly.20261107.12").is_nightly());
        assert!(!version("0.5.0-rc.1").is_nightly());
        assert_eq!(version("1.2.3+abc"), version("1.2.3"));
        for bad in ["", "v", "1.2", "1.2.3.4", "a.b.c", "1.2.3-", "1.2.3-a..b"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    /// This repository's nightlies are numbered, and lead to the stable
    /// release of their version.
    #[test]
    fn our_release_numbers_only_go_up() {
        let versions = [
            "0.5.1-2", "0.5.1-10", "0.5.2", "0.5.3-1", "0.5.3-2", "0.5.3",
        ]
        .map(|text| Version::parse(text).unwrap());
        assert!(versions.is_sorted_by(|a, b| a < b));
        let nightly = versions.each_ref().map(Version::is_nightly);
        assert_eq!(nightly, [true, true, false, true, true, false]);
        let chosen = versions.each_ref().map(Version::is_by_choice);
        assert_eq!(chosen, [false, false, false, true, true, false]);
    }

    #[test]
    fn a_nightlys_tag_is_one_older_copies_cant_read() {
        assert_eq!(version("nightly-0.5.3-1"), version("0.5.3-1"));
        for bad in [
            "nightly-0.5.3",
            "nightly-0.5.3-rc.1",
            "nightly-v0.5.3-1",
            "vnightly-0.5.3-1",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    /// The way from the numbered 0.5.1 releases to stable, and on.
    #[test]
    fn everyone_reaches_stable_and_only_who_asks_gets_a_nightly() {
        let look = |tags: &[&str], current: &str, channel, nightlies| {
            let releases: Vec<_> = tags.iter().map(|tag| release(tag)).collect();
            match decide(&releases, &version(current), channel, nightlies, None) {
                Outcome::Available(release) => release.tag,
                other => format!("{other:?}"),
            }
        };
        let (nightly, stable) = (Channel::Nightly, Channel::Stable);
        for on in [false, true] {
            assert_eq!(
                look(&["v0.5.1-8", "v0.5.1-9"], "0.5.1-8", nightly, on),
                "v0.5.1-9"
            );
            assert_eq!(
                look(&["v0.5.1-9", "v0.5.2"], "0.5.1-8", nightly, on),
                "v0.5.2"
            );
        }
        let later = ["v0.5.1-9", "v0.5.2", "nightly-0.5.3-1", "nightly-0.5.3-2"];
        assert_eq!(look(&later, "0.5.1-8", nightly, false), "v0.5.2");
        assert_eq!(look(&later, "0.5.2", stable, false), "UpToDate");
        assert_eq!(look(&later, "0.5.2", stable, true), "nightly-0.5.3-2");
        assert_eq!(look(&later, "0.5.3-1", nightly, true), "nightly-0.5.3-2");
        // Turned off again, a nightly stays until a newer stable release.
        assert_eq!(look(&later, "0.5.3-1", nightly, false), "UpToDate");
        let out = ["v0.5.2", "nightly-0.5.3-2", "v0.5.3"];
        for on in [false, true] {
            assert_eq!(look(&out, "0.5.3-1", nightly, on), "v0.5.3");
        }
    }

    #[test]
    fn a_list_full_of_nightlies_asks_for_the_stable_release() {
        let nightlies: Vec<_> = (1..=30)
            .map(|number| release(&format!("nightly-0.5.3-{number}")))
            .collect();
        assert!(lacks_stable(&nightlies));
        assert!(!lacks_stable(&[
            release("nightly-0.5.3-1"),
            release("v0.5.2")
        ]));
        assert!(!lacks_stable(&[release("v0.5.1-8")]));
        assert!(!lacks_stable(&[]));
    }

    #[test]
    fn versions_sort_by_precedence() {
        let sorted = [
            "0.4.0",
            "0.5.0-nightly.20261107.2",
            "0.5.0-nightly.20261107.12",
            "0.5.0-nightly.20261108.1",
            "0.5.0-rc.1",
            "0.5.0",
            "0.10.0",
        ];
        for pair in sorted.windows(2) {
            assert!(version(pair[0]) < version(pair[1]), "{pair:?}");
        }
        // A number in the nightly's run counter sorts as a number, not text.
        assert!(version("0.5.0-nightly.1.9") < version("0.5.0-nightly.1.10"));
    }

    #[test]
    fn a_listing_leaves_out_drafts_and_odd_tags() {
        let json = br#"[
            {"tag_name": "v0.4.0", "draft": false, "prerelease": false,
             "html_url": "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/tag/v0.4.0",
             "assets": [{"name": "SHA256SUMS.txt", "browser_download_url": "https://example.test/sums", "size": 12}]},
            {"tag_name": "v0.5.0", "draft": true, "html_url": ""},
            {"tag_name": "preview", "draft": false, "html_url": ""},
            {"tag_name": "v0.5.0-nightly.20261107.12", "draft": false, "prerelease": true, "html_url": ""}
        ]"#;
        let releases = parse_releases(json).unwrap();
        let tags: Vec<_> = releases.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["v0.4.0", "v0.5.0-nightly.20261107.12"]);
        assert_eq!(releases[0].assets[0].size, 12);
        assert_eq!(
            releases[0].page,
            "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/tag/v0.4.0"
        );
        // A page elsewhere isn't opened.
        assert_eq!(
            releases[1].page,
            "https://github.com/HighImArtist/yapfast-for-windows-and-linux/releases/tag/v0.5.0-nightly.20261107.12"
        );
        assert!(parse_releases(b"{\"message\": \"rate limited\"}").is_err());
    }

    /// 0.5.1-linux.1 sorts after 0.5.1-2, so it would be offered as an update.
    #[test]
    fn the_first_releases_for_one_system_are_never_an_update() {
        let json = br#"[
            {"tag_name": "v0.5.1-2"},
            {"tag_name": "v0.5.1-linux.1"},
            {"tag_name": "v0.5.1-windows.1"}
        ]"#;
        let releases = parse_releases(json).unwrap();
        let tags: Vec<_> = releases.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["v0.5.1-2"]);
        let look = |current| decide(&releases, &version(current), Channel::Stable, false, None);
        assert_eq!(look("0.5.1-2"), Outcome::UpToDate);
        assert_eq!(look("0.5.1-1"), Outcome::Available(releases[0].clone()));
    }

    #[test]
    fn a_stable_build_sees_stable_releases_only_unless_it_asks_for_nightlies() {
        let releases = [
            release("v0.4.0"),
            release("v0.4.1"),
            release("v0.5.0-nightly.20261107.12"),
        ];
        let current = version("0.4.0");
        assert_eq!(
            decide(&releases, &current, Channel::Stable, false, None),
            Outcome::Available(release("v0.4.1"))
        );
        assert_eq!(
            decide(&releases, &current, Channel::Stable, true, None),
            Outcome::Available(release("v0.5.0-nightly.20261107.12"))
        );
        assert_eq!(
            decide(&releases, &version("0.4.1"), Channel::Stable, false, None),
            Outcome::UpToDate
        );
        assert_eq!(
            decide(&[], &current, Channel::Stable, true, None),
            Outcome::UpToDate
        );
    }

    #[test]
    fn a_nightly_moves_on_to_the_release_that_follows_it() {
        let releases = [
            release("v0.4.0"),
            release("v0.5.0"),
            release("v0.5.0-nightly.20261107.12"),
        ];
        let current = version("0.5.0-nightly.20261107.12");
        assert_eq!(
            decide(&releases, &current, Channel::Nightly, false, None),
            Outcome::Available(release("v0.5.0"))
        );
        // Newer than the newest release: nothing to offer.
        assert_eq!(
            decide(
                &releases,
                &version("0.6.0-nightly.20261201.1"),
                Channel::Nightly,
                true,
                None
            ),
            Outcome::UpToDate
        );
    }

    #[test]
    fn a_skipped_release_stays_quiet_until_a_newer_one_comes() {
        let releases = [release("v0.4.0"), release("v0.4.1")];
        let current = version("0.4.0");
        assert_eq!(
            decide(&releases, &current, Channel::Stable, false, Some("v0.4.1")),
            Outcome::Skipped(release("v0.4.1"))
        );
        let releases = [release("v0.4.0"), release("v0.4.1"), release("v0.4.2")];
        assert_eq!(
            decide(&releases, &current, Channel::Stable, false, Some("v0.4.1")),
            Outcome::Available(release("v0.4.2"))
        );
    }

    #[test]
    fn a_build_from_source_is_never_offered_an_update() {
        let releases = [release("v0.9.0")];
        assert_eq!(
            decide(
                &releases,
                &version("0.3.0"),
                Channel::Development,
                true,
                None
            ),
            Outcome::FromSource
        );
    }

    #[test]
    fn the_install_decides_who_updates() {
        let manager = |exe| classify(exe, false, false).manager();
        assert_eq!(
            classify("/tmp/.mount_Yap/usr/bin/yapfast", true, false),
            Source::AppImage
        );
        assert_eq!(
            classify("/app/bin/yapfast", false, true).manager(),
            Some("Flatpak")
        );
        assert_eq!(
            manager(r"C:\Users\Ann\scoop\apps\yapfast\current\yapfast.exe"),
            Some("Scoop")
        );
        assert_eq!(
            manager(r"C:\ProgramData\chocolatey\lib\yapfast\yapfast.exe"),
            Some("Chocolatey")
        );
        assert_eq!(manager("/nix/store/abc-yapfast/bin/yapfast"), Some("Nix"));
        assert_eq!(
            manager("/home/linuxbrew/.linuxbrew/Cellar/yapfast/1/bin/yapfast"),
            Some("Homebrew")
        );
        assert_eq!(manager("/usr/bin/yapfast"), Some("your package manager"));
        assert_eq!(manager("/usr/local/bin/yapfast"), None);
        assert_eq!(
            classify(
                r"C:\Users\Ann\AppData\Local\Programs\Yapfast\yapfast.exe",
                false,
                false
            ),
            Source::Installer
        );
        assert_eq!(
            classify("/home/ann/src/yapfast/target/release/yapfast", false, false),
            Source::Other
        );
        assert_eq!(
            classify(r"X:\Dev\yapfast\target\release\yapfast.exe", false, false),
            Source::Other
        );
    }
}
