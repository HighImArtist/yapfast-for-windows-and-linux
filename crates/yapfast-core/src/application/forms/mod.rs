//! Settings pages described as a list of items rather than drawn by a view
//! of their own: AutoMod, Community, Onboarding, Server Widget and Custom
//! Invite Link in a server's settings, Invites and Integrations in a
//! channel's. A page asks Discord through [`DiscordCommand::Rest`] and
//! reads the answers itself, so a new one needs no types in between.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::*;
use crate::chat::RestCall;

mod automod;
mod channel;
mod community;
mod onboarding;
mod widget;

/// One thing a form shows, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormItem {
    Title(String),
    Heading(String),
    Note(String),
    Rule,
    Text {
        key: String,
        placeholder: String,
        value: String,
        enabled: bool,
    },
    Switch {
        key: String,
        label: String,
        description: String,
        on: bool,
        enabled: bool,
    },
    /// One of a list, as a dropdown.
    Choice {
        key: String,
        options: Vec<String>,
        chosen: Option<usize>,
        enabled: bool,
    },
    /// Any of a list, each on or off.
    Checks {
        key: String,
        options: Vec<(String, bool)>,
        enabled: bool,
    },
    Buttons(Vec<FormButton>),
    /// A row: its title over a line of detail, with its buttons at the end.
    Card {
        title: String,
        detail: String,
        buttons: Vec<FormButton>,
        /// What a right click on it offers: each does as a button of the
        /// form would, and one that copies an id shows in Developer Mode.
        menu: Vec<FormButton>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormButton {
    pub key: String,
    pub label: String,
    pub look: FormLook,
    pub enabled: bool,
    /// Text the button copies rather than telling the form.
    pub copy: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormLook {
    Primary,
    Plain,
    Danger,
}

/// Something done on a form, by the key of the item it was done to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormInput {
    Text(String, String),
    Toggle(String),
    Choose(String, usize),
    /// Flips one of a [`FormItem::Checks`].
    Check(String, usize),
    Press(String),
    /// The open question's answers.
    Confirm,
    Cancel,
}

/// A question a form asks before it does something that can't be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormAsk {
    pub title: String,
    pub body: String,
    pub confirm: String,
    key: String,
}

/// What a form's pages know of the server they're in.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// Discord's ids of the server and, for a channel's form, the channel.
    pub guild: String,
    pub channel: Option<String>,
    /// Each channel's id and name in the sidebar's order: the text
    /// channels with forums and announcement channels, and the voice ones.
    pub text: Vec<(String, String)>,
    pub voice: Vec<(String, String)>,
    /// Each role's id and name, highest first, without @everyone.
    pub roles: Vec<(String, String)>,
}

impl Known {
    /// Every channel, text ones first.
    fn channels(&self) -> Vec<(String, String)> {
        self.text.iter().chain(&self.voice).cloned().collect()
    }
}

/// What a page does next with what it was given.
enum Step {
    Stay,
    Ask(FormAsk),
    /// Requests, and the tag their answers come back under.
    Act(String, Vec<RestCall>),
}

/// A page of a form: what it asks Discord for, what it shows, and what it
/// does with what's done on it.
trait Sheet {
    fn load(&self, known: &Known) -> Vec<RestCall>;
    fn loaded(&mut self, answers: &[Value], known: &Known);
    fn items(&self, known: &Known) -> Vec<FormItem>;
    fn input(&mut self, input: &FormInput, known: &Known) -> Step;
    /// The open question was answered yes.
    fn confirmed(&mut self, _key: &str, _known: &Known) -> Step {
        Step::Stay
    }
    /// Discord's answers to an [`Step::Act`].
    fn acted(&mut self, _tag: &str, _answers: &[Value], _known: &Known) {}
    /// Whether the draft differs from what Discord has.
    fn changed(&self) -> bool {
        false
    }
    fn problem(&self) -> Option<String> {
        None
    }
    fn save(&self, _known: &Known) -> Vec<RestCall> {
        vec![]
    }
    fn saved(&mut self, _answers: &[Value], _known: &Known) {}
    fn reset(&mut self) {}
}

/// Which page a form is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormKind {
    AutoMod,
    Community,
    Onboarding,
    Widget,
    Vanity,
    Invites,
    Webhooks,
}

