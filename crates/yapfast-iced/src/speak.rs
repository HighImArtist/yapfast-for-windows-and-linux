//! Reads a message aloud, as Speak Message in its menu asks, with the
//! system's own voice: Speech Dispatcher on Linux, and on Windows the voices
//! its narrator has. In tests and on the private test display nothing
//! sounds.

use std::{
    io::Write as _,
    process::{Child, Command, Stdio},
};

use yapfast_core::{
    application::Action,
    chat::ChatMessage,
    i18n::{self, tr},
};

use crate::app::App;

/// The message being read, until it's done or stopped.
pub struct Speaking {
    pub item: String,
    /// The room it's in, which stops it when left.
    pub room: Option<String>,
    /// The program reading it; none in tests.
    program: Option<Child>,
}

impl Speaking {
    /// Whether it's still being read.
    pub fn goes_on(&mut self) -> bool {
        match &mut self.program {
            Some(program) => matches!(program.try_wait(), Ok(None)),
            None => true,
        }
    }
}

impl Drop for Speaking {
    fn drop(&mut self) {
        let Some(mut program) = self.program.take() else {
            return;
        };
        if matches!(program.try_wait(), Ok(None)) {
            let _ = program.kill();
            // What Speech Dispatcher already took goes on without its client.
            #[cfg(all(unix, not(target_os = "macos")))]
            let _ = speech_dispatcher().arg("--cancel").status();
        }
        let _ = program.wait();
    }
}

/// Whether nothing may sound: in a test, or on the private test display.
fn silent() -> bool {
    cfg!(test) || std::env::var("YAPFAST_FRAMEWORK_ISOLATED_DISPLAY").as_deref() == Ok("1")
}

/// Whether this computer has a voice to read with.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn has_voice() -> bool {
    use std::sync::LazyLock;
    static VOICE: LazyLock<bool> = LazyLock::new(|| {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let client = std::env::split_paths(&path).any(|folder| folder.join("spd-say").is_file());
        // Without a synthesizer of its own it only says so, in a recording.
        let voices = [
            "/usr/lib/speech-dispatcher-modules",
            "/usr/lib64/speech-dispatcher-modules",
            "/usr/libexec/speech-dispatcher-modules",
            "/usr/lib/x86_64-linux-gnu/speech-dispatcher-modules",
        ];
        let voiced = voices
            .iter()
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flatten()
            .flatten()
            .any(|module| {
                let name = module.file_name();
                name.to_str().is_some_and(|name| {
                    name.starts_with("sd_") && !matches!(name, "sd_dummy" | "sd_generic")
                })
            });
        client && voiced
    });
    silent() || *VOICE
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
pub fn has_voice() -> bool {
    silent() || cfg!(windows)
}

/// Speech Dispatcher's client, without the libraries Yapfast was started to
/// find, which are other versions than its own.
#[cfg(all(unix, not(target_os = "macos")))]
fn speech_dispatcher() -> Command {
    let mut command = Command::new("spd-say");
    command
        .args(["--application-name", "yapfast"])
        .env_remove("LD_LIBRARY_PATH")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// The program that reads what it's given, in `language`.
#[cfg(all(unix, not(target_os = "macos")))]
fn reader(language: &str) -> Command {
    let mut command = speech_dispatcher();
    command.args(["--wait", "--pipe-mode", "--language", language]);
    command
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn reader(language: &str) -> Command {
    // Windows' own, by its full path, never one beside Yapfast or on PATH.
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(
        std::path::Path::new(&windows).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    let script = format!(
        "[Console]::InputEncoding = New-Object Text.UTF8Encoding $false; \
         Add-Type -AssemblyName System.Speech; \
         $voice = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
         try {{ $voice.SelectVoiceByHints('NotSet', 'NotSet', 0, '{language}') }} catch {{}}; \
         $voice.Speak([Console]::In.ReadToEnd())"
    );
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Starts reading `message`, of `room`; why not, when that failed.
pub fn start(message: &ChatMessage, room: Option<String>) -> std::io::Result<Speaking> {
    let program = if silent() {
        None
    } else {
        let mut program = reader(i18n::language().code())
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut input) = program.stdin.take() {
            // A line of its own that starts with a space: Speech Dispatcher
            // takes one that starts with "!-!" as options.
            writeln!(input, " {}", words(message))?;
        }
        Some(program)
    };
    Ok(Speaking {
        item: message.item.clone(),
        room,
        program,
    })
}

/// Speak Message, or stopping it while it's this one being read.
pub fn toggle(app: &mut App, item: &str) {
    let was = app.speaking.take();
    if was.is_some_and(|mut was| was.item == item && was.goes_on()) {
        return;
    }
    let state = app.client.state();
    let Some(message) = state.message(item) else {
        return;
    };
    match start(message, state.selected.clone()) {
        Ok(speaking) => app.speaking = Some(speaking),
        Err(error) => {
            let words = i18n::fill(tr("Couldn't speak the message: {}"), &[&error]);
            app.client.dispatch(Action::Notice(words));
        }
    }
}

/// Stops reading once its room is left, its message is gone, or this
/// account deafens itself, as Discord's client does.
pub fn sync(app: &mut App) {
    let Some(speaking) = &mut app.speaking else {
        return;
    };
    let state = app.client.state();
    if state.voice.deafened
        || state.selected != speaking.room
        || state.message(&speaking.item).is_none()
        || !speaking.goes_on()
    {
        app.speaking = None;
    }
}

/// What's read of a message, on one line: who said it, or answered whom,
/// with a spoiler and a custom emoji only named, as Discord's client does.
pub fn words(message: &ChatMessage) -> String {
    let mut body = String::with_capacity(message.body.len());
    for (at, part) in message.body.split("||").enumerate() {
        // Between two marks it's covered; a last one alone is text.
        let covered = at % 2 == 1 && message.body.matches("||").count() > at;
        body.push_str(if covered { tr("Spoiler") } else { part });
    }
    for emoji in &message.emoji {
        let name = emoji.text.trim_matches(':');
        body = body.replace(&emoji.text, &format!("{} {name}", tr("Emoji")));
    }
    let said = match &message.reply {
        Some(reply) => i18n::fill(
            tr("{} replied to {} {}"),
            &[&message.author, &reply.author, &body],
        ),
        None => i18n::fill(tr("{} said {}"), &[&message.author, &body]),
    };
    said.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_read_with_who_said_it_and_its_spoilers_covered() {
        let mut message = ChatMessage {
            author: "Bob".into(),
            body: "the end:\n||he wins|| :wave: a || b".into(),
            ..Default::default()
        };
        message.emoji = vec![yapfast_core::chat::CustomEmoji {
            text: ":wave:".into(),
            id: "7".into(),
            animated: false,
            usable: true,
            picture: String::new(),
        }];
        assert_eq!(
            words(&message),
            "Bob said the end: Spoiler Emoji wave a b"
        );
        message.reply = Some(yapfast_core::chat::Reply {
            author: "Ann".into(),
            ..Default::default()
        });
        message.body = "!-! yes".into();
        assert_eq!(words(&message), "Bob replied to Ann !-! yes");
    }
}
