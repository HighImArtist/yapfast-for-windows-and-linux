//! Replaces the files of a release's folder with a newer release's. The program,
//! its helper and what comes with them belong together, so every file a release
//! lists is replaced, or none is, and nothing else in the folder is touched.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    process::Child,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Lists the files a release put in its folder, one relative path a line,
/// itself among them. A folder with one is a release that updates itself.
pub const MANIFEST: &str = "release-files.txt";

/// Where an update is unpacked and what it replaced is noted: in the program's
/// own folder, so that every move is a rename on one disk.
pub const STAGE: &str = ".yapfast-update";

/// The note of what a swap replaces: how far it got and the release's tag on
/// its first line, then `old PATH` for a file that was there and `new PATH`
/// for one that wasn't. `swapping`, then `swapped`, then `trying` from the new
/// version's first start until it is kept.
const NOTE: &str = "replaced";

/// Says that a release unpacked in the stage is whole and passed its check:
/// its tag on the first line, then `SIZE PATH` for each of its files. The
/// program can end without putting it in place, as at a shutdown; the next
/// start does then.
const READY: &str = "ready";

/// The tags of releases that didn't start here, one a line: not tried again.
const REFUSED: &str = ".yapfast-refused";

/// What a replaced file is called until the new version has started.
const OLD: &str = ".old";

/// The most a release may unpack to.
const MOST: u64 = 1 << 30;

pub fn is_release(folder: &Path) -> bool {
    folder.join(MANIFEST).is_file()
}

/// The running program's folder, where it is a release's.
pub fn release_folder() -> Option<PathBuf> {
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    is_release(&folder).then_some(folder)
}

fn wrong(what: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.into())
}

/// `name` as a path inside a folder: nothing above it, nothing absolute, and
/// not the updater's own.
fn inside(name: &Path) -> io::Result<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.components() {
        match part {
            Component::Normal(part) if part != STAGE => path.push(part),
            Component::CurDir => {}
            _ => return Err(wrong(format!("{} leaves its folder", name.display()))),
        }
    }
    Ok(path)
}

/// The files `folder`'s release lists.
pub fn listed(folder: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_to_string(folder.join(MANIFEST))?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| inside(Path::new(line)))
        .collect()
}

/// Writes one of an archive's files below `into`, without its first folder.
fn place(
    into: &Path,
    name: &Path,
    executable: bool,
    from: &mut impl Read,
    room: &mut u64,
) -> io::Result<()> {
    let name = inside(name)?;
    let mut parts = name.components();
    parts.next();
    let rest = parts.as_path();
    if rest.as_os_str().is_empty() {
        return Err(wrong("a release's files are in one folder"));
    }
    let to = into.join(rest);
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut options = fs::File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(if executable { 0o755 } else { 0o644 });
    }
    #[cfg(not(unix))]
    let _ = executable;
    let mut file = options.open(to)?;
    let written = io::copy(&mut from.take(*room + 1), &mut file)?;
    *room = room
        .checked_sub(written)
        .ok_or_else(|| wrong("the release unpacks to too much"))?;
    file.sync_all()
}

/// Unpacks a release's `.tar.gz` or `.zip` into `into`, refusing links and
/// names that leave it.
pub fn unpack(archive: &Path, name: &str, into: &Path) -> io::Result<()> {
    fs::create_dir_all(into)?;
    let file = fs::File::open(archive)?;
    let mut room = MOST;
    if name.ends_with(".zip") {
        let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).map_err(io::Error::other)?;
            if entry.is_dir() {
                continue;
            }
            if entry.is_symlink() {
                return Err(wrong("a release holds no links"));
            }
            let path = PathBuf::from(&*entry.name().map_err(io::Error::other)?);
            place(into, &path, false, &mut entry, &mut room)?;
        }
    } else {
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let kind = entry.header().entry_type();
            if kind.is_dir() {
                continue;
            }
            if !kind.is_file() {
                return Err(wrong("a release holds only files and folders"));
            }
            let path = entry.path()?.into_owned();
            let executable = entry.header().mode()? & 0o111 != 0;
            place(into, &path, executable, &mut entry, &mut room)?;
        }
    }
    Ok(())
}

