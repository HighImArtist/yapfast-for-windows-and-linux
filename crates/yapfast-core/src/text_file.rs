//! Text files somebody sent, such as Discord's own `message.txt` for a long
//! message: which files are text, and the start of one as its card shows it.
//! What's in one is only ever text: no Markdown, links or mentions.

use std::sync::Arc;

/// The most of a file that's downloaded to show it.
pub const START: usize = 64 * 1024;

/// The most characters of one line shown; the rest is in the saved file.
const LINE: usize = 2000;

/// The start of a text file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextStart {
    pub text: Arc<str>,
    /// Whether this is all of it, so it can be copied whole.
    pub whole: bool,
}

/// A text file on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextFile {
    Loading,
    Read(TextStart),
    /// It couldn't be downloaded, or isn't text after all.
    Unreadable,
}

/// Extensions of files that are text, as Discord's clients preview them.
const TEXT: &str = " txt log md markdown json jsonc json5 js mjs cjs ts tsx jsx py pyw rs c h cc cpp \
    cxx hpp cs java kt kts go rb php css scss sass less html htm xhtml xml yml yaml toml ini cfg conf \
    config properties sh bash zsh fish ps1 psm1 bat cmd sql csv tsv lua diff patch swift dart scala \
    groovy gradle pl r jl hs ex exs erl clj vim tex srt vtt nfo reg asm s glsl hlsl wgsl vue svelte \
    graphql proto cmake mk nix service desktop editorconfig gitignore env ";

/// Whether a file of this name is shown as text.
pub fn is_text(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, end)| {
        !end.is_empty()
            && !end.contains(char::is_whitespace)
            && TEXT.contains(&format!(" {} ", end.to_ascii_lowercase()))
    })
}

/// Reads the first bytes of a file as text; `whole` when they're all of it.
/// None when it isn't text.
pub fn read(bytes: &[u8], whole: bool) -> Option<TextStart> {
    let text = decode(bytes, whole)?;
    let mut cut = false;
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let end = line.char_indices().nth(LINE).map(|(at, _)| at);
        cut |= end.is_some();
        // A tab lines up in columns only in an editor, and other control
        // characters show nothing.
        for c in line[..end.unwrap_or(line.len())].chars() {
            match c {
                '\t' => out.push_str("    "),
                c if c.is_control() => {}
                c => out.push(c),
            }
        }
        if end.is_some() {
            out.push('…');
        }
    }
    Some(TextStart {
        text: out.into(),
        whole: whole && !cut,
    })
}

fn decode(bytes: &[u8], whole: bool) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|pair| unit([pair[0], pair[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    };
    // Windows' Notepad and PowerShell write these marks first.
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return Some(wide(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return Some(wide(rest, u16::from_be_bytes));
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_owned()),
        // The part downloaded may end inside a character.
        Err(error) if !whole && error.error_len().is_none() => {
            Some(String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned())
        }
        // An older program's, one byte a character.
        Err(_) => Some(bytes.iter().map(|&byte| char::from(byte)).collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_go_by_their_names() {
        for name in ["message.txt", "Latest.LOG", "a.b.json", "main.rs", ".gitignore"] {
            assert!(is_text(name), "{name}");
        }
        for name in ["photo.png", "setup.exe", "txt", "notes.", "a. txt", "archive.zip", "a.js py"] {
            assert!(!is_text(name), "{name}");
        }
    }

    #[test]
    fn reads_the_encodings_windows_writes() {
        let text = |bytes: &[u8]| read(bytes, true).map(|start| start.text.to_string());
        assert_eq!(text(b"one\r\ntwo\n").as_deref(), Some("one\ntwo"));
        assert_eq!(text(b"\xef\xbb\xbfh\xc3\xa9").as_deref(), Some("hé"));
        assert_eq!(text(b"\xff\xfeh\0\xe9\0").as_deref(), Some("hé"));
        assert_eq!(text(b"\xfe\xff\0h\0\xe9").as_deref(), Some("hé"));
        assert_eq!(text(b"h\xe9").as_deref(), Some("hé"), "one byte a character");
        assert_eq!(text(b"MZ\0\x01"), None, "a program named .txt");
        assert_eq!(text(b"a\tb\x1b[31mc").as_deref(), Some("a    b[31mc"));
        assert_eq!(text(b"").as_deref(), Some(""));
    }

    #[test]
    fn a_part_ends_at_a_whole_character_and_long_lines_are_cut() {
        let part = read("één".as_bytes().split_at(1).0, false).unwrap();
        assert_eq!((&*part.text, part.whole), ("", false));
        let long = read("a".repeat(LINE + 5).as_bytes(), true).unwrap();
        assert_eq!(long.text.chars().count(), LINE + 1);
        assert!(!long.whole, "so it isn't copied as if it were");
    }
}