#[derive(Clone, Debug)]
enum Pages {
    AutoMod(automod::AutoMod),
    Community(community::Community),
    Onboarding(onboarding::Onboarding),
    Widget(widget::Widget),
    Vanity(widget::Vanity),
    Invites(channel::Invites),
    Webhooks(channel::Webhooks),
}

macro_rules! each {
    ($pages:expr, $page:ident => $body:expr) => {
        match $pages {
            Pages::AutoMod($page) => $body,
            Pages::Community($page) => $body,
            Pages::Onboarding($page) => $body,
            Pages::Widget($page) => $body,
            Pages::Vanity($page) => $body,
            Pages::Invites($page) => $body,
            Pages::Webhooks($page) => $body,
        }
    };
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Waiting {
    Load,
    Save,
    Act(String),
}

static TICKET: AtomicU64 = AtomicU64::new(1);

/// A settings page built from items, while it's open.
#[derive(Clone, Debug)]
pub struct Form {
    pub kind: FormKind,
    pages: Pages,
    /// What it shows, made again after each thing done on it.
    pub items: Vec<FormItem>,
    pub ask: Option<FormAsk>,
    /// Discord has sent the page.
    pub loaded: bool,
    /// A request is out.
    pub busy: bool,
    pub error: Option<String>,
    ticket: u64,
    waiting: Option<Waiting>,
}

impl Form {
    /// The page, and the requests that fetch it.
    pub(super) fn open(kind: FormKind, known: &Known) -> (Self, Vec<Effect>) {
        let pages = match kind {
            FormKind::AutoMod => Pages::AutoMod(Default::default()),
            FormKind::Community => Pages::Community(Default::default()),
            FormKind::Onboarding => Pages::Onboarding(Default::default()),
            FormKind::Widget => Pages::Widget(Default::default()),
            FormKind::Vanity => Pages::Vanity(Default::default()),
            FormKind::Invites => Pages::Invites(Default::default()),
            FormKind::Webhooks => Pages::Webhooks(Default::default()),
        };
        let mut form = Self {
            kind,
            pages,
            items: vec![],
            ask: None,
            loaded: false,
            busy: false,
            error: None,
            ticket: 0,
            waiting: None,
        };
        let calls = each!(&form.pages, page => page.load(known));
        let effects = form.send(Waiting::Load, calls);
        (form, effects)
    }

    /// Whether the draft differs from what Discord has.
    pub fn changed(&self) -> bool {
        self.loaded && each!(&self.pages, page => page.changed())
    }

    /// Why the draft can't be saved as it is.
    pub fn problem(&self) -> Option<String> {
        if !self.changed() {
            return None;
        }
        each!(&self.pages, page => page.problem())
    }

    /// A save is out.
    pub fn saving(&self) -> bool {
        self.waiting == Some(Waiting::Save)
    }

    fn refresh(&mut self, known: &Known) {
        self.items = if self.loaded {
            each!(&self.pages, page => page.items(known))
        } else {
            vec![]
        };
    }

    fn send(&mut self, waiting: Waiting, calls: Vec<RestCall>) -> Vec<Effect> {
        if calls.is_empty() {
            return vec![];
        }
        self.ticket = TICKET.fetch_add(1, Ordering::Relaxed);
        self.waiting = Some(waiting);
        self.busy = true;
        self.error = None;
        vec![Effect::Backend(Command::Discord(DiscordCommand::Rest {
            ticket: self.ticket,
            calls,
        }))]
    }

    pub(super) fn input(&mut self, input: FormInput, known: &Known) -> Vec<Effect> {
        if !self.loaded || self.busy {
            return vec![];
        }
        let step = match input {
            FormInput::Cancel => {
                self.ask = None;
                Step::Stay
            }
            FormInput::Confirm => match self.ask.take() {
                Some(ask) => each!(&mut self.pages, page => page.confirmed(&ask.key, known)),
                None => Step::Stay,
            },
            input => each!(&mut self.pages, page => page.input(&input, known)),
        };
        self.error = None;
        let effects = match step {
            Step::Stay => vec![],
            Step::Ask(ask) => {
                self.ask = Some(ask);
                vec![]
            }
            Step::Act(tag, calls) => self.send(Waiting::Act(tag), calls),
        };
        self.refresh(known);
        effects
    }

    pub(super) fn save(&mut self, known: &Known) -> Vec<Effect> {
        if self.busy || !self.changed() || self.problem().is_some() {
            return vec![];
        }
        let calls = each!(&self.pages, page => page.save(known));
        let effects = self.send(Waiting::Save, calls);
        self.refresh(known);
        effects
    }

    pub(super) fn reset(&mut self, known: &Known) {
        if self.busy {
            return;
        }
        each!(&mut self.pages, page => page.reset());
        self.error = None;
        self.refresh(known);
    }

    /// Takes Discord's answers, if `ticket` is this form's. Whether it was.
    pub(super) fn done(
        &mut self,
        ticket: u64,
        result: Result<Vec<Value>, String>,
        known: &Known,
    ) -> bool {
        if self.ticket != ticket {
            return false;
        }
        let Some(waiting) = self.waiting.take() else {
            return false;
        };
        self.busy = false;
        match result {
            Ok(answers) => match waiting {
                Waiting::Load => {
                    each!(&mut self.pages, page => page.loaded(&answers, known));
                    self.loaded = true;
                }
                Waiting::Save => each!(&mut self.pages, page => page.saved(&answers, known)),
                Waiting::Act(tag) => {
                    each!(&mut self.pages, page => page.acted(&tag, &answers, known));
                }
            },
            Err(error) => self.error = Some(error),
        }
        self.refresh(known);
        true
    }
}

impl Application {
    /// What a form's pages know of a server, and of the channel a
    /// channel's form is for.
    pub(super) fn form_known(&self, server: &str, room: Option<&str>) -> Known {
        let mut known = Known {
            guild: discord::parse_server(server).unwrap_or_default().to_owned(),
            channel: room
                .and_then(discord::parse_room)
                .map(|(_, channel)| channel.to_owned()),
            ..Known::default()
        };
        #[cfg(feature = "discord")]
        if let Some((place, _, _)) = self.discord_place(server) {
            let listed = |channels: &[yapfast_discord::ready::Channel]| {
                let mut found: Vec<_> = channels.iter().collect();
                found.sort_by_key(|channel| (channel.position, channel.id.clone()));
                found
                    .into_iter()
                    .map(|channel| (channel.id.clone(), channel.name.clone()))
                    .collect::<Vec<_>>()
            };
            known.text = listed(&place.text_channels);
            known.voice = listed(&place.voice_channels);
            let mut roles: Vec<_> = place
                .role_names
                .iter()
                .filter(|(id, _)| **id != known.guild)
                .map(|(id, name)| {
                    let position = place.role_positions.get(id).copied().unwrap_or_default();
                    (position, id.clone(), name.clone())
                })
                .collect();
            roles.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            known.roles = roles.into_iter().map(|(_, id, name)| (id, name)).collect();
        }
        known
    }

    /// The server and room of the form that's open: a channel's first, as
    /// its settings open over a server's.
    fn form_place(&self) -> Option<(String, Option<String>)> {
        if let Some(screen) = &self.state.channel_settings
            && screen.form.is_some()
        {
            return Some((screen.server.clone(), Some(screen.room.clone())));
        }
        let settings = self.state.server_settings.as_ref()?;
        matches!(settings.page, Some(SettingsPage::Form(_)))
            .then(|| (settings.server.clone(), None))
    }

    fn form_mut(&mut self, channel: bool) -> Option<&mut Form> {
        if channel {
            return self.state.channel_settings.as_mut()?.form.as_mut();
        }
        match &mut self.state.server_settings.as_mut()?.page {
            Some(SettingsPage::Form(form)) => Some(form),
            _ => None,
        }
    }

    /// Something done on the open form.
    pub(super) fn form_input(&mut self, input: FormInput) -> Vec<Effect> {
        let Some((server, room)) = self.form_place() else {
            return vec![];
        };
        let known = self.form_known(&server, room.as_deref());
        match self.form_mut(room.is_some()) {
            Some(form) => form.input(input, &known),
            None => vec![],
        }
    }

    /// Saves the form in a server's settings, from their bar.
    pub(super) fn save_form(&mut self) -> Vec<Effect> {
        let Some(server) = self
            .state
            .server_settings
            .as_ref()
            .map(|settings| settings.server.clone())
        else {
            return vec![];
        };
        let known = self.form_known(&server, None);
        let Some(form) = self.form_mut(false) else {
            return vec![];
        };
        let effects = form.save(&known);
        let saving = form.saving();
        if let Some(settings) = self.state.server_settings.as_mut() {
            settings.saving = saving;
        }
        effects
    }

    /// Puts the form in a server's settings back as Discord has it.
    pub(super) fn reset_form(&mut self) {
        let Some(server) = self
            .state
            .server_settings
            .as_ref()
            .map(|settings| settings.server.clone())
        else {
            return;
        };
        let known = self.form_known(&server, None);
        if let Some(form) = self.form_mut(false) {
            form.reset(&known);
        }
    }

    /// Discord's answers to a form's requests.
    pub(super) fn form_done(&mut self, ticket: u64, result: Result<Vec<Value>, String>) {
        let mut result = Some(result);
        if let Some(screen) = &self.state.channel_settings
            && screen.form.is_some()
        {
            let known = self.form_known(&screen.server.clone(), Some(&screen.room.clone()));
            if let Some(form) = self.form_mut(true)
                && form.ticket == ticket
                && let Some(result) = result.take()
            {
                form.done(ticket, result, &known);
                return;
            }
        }
        let Some(server) = self
            .state
            .server_settings
            .as_ref()
            .map(|settings| settings.server.clone())
        else {
            return;
        };
        let known = self.form_known(&server, None);
        let Some(form) = self.form_mut(false) else {
            return;
        };
        if let Some(result) = result.take()
            && form.done(ticket, result, &known)
            && let Some(settings) = self.state.server_settings.as_mut()
        {
            settings.saving = false;
        }
    }
}

// What the pages are made of.

fn title(words: &str) -> FormItem {
    FormItem::Title(words.to_owned())
}

fn heading(words: &str) -> FormItem {
    FormItem::Heading(words.to_owned())
}

fn note(words: impl Into<String>) -> FormItem {
    FormItem::Note(words.into())
}

fn entry(key: impl Into<String>, placeholder: &str, value: &str) -> FormItem {
    FormItem::Text {
        key: key.into(),
        placeholder: placeholder.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

fn switch(key: impl Into<String>, label: &str, description: &str, on: bool) -> FormItem {
    FormItem::Switch {
        key: key.into(),
        label: label.to_owned(),
        description: description.to_owned(),
        on,
        enabled: true,
    }
}

fn choice(key: &str, options: Vec<String>, chosen: Option<usize>) -> FormItem {
    FormItem::Choice {
        key: key.to_owned(),
        options,
        chosen,
        enabled: true,
    }
}

/// The places of `listed` as chips, those in `on` lit.
fn checks(key: &str, listed: &[(String, String)], on: &[String], mark: &str) -> FormItem {
    FormItem::Checks {
        key: key.to_owned(),
        options: listed
            .iter()
            .map(|(id, name)| (format!("{mark}{name}"), on.contains(id)))
            .collect(),
        enabled: true,
    }
}

fn button(key: impl Into<String>, label: &str, look: FormLook) -> FormButton {
    FormButton {
        key: key.into(),
        label: label.to_owned(),
        look,
        enabled: true,
        copy: None,
    }
}

fn copy(label: &str, text: impl Into<String>) -> FormButton {
    FormButton {
        key: String::new(),
        label: label.to_owned(),
        look: FormLook::Plain,
        enabled: true,
        copy: Some(text.into()),
    }
}

fn ask(key: impl Into<String>, title: &str, body: impl Into<String>, confirm: &str) -> Step {
    Step::Ask(FormAsk {
        title: title.to_owned(),
        body: body.into(),
        confirm: confirm.to_owned(),
        key: key.into(),
    })
}

/// Each channel's name as a dropdown lists it.
fn channel_names(listed: &[(String, String)]) -> Vec<String> {
    listed.iter().map(|(_, name)| format!("#{name}")).collect()
}

fn position(listed: &[(String, String)], id: Option<&str>) -> Option<usize> {
    let id = id?;
    listed.iter().position(|(known, _)| known == id)
}

/// Puts `id` in the list, or takes it out.
fn flip(list: &mut Vec<String>, id: &str) {
    match list.iter().position(|known| known == id) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(id.to_owned()),
    }
}

fn words(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn ids(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn capped(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// An id for something Discord hasn't made yet, shaped like its own, as
/// its client makes one for a new onboarding question.
fn fresh_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default();
    let stamp = now.saturating_sub(1_420_070_400_000) << 22;
    (stamp | (NEXT.fetch_add(1, Ordering::Relaxed) & 0xFFF)).to_string()
}