fn old(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(OLD);
    PathBuf::from(name)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

struct Note {
    state: String,
    tag: String,
    files: Vec<(bool, PathBuf)>,
}

fn note(folder: &Path, state: &str, tag: &str, files: &[(bool, PathBuf)]) -> io::Result<()> {
    let mut text = format!("{state} {tag}\n");
    for (was_there, file) in files {
        let kind = if *was_there { "old" } else { "new" };
        text.push_str(&format!("{kind} {}\n", file.display()));
    }
    write_whole(folder, NOTE, &text)
}

/// Writes a file of `folder`'s stage, there whole or not at all.
fn write_whole(folder: &Path, name: &str, text: &str) -> io::Result<()> {
    let stage = folder.join(STAGE);
    fs::create_dir_all(&stage)?;
    let part = stage.join(format!("{name}.part"));
    // Synced through the handle that wrote it: Windows refuses one that only reads.
    let mut file = fs::File::create(&part)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    rename(&part, &stage.join(name))
}

/// Renames, waiting up to a second for whoever holds the file: on Windows a
/// virus scanner can for a moment, and one file would undo a whole update.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(error)
                if cfg!(windows)
                    && tries < 20
                    // Access denied, or in use by another program.
                    && matches!(error.raw_os_error(), Some(5 | 32)) =>
            {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Notes that the release `tag`, unpacked in `new` in `folder`'s stage, is
/// whole and passed its check.
pub fn ready(folder: &Path, new: &Path, tag: &str) -> io::Result<()> {
    let mut text = format!("{tag}\n");
    for file in listed(new)? {
        let size = fs::metadata(new.join(&file))?.len();
        text.push_str(&format!("{size} {}\n", file.display()));
    }
    write_whole(folder, READY, &text)
}

/// The release that waits in `folder`'s stage for a start to put it in place:
/// where it is unpacked, and its tag. None while a swap is under way, when it
/// didn't start here before, or when a file isn't as [`ready`] saw it, which
/// a computer that lost power can leave.
pub fn waiting(folder: &Path) -> Option<(PathBuf, String)> {
    if noted(folder).is_some() {
        return None;
    }
    let stage = folder.join(STAGE);
    let text = fs::read_to_string(stage.join(READY)).ok()?;
    let mut lines = text.lines();
    let tag = lines.next()?.to_owned();
    let new = stage.join("new");
    let mut files = 0;
    for line in lines {
        let (size, file) = line.split_once(' ')?;
        let found = fs::metadata(new.join(inside(Path::new(file)).ok()?)).ok()?;
        if !found.is_file() || found.len() != size.parse::<u64>().ok()? {
            return None;
        }
        files += 1;
    }
    let whole = files > 0 && listed(&new).is_ok_and(|listed| listed.len() == files);
    (whole && !refused(folder, &tag)).then_some((new, tag))
}

fn noted(folder: &Path) -> Option<Note> {
    let text = fs::read_to_string(folder.join(STAGE).join(NOTE)).ok()?;
    let mut lines = text.lines();
    let (state, tag) = lines.next()?.split_once(' ')?;
    let files = lines
        .filter_map(|line| {
            let (kind, file) = line.split_once(' ')?;
            Some((kind == "old", inside(Path::new(file)).ok()?))
        })
        .collect();
    Some(Note {
        state: state.to_owned(),
        tag: tag.to_owned(),
        files,
    })
}

/// Puts the release `tag`, unpacked in `new`, in `folder`'s place, keeping what
/// it replaces until [`keep`] or [`restore`]. `program` goes last, so that
/// there is one to start for as long as can be. On a failure everything is as
/// it was.
pub fn apply(folder: &Path, new: &Path, program: &Path, tag: &str) -> io::Result<()> {
    let incoming = listed(new)?;
    if let Some(missing) = incoming.iter().find(|file| !new.join(file).is_file()) {
        return Err(wrong(format!("the release lacks {}", missing.display())));
    }
    if !incoming.iter().any(|file| file == program) {
        return Err(wrong("the release lacks the program"));
    }
    let mut all = listed(folder)?;
    all.extend(incoming.iter().cloned());
    all.sort_by_key(|file| (file == program, file.clone()));
    all.dedup();
    let files: Vec<_> = all
        .into_iter()
        .map(|file| (folder.join(&file).is_file(), file))
        .collect();
    // One left by an earlier update would be taken for this swap's, and put
    // back over a newer file: none may be there once the swap is noted.
    for (_, file) in &files {
        remove(&old(&folder.join(file)))?;
    }
    note(folder, "swapping", tag, &files)?;
    let swap = || -> io::Result<()> {
        for (was_there, file) in &files {
            let to = folder.join(file);
            if *was_there {
                cut_here();
                rename(&to, &old(&to))?;
            }
            if incoming.contains(file) {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent)?;
                }
                cut_here();
                rename(&new.join(file), &to)?;
            }
        }
        cut_here();
        note(folder, "swapped", tag, &files)
    };
    swap().inspect_err(|_| {
        let _ = restore(folder);
    })
}

