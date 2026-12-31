//! Files someone saves: addresses that expired, and names without the
//! extension their contents have.

use std::path::{Path, PathBuf};

use anyhow::Result;

/// The parameters that sign an attachment's address and say until when.
const SIGNATURE: [&str; 3] = ["ex", "is", "hm"];

/// The address Discord renews `url`'s signature by, without the size and
/// format asked of its media proxy: only an attachment's on Discord has one.
pub(crate) fn signed(url: &str) -> Option<String> {
    if !crate::api::on_discord(url) {
        return None;
    }
    let (address, query) = url.split_once('?')?;
    let path = address.split_once("://")?.1.split_once('/')?.1;
    let attachment = ["attachments/", "ephemeral-attachments/"]
        .iter()
        .any(|folder| path.starts_with(folder) || path.starts_with(&format!("media/{folder}")));
    let kept: Vec<&str> = parts(query)
        .filter(|(name, _)| ours(name))
        .map(|(_, part)| part)
        .collect();
    (attachment && !kept.is_empty()).then(|| format!("{address}?{}", kept.join("&")))
}

/// Whether `url`'s signature ends before `now`, in seconds since 1970, or so
/// soon after that a download could meet its end.
pub(crate) fn expired(url: &str, now: u64) -> bool {
    const SOON: u64 = 60;
    url.split_once('?')
        .and_then(|(_, query)| parts(query).find(|(name, _)| *name == "ex"))
        .and_then(|(_, part)| u64::from_str_radix(part.strip_prefix("ex=")?, 16).ok())
        .is_some_and(|until| until <= now + SOON)
}

/// `url` with the signature of `renewed`, keeping its host, size and format.
pub(crate) fn renewed(url: &str, renewed: &str) -> Option<String> {
    let (address, query) = url.split_once('?')?;
    let (_, signature) = renewed.split_once('?')?;
    let signature: Vec<&str> = parts(signature)
        .filter(|(name, _)| ours(name))
        .map(|(_, part)| part)
        .collect();
    if signature.len() != SIGNATURE.len() {
        return None;
    }
    let rest = parts(query)
        .filter(|(name, _)| !ours(name))
        .map(|(_, part)| part);
    let query: Vec<&str> = signature.iter().copied().chain(rest).collect();
    Some(format!("{address}?{}", query.join("&")))
}

fn ours(name: &str) -> bool {
    SIGNATURE.contains(&name)
}

/// A query's parts with their names.
fn parts(query: &str) -> impl Iterator<Item = (&str, &str)> {
    query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| (part.split('=').next().unwrap_or(part), part))
}

/// The extensions a file starting with `start` goes by, the usual one first;
/// none when its contents don't say.
fn extensions(start: &[u8]) -> &'static [&'static str] {
    let brand = start
        .get(4..8)
        .filter(|kind| *kind == b"ftyp")
        .and_then(|_| start.get(8..12));
    match (start, brand) {
        ([0x89, b'P', b'N', b'G', ..], _) => &["png", "apng"],
        ([0xff, 0xd8, 0xff, ..], _) => &["jpg", "jpeg", "jfif", "jpe"],
        ([b'G', b'I', b'F', b'8', ..], _) => &["gif"],
        (
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ],
            _,
        ) => &["webp"],
        (
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'A',
                b'V',
                b'E',
                ..,
            ],
            _,
        ) => &["wav"],
        (_, Some(b"avif" | b"avis")) => &["avif"],
        (_, Some(b"heic" | b"heix" | b"mif1")) => &["heic", "heif"],
        (_, Some(b"qt  ")) => &["mov"],
        (_, Some(b"M4A ")) => &["m4a"],
        (_, Some(_)) => &["mp4", "m4v"],
        ([0x1a, 0x45, 0xdf, 0xa3, ..], _) => &["webm", "mkv"],
        ([b'O', b'g', b'g', b'S', ..], _) => &["ogg", "oga", "opus", "ogv"],
        ([b'I', b'D', b'3', ..], _) => &["mp3"],
        ([b'f', b'L', b'a', b'C', ..], _) => &["flac"],
        ([b'%', b'P', b'D', b'F', b'-', ..], _) => &["pdf"],
        _ => &[],
    }
}

/// The extensions of pictures and videos a program opens a file by.
const MEDIA: [&str; 20] = [
    "png", "apng", "jpg", "jpeg", "jfif", "jpe", "gif", "webp", "avif", "heic", "heif", "bmp",
    "svg", "ico", "tif", "tiff", "mp4", "m4v", "mov", "webm",
];

/// Where a file chosen to be saved at `path` goes, whose contents begin with
/// `start`: a name without an extension gets its contents', and so does a
/// `picture`'s whose extension is no picture's, as `render.php` or
/// `cat.jpg_large` name one. None when the name can stay.
pub(crate) fn completed(path: &Path, start: &[u8], picture: bool) -> Option<PathBuf> {
    let wanted = extensions(start).first()?;
    let has = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let fine = match has.as_deref() {
        None | Some("") => false,
        Some(has) => !picture || MEDIA.contains(&has),
    };
    if fine {
        return None;
    }
    let mut name = path.file_name()?.to_owned();
    name.push(format!(".{wanted}"));
    Some(path.with_file_name(name))
}

