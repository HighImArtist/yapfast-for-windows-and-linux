//! AutoMod in a server's settings: its rules by what triggers them, and
//! the editor of one.

use serde_json::{Value, json};

use super::*;

/// Each kind of rule Discord's client offers: its trigger type, name,
/// what it does, and how many a server may have.
const KINDS: [(u8, &str, &str, usize); 5] = [
    (
        5,
        "Block Mention Spam",
        "Blocks messages that mention more members and roles than you allow.",
        1,
    ),
    (
        3,
        "Block Suspected Spam Content",
        "Blocks messages Discord suspects to be spam.",
        1,
    ),
    (
        4,
        "Block Commonly Flagged Words",
        "Blocks words from Discord's own lists.",
        1,
    ),
    (
        1,
        "Block Custom Words",
        "Blocks the words, phrases and patterns you choose.",
        6,
    ),
    (
        6,
        "Block Words in Member Profile Names",
        "Blocks members whose names contain the words you choose.",
        1,
    ),
];
/// Discord's word lists, in the order of their numbers from 1.
const PRESETS: [(&str, &str); 3] = [
    ("Severe Profanity", "Swearing and cursing."),
    ("Sexual Content", "Sexually explicit words."),
    ("Insults and Slurs", "Words meant to hurt people."),
];
const TIMEOUTS: [(u64, &str); 6] = [
    (60, "60 seconds"),
    (300, "5 minutes"),
    (600, "10 minutes"),
    (3600, "1 hour"),
    (86400, "1 day"),
    (604_800, "1 week"),
];
const NAME_LIMIT: usize = 100;
const MESSAGE_LIMIT: usize = 150;
const PATTERNS_MOST: usize = 10;
const EXEMPT_ROLES_MOST: usize = 20;
const EXEMPT_CHANNELS_MOST: usize = 50;

fn kind_name(kind: u8) -> &'static str {
    KINDS
        .iter()
        .find(|known| known.0 == kind)
        .map_or("AutoMod Rule", |known| known.1)
}