/// Where a test ends a swap dead, as a killed program would.
fn cut_here() {
    #[cfg(test)]
    tests::cut();
}

/// Puts back what the last [`apply`] replaced. The new files are moved aside
/// rather than removed, as Windows lets a running program be renamed only.
pub fn restore(folder: &Path) -> io::Result<()> {
    let Some(note) = noted(folder) else {
        return Ok(());
    };
    let stage = folder.join(STAGE);
    let aside = stage.join("discarded");
    fs::create_dir_all(&aside)?;
    for (at, (was_there, file)) in note.files.iter().enumerate() {
        let to = folder.join(file);
        if *was_there && !old(&to).is_file() {
            continue;
        }
        if to.is_file() {
            let spot = aside.join(at.to_string());
            remove(&spot)?;
            rename(&to, &spot)?;
        }
        if *was_there {
            rename(&old(&to), &to)?;
        }
    }
    remove(&stage.join(NOTE))?;
    let _ = fs::remove_dir_all(stage);
    Ok(())
}

/// The new version runs: drops what it replaced. A file still in use, as
/// Windows holds a running program's, goes at a later start.
pub fn keep(folder: &Path) {
    let _keeping = KEEPING.lock().unwrap_or_else(PoisonError::into_inner);
    let Ok(files) = listed(folder) else { return };
    if let Some(note) = noted(folder) {
        for (_, file) in note.files {
            let _ = remove(&old(&folder.join(file)));
        }
    }
    for file in files {
        let _ = remove(&old(&folder.join(file)));
    }
    let _ = fs::remove_file(folder.join(STAGE).join(NOTE));
    let _ = fs::remove_dir_all(folder.join(STAGE));
    // Only versions above this one are offered from now on.
    let _ = fs::remove_file(folder.join(REFUSED));
}

/// Held while [`keep`] empties the stage.
static KEEPING: Mutex<()> = Mutex::new(());

/// Waits until this version, if an update just put it here, is kept: that
/// empties the stage, and with it a next release already on its way in.
pub fn wait_until_kept(folder: &Path) {
    for _ in 0..KEPT_WITHIN.as_millis() / KEPT_LOOK.as_millis() {
        let keeping = KEEPING.lock().unwrap_or_else(PoisonError::into_inner);
        if !unproven(folder) {
            return;
        }
        drop(keeping);
        std::thread::sleep(KEPT_LOOK);
    }
}

/// Whether a swap waits for the new version to be kept.
pub fn unproven(folder: &Path) -> bool {
    noted(folder).is_some()
}

/// Whether the release `tag` failed to start here before.
pub fn refused(folder: &Path, tag: &str) -> bool {
    fs::read_to_string(folder.join(REFUSED)).is_ok_and(|text| text.lines().any(|line| line == tag))
}

/// Takes back a version whose first start was cut short with nobody watching,
/// by a crash or by the computer going off. It gets one more try.
fn cut_short(folder: &Path) -> io::Result<()> {
    let Some(note) = noted(folder) else {
        return Ok(());
    };
    let once = format!("once {}", note.tag);
    if refused(folder, &once) {
        return refuse(folder);
    }
    remember(folder, &once)?;
    restore(folder)
}

fn remember(folder: &Path, line: &str) -> io::Result<()> {
    fs::File::options()
        .create(true)
        .append(true)
        .open(folder.join(REFUSED))?
        .write_all(format!("{line}\n").as_bytes())
}