/// Puts a downloaded file at `path`, over what is there: the person chose
/// that name and was asked. A name completed for them was not asked about, so
/// it leaves another file alone and takes the next free number.
pub(crate) fn place(
    file: tempfile::NamedTempFile,
    path: &Path,
    completed: Option<&Path>,
) -> Result<PathBuf> {
    let Some(completed) = completed else {
        file.persist(path).map_err(|error| error.error)?;
        return Ok(path.to_owned());
    };
    let stem = completed.file_stem().unwrap_or_default().to_string_lossy();
    let extension = completed.extension().unwrap_or_default().to_string_lossy();
    let mut file = file;
    for number in 0..1000 {
        let to = match number {
            0 => completed.to_owned(),
            number => completed.with_file_name(format!("{stem} ({number}).{extension}")),
        };
        match file.persist_noclobber(&to) {
            Ok(_) => return Ok(to),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                file = error.file;
            }
            Err(error) => return Err(error.error.into()),
        }
    }
    Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n0000";
    const JPG: &[u8] = b"\xff\xd8\xff\xe0000000000";

    #[test]
    fn an_attachments_signature_is_renewed_in_place() {
        let url = "https://media.discordapp.net/attachments/1/2/cat.png?ex=10&is=1&hm=ab&width=40&height=30";
        assert_eq!(
            signed(url).as_deref(),
            Some("https://media.discordapp.net/attachments/1/2/cat.png?ex=10&is=1&hm=ab")
        );
        let until = "https://cdn.discordapp.com/attachments/1/2/cat.png?ex=1000";
        assert!(expired(until, 0x1000) && expired(until, 0x1000 - 60));
        assert!(!expired(until, 0x1000 - 61));
        assert_eq!(
            renewed(
                url,
                "https://cdn.discordapp.com/attachments/1/2/cat.png?ex=20&is=2&hm=cd&"
            )
            .as_deref(),
            Some(
                "https://media.discordapp.net/attachments/1/2/cat.png?ex=20&is=2&hm=cd&width=40&height=30"
            )
        );
        assert_eq!(
            renewed(url, "https://cdn.discordapp.com/attachments/1/2/cat.png"),
            None
        );
        // Nothing else has a signature to renew.
        for other in [
            "https://cdn.discordapp.com/avatars/1/2.png?ex=10",
            "https://images-ext-1.discordapp.net/external/ab/https/site/cat.png?width=40",
            "https://cdn.discordapp.com/attachments/1/2/cat.png",
            "https://site.example/attachments/1/2/cat.png?ex=10&is=1&hm=ab",
        ] {
            assert_eq!(signed(other), None, "{other}");
        }
    }

    #[test]
    fn a_name_gets_the_extension_its_contents_have() {
        let named = |name: &str, start: &[u8], picture| {
            completed(Path::new(name), start, picture)
                .map(|path| path.to_string_lossy().into_owned())
        };
        assert_eq!(named("cat", PNG, true).as_deref(), Some("cat.png"));
        assert_eq!(named("cat", PNG, false).as_deref(), Some("cat.png"));
        assert_eq!(
            named("render.php", PNG, true).as_deref(),
            Some("render.php.png")
        );
        assert_eq!(
            named("cat.jpg_large", JPG, true).as_deref(),
            Some("cat.jpg_large.jpg")
        );
        assert_eq!(
            named("clip", b"\0\0\0\x20ftypisom0000", false).as_deref(),
            Some("clip.mp4")
        );
        // Its own stays, and so does a file's whose contents say nothing.
        assert_eq!(named("cat.PNG", PNG, true), None);
        assert_eq!(named("cat.jpeg", JPG, true), None);
        assert_eq!(named("notes.php", PNG, false), None);
        assert_eq!(named("Makefile", b"all: build\n", false), None);
        assert_eq!(named("empty", b"", true), None);
    }

    #[test]
    fn a_completed_name_never_replaces_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = |text: &str| {
            let file = tempfile::NamedTempFile::new_in(folder.path()).unwrap();
            std::fs::write(file.path(), text).unwrap();
            file
        };
        let at = |name: &str| folder.path().join(name);
        std::fs::write(at("cat.png"), "mine").unwrap();
        let saved = place(file("new"), &at("cat"), Some(&at("cat.png"))).unwrap();
        assert_eq!(saved, at("cat (1).png"));
        assert_eq!(std::fs::read_to_string(at("cat.png")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(saved).unwrap(), "new");
        // The name the person chose does: the dialog asked.
        assert_eq!(
            place(file("newer"), &at("cat.png"), None).unwrap(),
            at("cat.png")
        );
        assert_eq!(std::fs::read_to_string(at("cat.png")).unwrap(), "newer");
    }
}