/// The words of a list a field holds, separated by commas or new lines.
fn listed(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn joined(value: &Value) -> String {
    ids(value).join(", ")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Rule {
    id: String,
    name: String,
    enabled: bool,
    /// Discord's trigger type.
    kind: u8,
    words: String,
    patterns: Vec<String>,
    allowed: String,
    presets: [bool; 3],
    mentions: String,
    raid: bool,
    block: bool,
    block_message: String,
    alerts: bool,
    alert_channel: Option<String>,
    timeout: bool,
    timeout_seconds: u64,
    /// Block Member Interactions, a profile rule's.
    quarantine: bool,
    exempt_roles: Vec<String>,
    exempt_channels: Vec<String>,
}

impl Rule {
    fn new(kind: u8) -> Self {
        Self {
            name: kind_name(kind).to_owned(),
            enabled: true,
            kind,
            presets: [true; 3],
            mentions: "20".to_owned(),
            raid: true,
            block: kind != 6,
            quarantine: kind == 6,
            timeout_seconds: 60,
            ..Self::default()
        }
    }

    fn of(value: &Value) -> Self {
        let meta = &value["trigger_metadata"];
        let mut rule = Self {
            id: words(&value["id"]),
            name: words(&value["name"]),
            enabled: value["enabled"].as_bool().unwrap_or(false),
            kind: value["trigger_type"]
                .as_u64()
                .and_then(|kind| u8::try_from(kind).ok())
                .unwrap_or_default(),
            words: joined(&meta["keyword_filter"]),
            patterns: ids(&meta["regex_patterns"]),
            allowed: joined(&meta["allow_list"]),
            mentions: meta["mention_total_limit"]
                .as_u64()
                .map(|limit| limit.to_string())
                .unwrap_or_else(|| "20".to_owned()),
            raid: meta["mention_raid_protection_enabled"]
                .as_bool()
                .unwrap_or(false),
            timeout_seconds: 60,
            exempt_roles: ids(&value["exempt_roles"]),
            exempt_channels: ids(&value["exempt_channels"]),
            ..Self::default()
        };
        for preset in meta["presets"].as_array().into_iter().flatten() {
            if let Some(slot) = preset
                .as_u64()
                .and_then(|number| number.checked_sub(1))
                .and_then(|at| rule.presets.get_mut(at as usize))
            {
                *slot = true;
            }
        }
        for action in value["actions"].as_array().into_iter().flatten() {
            let meta = &action["metadata"];
            match action["type"].as_u64() {
                Some(1) => {
                    rule.block = true;
                    rule.block_message = words(&meta["custom_message"]);
                }
                Some(2) => {
                    rule.alerts = true;
                    rule.alert_channel = meta["channel_id"].as_str().map(str::to_owned);
                }
                Some(3) => {
                    rule.timeout = true;
                    rule.timeout_seconds = meta["duration_seconds"].as_u64().unwrap_or(60);
                }
                Some(4) => rule.quarantine = true,
                _ => {}
            }
        }
        rule
    }

    fn timeouts(&self) -> bool {
        matches!(self.kind, 1 | 5)
    }

    fn actions(&self) -> Vec<Value> {
        let mut actions = vec![];
        if self.block && self.kind != 6 {
            let message = self.block_message.trim();
            actions.push(if message.is_empty() {
                json!({"type": 1, "metadata": {}})
            } else {
                json!({"type": 1, "metadata": {"custom_message": message}})
            });
        }
        if self.alerts
            && let Some(channel) = &self.alert_channel
        {
            actions.push(json!({"type": 2, "metadata": {"channel_id": channel}}));
        }
        if self.timeout && self.timeouts() {
            actions.push(
                json!({"type": 3, "metadata": {"duration_seconds": self.timeout_seconds}}),
            );
        }
        if self.quarantine && self.kind == 6 {
            actions.push(json!({"type": 4, "metadata": {}}));
        }
        actions
    }

    /// The rule as Discord takes it; a new one names its trigger.
    fn body(&self, new: bool) -> Value {
        let mut meta = json!({});
        match self.kind {
            1 | 6 => {
                meta["keyword_filter"] = json!(listed(&self.words));
                meta["regex_patterns"] = json!(
                    self.patterns
                        .iter()
                        .map(|pattern| pattern.trim())
                        .filter(|pattern| !pattern.is_empty())
                        .collect::<Vec<_>>()
                );
                meta["allow_list"] = json!(listed(&self.allowed));
            }
            4 => {
                meta["presets"] = json!(
                    (1..=3u8)
                        .filter(|number| self.presets[usize::from(*number) - 1])
                        .collect::<Vec<_>>()
                );
                meta["allow_list"] = json!(listed(&self.allowed));
            }
            5 => {
                meta["mention_total_limit"] = json!(self.mentions.trim().parse::<u32>().unwrap_or(20));
                meta["mention_raid_protection_enabled"] = json!(self.raid);
            }
            _ => {}
        }
        let mut body = json!({
            "name": self.name.trim(),
            "event_type": if self.kind == 6 { 2 } else { 1 },
            "trigger_metadata": meta,
            "actions": self.actions(),
            "enabled": self.enabled,
            "exempt_roles": self.exempt_roles,
            "exempt_channels": if self.kind == 6 { vec![] } else { self.exempt_channels.clone() },
        });
        if new {
            body["trigger_type"] = json!(self.kind);
        }
        body
    }

    fn summary(&self) -> String {
        let mut does = vec![];
        if self.block {
            does.push("blocks the message");
        }
        if self.quarantine {
            does.push("blocks the member's interactions");
        }
        if self.alerts {
            does.push("sends an alert");
        }
        if self.timeout {
            does.push("times the member out");
        }
        let state = if self.enabled { "On" } else { "Off" };
        if does.is_empty() {
            state.to_owned()
        } else {
            format!("{state} · {}", does.join(", "))
        }
    }

    fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("Give the rule a name.".into());
        }
        match self.kind {
            1 | 6 => {
                let patterns = self.patterns.iter().any(|pattern| !pattern.trim().is_empty());
                if listed(&self.words).is_empty() && !patterns {
                    return Some("Add at least one word or pattern.".into());
                }
            }
            4 => {
                if !self.presets.contains(&true) {
                    return Some("Choose at least one word list.".into());
                }
            }
            5 => {
                if !self
                    .mentions
                    .trim()
                    .parse::<u32>()
                    .is_ok_and(|limit| (1..=50).contains(&limit))
                {
                    return Some("The mention limit is a number from 1 to 50.".into());
                }
            }
            _ => {}
        }
        if self.alerts && self.alert_channel.is_none() {
            return Some("Choose a channel for the alerts.".into());
        }
        if self.actions().is_empty() {
            return Some("Choose at least one response.".into());
        }
        None
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct AutoMod {
    rules: Vec<Rule>,
    /// The rule in the editor: the id of the one it edits, none for a new
    /// one, and the draft.
    editing: Option<(Option<String>, Rule)>,
}

impl AutoMod {
    fn rule(&self, id: &str) -> Option<&Rule> {
        self.rules.iter().find(|rule| rule.id == id)
    }

    fn path(known: &Known) -> String {
        format!("/guilds/{}/auto-moderation/rules", known.guild)
    }

    fn list(&self) -> Vec<FormItem> {
        let mut items = vec![
            title("AutoMod"),
            note(
                "Rules that check messages and member names before anyone sees them, and what \
                 happens to the ones they catch.",
            ),
        ];
        let card = |rule: &Rule, edits: bool| {
            let mut buttons = vec![];
            if edits {
                buttons.push(button(format!("edit:{}", rule.id), "Edit", FormLook::Plain));
            }
            buttons.push(button(
                format!("flip:{}", rule.id),
                if rule.enabled { "Turn Off" } else { "Turn On" },
                FormLook::Plain,
            ));
            buttons.push(button(
                format!("delete:{}", rule.id),
                "Delete",
                FormLook::Danger,
            ));
            let mut menu = vec![];
            if edits {
                menu.push(button(
                    format!("edit:{}", rule.id),
                    "Edit Rule",
                    FormLook::Plain,
                ));
            }
            menu.push(button(
                format!("delete:{}", rule.id),
                "Delete Rule",
                FormLook::Plain,
            ));
            menu.push(copy("Copy AutoMod Rule ID", rule.id.as_str()));
            FormItem::Card {
                title: rule.name.clone(),
                detail: rule.summary(),
                buttons,
                menu,
            }
        };
        for (kind, name, about, most) in KINDS {
            items.push(FormItem::Rule);
            items.push(heading(&name.to_uppercase()));
            items.push(note(about));
            let mut count = 0;
            for rule in self.rules.iter().filter(|rule| rule.kind == kind) {
                count += 1;
                items.push(card(rule, true));
            }
            if count < most {
                items.push(FormItem::Buttons(vec![button(
                    format!("new:{kind}"),
                    if most == 1 { "Set Up" } else { "Create Rule" },
                    FormLook::Primary,
                )]));
            }
        }
        let others: Vec<_> = self
            .rules
            .iter()
            .filter(|rule| KINDS.iter().all(|known| known.0 != rule.kind))
            .collect();
        if !others.is_empty() {
            items.push(FormItem::Rule);
            items.push(heading("OTHER RULES"));
            items.extend(others.into_iter().map(|rule| card(rule, false)));
        }
        items
    }

    fn editor(&self, existing: bool, rule: &Rule, known: &Known) -> Vec<FormItem> {
        let mut items = vec![
            FormItem::Buttons(vec![button("back", "Back to Rules", FormLook::Plain)]),
            title(kind_name(rule.kind)),
            heading("RULE NAME"),
            entry("name", "Rule name", &rule.name),
            switch("enabled", "Rule is on", "", rule.enabled),
            FormItem::Rule,
        ];
        match rule.kind {
            1 | 6 => {
                items.push(heading("WORDS"));
                items.push(note(
                    "Separate words and phrases with a comma. A * at the start or end of a word \
                     matches any letters there.",
                ));
                items.push(entry("words", "bad, *worse*, the worst", &rule.words));
                items.push(heading("REGEX PATTERNS"));
                for (at, pattern) in rule.patterns.iter().enumerate() {
                    items.push(entry(format!("pattern:{at}"), "A pattern", pattern));
                }
                if rule.patterns.len() < PATTERNS_MOST {
                    items.push(entry(
                        format!("pattern:{}", rule.patterns.len()),
                        "Add a pattern",
                        "",
                    ));
                }
                items.push(heading("ALLOWED WORDS"));
                items.push(entry("allowed", "Words this rule lets through", &rule.allowed));
            }
            4 => {
                items.push(heading("WORD LISTS"));
                for (at, (name, about)) in PRESETS.into_iter().enumerate() {
                    items.push(switch(format!("preset:{at}"), name, about, rule.presets[at]));
                }
                items.push(heading("ALLOWED WORDS"));
                items.push(entry("allowed", "Words this rule lets through", &rule.allowed));
            }
            5 => {
                items.push(heading("MENTION LIMIT"));
                items.push(note(
                    "How many different members and roles one message may mention, from 1 to 50.",
                ));
                items.push(entry("mentions", "20", &rule.mentions));
                items.push(switch(
                    "raid",
                    "Mention raid protection",
                    "Lets Discord catch a wave of mention spam across the server.",
                    rule.raid,
                ));
            }
            _ => items.push(note("Discord decides what counts as spam.")),
        }
        items.push(FormItem::Rule);
        items.push(heading("RESPONSE"));
        if rule.kind == 6 {
            items.push(switch(
                "quarantine",
                "Block member interactions",
                "The member can't write, react or join voice until their name changes.",
                rule.quarantine,
            ));
        } else {
            items.push(switch(
                "block",
                "Block the message",
                "The message isn't sent.",
                rule.block,
            ));
            if rule.block {
                items.push(entry(
                    "block-message",
                    "What the member is told (optional)",
                    &rule.block_message,
                ));
            }
        }
        items.push(switch(
            "alerts",
            "Send an alert",
            "A message about it goes to a channel you choose.",
            rule.alerts,
        ));
        if rule.alerts {
            items.push(choice(
                "alert-channel",
                channel_names(&known.text),
                position(&known.text, rule.alert_channel.as_deref()),
            ));
        }
        if rule.timeouts() {
            items.push(switch(
                "timeout",
                "Time the member out",
                "They can't write or join voice for a while.",
                rule.timeout,
            ));
            if rule.timeout {
                items.push(choice(
                    "timeout-time",
                    TIMEOUTS.iter().map(|known| known.1.to_owned()).collect(),
                    TIMEOUTS
                        .iter()
                        .position(|known| known.0 == rule.timeout_seconds),
                ));
            }
        }
        items.push(FormItem::Rule);
        items.push(heading("ROLES IT SKIPS"));
        items.push(checks("exempt-role", &known.roles, &rule.exempt_roles, "@"));
        if rule.kind != 6 {
            items.push(heading("CHANNELS IT SKIPS"));
            items.push(checks(
                "exempt-channel",
                &known.channels(),
                &rule.exempt_channels,
                "#",
            ));
        }
        if existing {
            items.push(FormItem::Rule);
            items.push(FormItem::Buttons(vec![button(
                "delete-open",
                "Delete Rule",
                FormLook::Danger,
            )]));
        }
        items
    }

    fn ask_delete(&self, id: &str) -> Step {
        let Some(rule) = self.rule(id) else {
            return Step::Stay;
        };
        ask(
            format!("delete:{id}"),
            "Delete Rule",
            format!(
                "Are you sure you want to delete the rule {}? This can't be undone.",
                rule.name
            ),
            "Delete",
        )
    }
}

impl Sheet for AutoMod {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::get(Self::path(known))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        self.rules = answers
            .first()
            .and_then(Value::as_array)
            .map(|rules| rules.iter().map(Rule::of).collect())
            .unwrap_or_default();
        self.editing = None;
    }

    fn items(&self, known: &Known) -> Vec<FormItem> {
        match &self.editing {
            Some((id, rule)) => self.editor(id.is_some(), rule, known),
            None => self.list(),
        }
    }

    fn input(&mut self, input: &FormInput, known: &Known) -> Step {
        let Some((editing, rule)) = &mut self.editing else {
            let FormInput::Press(key) = input else {
                return Step::Stay;
            };
            let Some((verb, what)) = key.split_once(':') else {
                return Step::Stay;
            };
            match verb {
                "new" => {
                    if let Ok(kind) = what.parse::<u8>()
                        && let Some(known) = KINDS.iter().find(|known| known.0 == kind)
                        && self.rules.iter().filter(|rule| rule.kind == kind).count() < known.3
                    {
                        self.editing = Some((None, Rule::new(kind)));
                    }
                }
                "edit" => {
                    if let Some(rule) = self.rule(what) {
                        self.editing = Some((Some(rule.id.clone()), rule.clone()));
                    }
                }
                "flip" => {
                    if let Some(rule) = self.rule(what) {
                        return Step::Act(
                            "changed".into(),
                            vec![RestCall::send(
                                "PATCH",
                                format!("{}/{what}", Self::path(known)),
                                json!({"enabled": !rule.enabled}),
                            )],
                        );
                    }
                }
                "delete" => return self.ask_delete(what),
                _ => {}
            }
            return Step::Stay;
        };
        match input {
            FormInput::Text(key, text) => match key.as_str() {
                "name" => rule.name = capped(text, NAME_LIMIT),
                "words" => rule.words = text.clone(),
                "allowed" => rule.allowed = text.clone(),
                "mentions" => {
                    rule.mentions = text.chars().filter(char::is_ascii_digit).take(2).collect();
                }
                "block-message" => rule.block_message = capped(text, MESSAGE_LIMIT),
                key => {
                    if let Some(at) = key
                        .strip_prefix("pattern:")
                        .and_then(|at| at.parse::<usize>().ok())
                    {
                        if at < rule.patterns.len() {
                            rule.patterns[at] = text.clone();
                        } else if rule.patterns.len() < PATTERNS_MOST && !text.is_empty() {
                            rule.patterns.push(text.clone());
                        }
                        // An emptied pattern goes.
                        rule.patterns.retain(|pattern| !pattern.is_empty());
                    }
                }
            },
            FormInput::Toggle(key) => match key.as_str() {
                "enabled" => rule.enabled = !rule.enabled,
                "raid" => rule.raid = !rule.raid,
                "block" => rule.block = !rule.block,
                "alerts" => {
                    rule.alerts = !rule.alerts;
                    if rule.alerts && rule.alert_channel.is_none() {
                        rule.alert_channel = known.text.first().map(|(id, _)| id.clone());
                    }
                }
                "timeout" => rule.timeout = !rule.timeout,
                "quarantine" => rule.quarantine = !rule.quarantine,
                key => {
                    if let Some(slot) = key
                        .strip_prefix("preset:")
                        .and_then(|at| at.parse::<usize>().ok())
                        .and_then(|at| rule.presets.get_mut(at))
                    {
                        *slot = !*slot;
                    }
                }
            },
            FormInput::Choose(key, at) => match key.as_str() {
                "alert-channel" => {
                    if let Some((id, _)) = known.text.get(*at) {
                        rule.alert_channel = Some(id.clone());
                    }
                }
                "timeout-time" => {
                    if let Some((seconds, _)) = TIMEOUTS.get(*at) {
                        rule.timeout_seconds = *seconds;
                    }
                }
                _ => {}
            },
            FormInput::Check(key, at) => match key.as_str() {
                "exempt-role" => {
                    if let Some((id, _)) = known.roles.get(*at)
                        && (rule.exempt_roles.contains(id)
                            || rule.exempt_roles.len() < EXEMPT_ROLES_MOST)
                    {
                        flip(&mut rule.exempt_roles, id);
                    }
                }
                "exempt-channel" => {
                    if let Some((id, _)) = known.channels().get(*at)
                        && (rule.exempt_channels.contains(id)
                            || rule.exempt_channels.len() < EXEMPT_CHANNELS_MOST)
                    {
                        flip(&mut rule.exempt_channels, id);
                    }
                }
                _ => {}
            },
            FormInput::Press(key) => match key.as_str() {
                "back" => self.editing = None,
                "delete-open" => {
                    if let Some(id) = editing.clone() {
                        return self.ask_delete(&id);
                    }
                }
                _ => {}
            },
            FormInput::Confirm | FormInput::Cancel => {}
        }
        Step::Stay
    }

    fn confirmed(&mut self, key: &str, known: &Known) -> Step {
        match key.strip_prefix("delete:") {
            Some(id) if self.rule(id).is_some() => Step::Act(
                key.to_owned(),
                vec![RestCall::delete(format!("{}/{id}", Self::path(known)))],
            ),
            _ => Step::Stay,
        }
    }

    fn acted(&mut self, tag: &str, answers: &[Value], _known: &Known) {
        if let Some(id) = tag.strip_prefix("delete:") {
            self.rules.retain(|rule| rule.id != id);
            self.editing = None;
            return;
        }
        let Some(changed) = answers.first().filter(|answer| answer.is_object()) else {
            return;
        };
        let changed = Rule::of(changed);
        if let Some(rule) = self.rules.iter_mut().find(|rule| rule.id == changed.id) {
            *rule = changed;
        }
    }

    fn changed(&self) -> bool {
        match &self.editing {
            Some((Some(id), draft)) => self.rule(id) != Some(draft),
            Some((None, _)) => true,
            None => false,
        }
    }

    fn problem(&self) -> Option<String> {
        self.editing.as_ref()?.1.problem()
    }

    fn save(&self, known: &Known) -> Vec<RestCall> {
        match &self.editing {
            Some((Some(id), rule)) => vec![RestCall::send(
                "PATCH",
                format!("{}/{id}", Self::path(known)),
                rule.body(false),
            )],
            Some((None, rule)) => {
                vec![RestCall::send("POST", Self::path(known), rule.body(true))]
            }
            None => vec![],
        }
    }

    fn saved(&mut self, answers: &[Value], _known: &Known) {
        let Some(saved) = answers.first().filter(|answer| answer.is_object()) else {
            return;
        };
        let saved = Rule::of(saved);
        match self.rules.iter_mut().find(|rule| rule.id == saved.id) {
            Some(rule) => *rule = saved,
            None => self.rules.push(saved),
        }
        self.editing = None;
    }

    fn reset(&mut self) {
        let original = match &self.editing {
            Some((Some(id), _)) => self.rule(id).cloned(),
            _ => None,
        };
        match (&mut self.editing, original) {
            (Some((_, draft)), Some(original)) => *draft = original,
            // A new rule that's reset was never made.
            _ => self.editing = None,
        }
    }
}