/// Takes back a version that didn't start, and remembers not to try it again.
pub fn refuse(folder: &Path) -> io::Result<()> {
    if let Some(note) = noted(folder)
        && !refused(folder, &note.tag)
    {
        remember(folder, &note.tag)?;
    }
    restore(folder)
}

/// Forgets that a trial started: this run ends to start another, which gets
/// the trial afresh.
pub fn try_again(folder: &Path) -> io::Result<()> {
    match noted(folder) {
        Some(found) if found.state == "trying" => note(folder, "swapped", &found.tag, &found.files),
        _ => Ok(()),
    }
}

/// How long [`wait_until_kept`] waits at most, and how often it looks.
const KEPT_WITHIN: Duration = Duration::from_secs(30);
const KEPT_LOOK: Duration = Duration::from_millis(100);

/// How long a new version has to get as far as being kept.
const PATIENCE: Duration = Duration::from_secs(60);

/// Waits for the new version just started as `child`. `false` when it ended
/// badly or hung before it was kept, so it should be taken back out.
pub fn watch(folder: &Path, child: &mut Child) -> bool {
    let started = Instant::now();
    loop {
        if !unproven(folder) {
            return true;
        }
        match child.try_wait() {
            // Handed over to another Yapfast, or quit straight away.
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed() < PATIENCE => {
                std::thread::sleep(Duration::from_millis(200));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// For the one Yapfast running from `folder`, as it starts. `true` when files
/// were put back, so the program there now is the one to run instead: a swap
/// was cut off halfway, or the new version's last start never got as far as
/// being kept.
pub fn begin(folder: &Path) -> io::Result<bool> {
    let Some(note_) = noted(folder) else {
        for file in listed(folder)? {
            let _ = remove(&old(&folder.join(file)));
        }
        let _ = fs::remove_dir_all(folder.join(STAGE));
        return Ok(false);
    };
    match note_.state.as_str() {
        "swapping" => restore(folder).map(|()| true),
        "trying" => cut_short(folder).map(|()| true),
        _ => note(folder, "trying", &note_.tag, &note_.files).map(|()| false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// How many more steps of a swap happen before it is cut off.
        static LEFT: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    }

    pub(super) fn cut() {
        LEFT.with(|left| match left.get() {
            Some(0) => panic!("cut off"),
            Some(n) => left.set(Some(n - 1)),
            None => {}
        });
    }

    fn write(folder: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    fn release(folder: &Path, version: &str, files: &[&str]) {
        let listed: String = files
            .iter()
            .chain([&MANIFEST])
            .map(|file| format!("{file}\n"))
            .collect();
        write(folder, &[(MANIFEST, &listed)]);
        for file in files {
            write(folder, &[(file, &format!("{version} {file}"))]);
        }
    }

    fn read(folder: &Path, name: &str) -> Option<String> {
        fs::read_to_string(folder.join(name)).ok()
    }

    /// An installed version 1 with the person's own file, and version 2
    /// unpacked, which drops one file and adds one.
    fn installed() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Yapfast é map");
        let new = folder.join(STAGE).join("new");
        release(&folder, "1", &["yapfast", "helper", "old notes"]);
        write(&folder, &[("mine.txt", "mine")]);
        release(&new, "2", &["yapfast", "helper", "docs/new notes"]);
        (root, folder, new)
    }

    #[test]
    fn a_newer_release_takes_the_place_of_every_file_and_no_other() {
        let (_root, folder, new) = installed();
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        assert_eq!(read(&folder, "yapfast").unwrap(), "2 yapfast");
        assert_eq!(read(&folder, "helper").unwrap(), "2 helper");
        assert_eq!(read(&folder, "docs/new notes").unwrap(), "2 docs/new notes");
        assert_eq!(read(&folder, "old notes"), None);
        assert_eq!(read(&folder, "mine.txt").unwrap(), "mine");
        keep(&folder);
        assert_eq!(read(&folder, "yapfast.old"), None);
        assert_eq!(read(&folder, "old notes.old"), None);
        assert!(!folder.join(STAGE).exists());
    }

    #[test]
    fn a_version_that_does_not_start_is_taken_back_out() {
        let (_root, folder, new) = installed();
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        restore(&folder).unwrap();
        assert_eq!(read(&folder, "yapfast").unwrap(), "1 yapfast");
        assert_eq!(read(&folder, "old notes").unwrap(), "1 old notes");
        assert_eq!(read(&folder, "docs/new notes"), None);
        assert_eq!(read(&folder, "mine.txt").unwrap(), "mine");
    }

    #[test]
    fn a_swap_cut_off_halfway_is_undone_at_the_next_start() {
        let (_root, folder, new) = installed();
        // As left by a program killed after its first two moves.
        let files = vec![
            (true, PathBuf::from("helper")),
            (false, PathBuf::from("docs/new notes")),
            (true, PathBuf::from("yapfast")),
        ];
        note(&folder, "swapping", "v2", &files).unwrap();
        fs::rename(folder.join("helper"), folder.join("helper.old")).unwrap();
        fs::rename(new.join("helper"), folder.join("helper")).unwrap();
        assert!(begin(&folder).unwrap());
        assert_eq!(read(&folder, "helper").unwrap(), "1 helper");
        assert_eq!(read(&folder, "yapfast").unwrap(), "1 yapfast");
        assert_eq!(read(&folder, "helper.old"), None);
    }

    #[test]
    fn a_version_cut_short_twice_is_refused() {
        let (_root, folder, new) = installed();
        for refused_after in [false, true] {
            release(&new, "2", &["yapfast", "helper", "docs/new notes"]);
            apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
            // Its first start, which never gets as far as `keep`.
            assert!(!begin(&folder).unwrap());
            assert!(unproven(&folder));
            assert!(!refused(&folder, "v2"));
            // The start after that.
            assert!(begin(&folder).unwrap());
            assert_eq!(read(&folder, "yapfast").unwrap(), "1 yapfast");
            assert_eq!(refused(&folder, "v2"), refused_after);
            assert!(!unproven(&folder));
        }
    }

    #[test]
    fn a_version_seen_to_fail_is_refused_at_once_and_forgotten_after_a_later_one() {
        let (_root, folder, new) = installed();
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        refuse(&folder).unwrap();
        assert!(refused(&folder, "v2"));
        keep(&folder);
        assert!(!refused(&folder, "v2"));
    }

    #[test]
    fn a_kept_version_stays_at_the_next_start() {
        let (_root, folder, new) = installed();
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        assert!(!begin(&folder).unwrap());
        keep(&folder);
        assert!(!begin(&folder).unwrap());
        assert_eq!(read(&folder, "yapfast").unwrap(), "2 yapfast");
    }

    #[test]
    fn a_swap_cut_off_anywhere_leaves_one_whole_version() {
        for steps in 0.. {
            let (_root, folder, new) = installed();
            // Left by an earlier update, older than what is installed.
            write(&folder, &[("yapfast.old", "0 yapfast"), ("helper.old", "0 helper")]);
            LEFT.set(Some(steps));
            let cut = std::panic::catch_unwind(|| {
                apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
            });
            LEFT.set(None);
            if cut.is_ok() {
                assert!(steps > 6, "only {steps} steps");
                break;
            }
            assert!(begin(&folder).unwrap(), "after {steps} steps");
            for file in ["yapfast", "helper", "old notes"] {
                assert_eq!(read(&folder, file), Some(format!("1 {file}")), "after {steps}");
            }
            assert_eq!(read(&folder, "docs/new notes"), None, "after {steps} steps");
            assert_eq!(read(&folder, "mine.txt").unwrap(), "mine");
        }
    }

    /// The computer is shut down with an update downloaded: the next start
    /// puts it in place, but never half a one, or one that failed here.
    #[test]
    fn a_whole_update_waits_for_the_next_start() {
        let (_root, folder, new) = installed();
        assert_eq!(waiting(&folder), None, "not checked yet");
        ready(&folder, &new, "v2").unwrap();
        assert_eq!(waiting(&folder), Some((new.clone(), "v2".to_owned())));

        // A file the power cut left short, or took.
        for damage in [Some("2"), None] {
            match damage {
                Some(text) => fs::write(new.join("helper"), text).unwrap(),
                None => fs::remove_file(new.join("helper")).unwrap(),
            }
            assert_eq!(waiting(&folder), None);
            fs::write(new.join("helper"), "2 helper").unwrap();
            assert!(waiting(&folder).is_some());
        }
        // So with the list of its files.
        let listed = fs::read_to_string(new.join(MANIFEST)).unwrap();
        fs::write(new.join(MANIFEST), &listed[..listed.len() - 1]).unwrap();
        assert_eq!(waiting(&folder), None);
        fs::write(new.join(MANIFEST), &listed).unwrap();

        // In place it waits no more, and one that failed isn't tried again.
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        assert_eq!(waiting(&folder), None);
        refuse(&folder).unwrap();
        assert_eq!(read(&folder, "yapfast").unwrap(), "1 yapfast");
        release(&new, "2", &["yapfast", "helper", "docs/new notes"]);
        ready(&folder, &new, "v2").unwrap();
        assert_eq!(waiting(&folder), None);
        ready(&folder, &new, "v3").unwrap();
        assert_eq!(waiting(&folder).unwrap().1, "v3");

        // One that isn't used is cleared away as any other leftover.
        fs::remove_file(new.join("helper")).unwrap();
        assert!(!begin(&folder).unwrap());
        assert!(!folder.join(STAGE).exists());
    }

    #[test]
    fn the_next_release_waits_until_this_one_is_kept() {
        let (_root, folder, new) = installed();
        wait_until_kept(&folder);
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        let trial = folder.clone();
        let kept = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            keep(&trial);
        });
        wait_until_kept(&folder);
        assert!(!folder.join(STAGE).exists(), "emptied before the next one");
        write(&folder.join(STAGE).join("new"), &[("yapfast", "3")]);
        kept.join().unwrap();
        assert_eq!(read(&folder, ".yapfast-update/new/yapfast").unwrap(), "3");
    }

    #[cfg(unix)]
    #[test]
    fn a_new_version_that_ends_badly_is_noticed() {
        let (_root, folder, new) = installed();
        apply(&folder, &new, Path::new("yapfast"), "v2").unwrap();
        let shell = |script: &str| {
            std::process::Command::new("sh")
                .args(["-c", script])
                .spawn()
                .unwrap()
        };
        assert!(!watch(&folder, &mut shell("exit 3")));
        assert!(watch(&folder, &mut shell("exit 0")));
        keep(&folder);
        assert!(watch(&folder, &mut shell("sleep 30")));
    }

    #[test]
    fn a_release_missing_a_file_changes_nothing() {
        let (_root, folder, new) = installed();
        fs::remove_file(new.join("helper")).unwrap();
        assert!(apply(&folder, &new, Path::new("yapfast"), "v2").is_err());
        assert_eq!(read(&folder, "yapfast").unwrap(), "1 yapfast");
        assert_eq!(read(&folder, "helper").unwrap(), "1 helper");
    }

    fn tarball(to: &Path, entries: &[(&str, tar::EntryType)]) {
        let file = fs::File::create(to).unwrap();
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            file,
            flate2::Compression::fast(),
        ));
        for (name, kind) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_mode(0o755);
            header.set_size(if kind.is_file() { 2 } else { 0 });
            // Written as given: the builder's own path calls refuse `..`.
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            if kind.is_symlink() {
                header.set_link_name("/etc/passwd").unwrap();
            }
            header.set_cksum();
            let data: &[u8] = if kind.is_file() { b"hi" } else { b"" };
            tar.append(&header, data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn unpacking_keeps_inside_its_folder() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("a.tar.gz");
        let into = root.path().join("new");
        tarball(&archive, &[("top/yapfast", tar::EntryType::Regular)]);
        unpack(&archive, "a.tar.gz", &into).unwrap();
        assert_eq!(read(&into, "yapfast").unwrap(), "hi");
        for bad in [
            ("top/../../out", tar::EntryType::Regular),
            ("/etc/out", tar::EntryType::Regular),
            ("top/link", tar::EntryType::Symlink),
            ("loose", tar::EntryType::Regular),
        ] {
            tarball(&archive, &[bad]);
            let into = root.path().join("bad");
            assert!(unpack(&archive, "a.tar.gz", &into).is_err(), "{}", bad.0);
        }
        assert!(!root.path().join("out").exists());
    }
}
