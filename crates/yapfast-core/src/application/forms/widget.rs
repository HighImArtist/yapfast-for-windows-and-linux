//! Server Widget and Custom Invite Link in a server's settings.

use serde_json::{Value, json};

use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WidgetDraft {
    enabled: bool,
    channel: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Widget {
    original: WidgetDraft,
    draft: WidgetDraft,
}

impl Widget {
    fn path(known: &Known) -> String {
        format!("/guilds/{}/widget", known.guild)
    }

    fn take(&mut self, value: &Value) {
        if !value.is_object() {
            return;
        }
        self.original = WidgetDraft {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            channel: value["channel_id"].as_str().map(str::to_owned),
        };
        self.draft = self.original.clone();
    }
}

impl Sheet for Widget {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::get(Self::path(known))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        if let Some(value) = answers.first() {
            self.take(value);
        }
    }

    fn items(&self, known: &Known) -> Vec<FormItem> {
        let mut options = channel_names(&known.text);
        options.insert(0, "No invite".to_owned());
        let chosen = position(&known.text, self.draft.channel.as_deref()).map_or(0, |at| at + 1);
        let json = format!("https://discord.com/api/guilds/{}/widget.json", known.guild);
        let frame = format!(
            "<iframe src=\"https://discord.com/widget?id={}&theme=dark\" width=\"350\" \
             height=\"500\" allowtransparency=\"true\" frameborder=\"0\" sandbox=\"allow-popups \
             allow-popups-to-escape-sandbox allow-same-origin allow-scripts\"></iframe>",
            known.guild
        );
        let copied = |text: String| FormItem::Card {
            title: text.clone(),
            detail: String::new(),
            buttons: vec![copy("Copy", text)],
            menu: vec![],
        };
        vec![
            title("Server Widget"),
            note(
                "A widget shows who is online in the server on a website, with a button to \
                 join.",
            ),
            switch("enabled", "Enable Server Widget", "", self.draft.enabled),
            heading("INVITE CHANNEL"),
            note("The widget's button invites to this channel; without one it has no button."),
            choice("channel", options, Some(chosen)),
            FormItem::Rule,
            heading("SERVER ID"),
            copied(known.guild.clone()),
            heading("JSON API"),
            copied(json),
            heading("PREMADE WIDGET"),
            copied(frame),
        ]
    }

    fn input(&mut self, input: &FormInput, known: &Known) -> Step {
        match input {
            FormInput::Toggle(key) if key == "enabled" => {
                self.draft.enabled = !self.draft.enabled;
            }
            FormInput::Choose(key, at) if key == "channel" => match at.checked_sub(1) {
                None => self.draft.channel = None,
                Some(at) => {
                    if let Some((id, _)) = known.text.get(at) {
                        self.draft.channel = Some(id.clone());
                    }
                }
            },
            _ => {}
        }
        Step::Stay
    }

    fn changed(&self) -> bool {
        self.draft != self.original
    }

    fn save(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::send(
            "PATCH",
            Self::path(known),
            json!({"enabled": self.draft.enabled, "channel_id": self.draft.channel}),
        )]
    }

    fn saved(&mut self, answers: &[Value], _known: &Known) {
        match answers.first().filter(|answer| answer.is_object()) {
            Some(value) => self.take(value),
            None => self.original = self.draft.clone(),
        }
    }

    fn reset(&mut self) {
        self.draft = self.original.clone();
    }
}

/// Custom Invite Link: the server's own invite code, a level 3 boost perk.
#[derive(Clone, Debug, Default)]
pub(super) struct Vanity {
    /// The server may have one.
    unlocked: bool,
    original: String,
    draft: String,
    uses: u64,
}

impl Vanity {
    fn path(known: &Known) -> String {
        format!("/guilds/{}/vanity-url", known.guild)
    }

    fn take(&mut self, value: &Value) {
        self.original = words(&value["code"]);
        self.draft = self.original.clone();
        self.uses = value["uses"].as_u64().unwrap_or_default();
    }
}

impl Sheet for Vanity {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        vec![
            RestCall::get(format!("/guilds/{}", known.guild)),
            // Discord refuses it for a server without the perk.
            RestCall::get(Self::path(known)).optional(),
        ]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        let features = answers
            .first()
            .map(|guild| ids(&guild["features"]))
            .unwrap_or_default();
        self.unlocked = features.iter().any(|feature| feature == "VANITY_URL");
        match answers.get(1).filter(|answer| answer.is_object()) {
            Some(value) => self.take(value),
            None => {
                let code = answers
                    .first()
                    .map(|guild| words(&guild["vanity_url_code"]))
                    .unwrap_or_default();
                self.original = code.clone();
                self.draft = code;
            }
        }
    }

    fn items(&self, _known: &Known) -> Vec<FormItem> {
        let mut items = vec![
            title("Custom Invite Link"),
            note("An invite link of your choosing, such as discord.gg/your-server."),
        ];
        if !self.unlocked {
            items.push(note(
                "This server hasn't unlocked it: a custom invite link is a level 3 boost perk.",
            ));
        }
        items.push(heading("INVITE CODE"));
        items.push(FormItem::Text {
            key: "code".into(),
            placeholder: "your-server".into(),
            value: self.draft.clone(),
            enabled: self.unlocked,
        });
        if !self.original.is_empty() {
            let link = format!("https://discord.gg/{}", self.original);
            items.push(FormItem::Card {
                title: link.clone(),
                detail: match self.uses {
                    1 => "Used 1 time".to_owned(),
                    uses => format!("Used {uses} times"),
                },
                buttons: vec![
                    copy("Copy Link", link),
                    button("remove", "Remove Link", FormLook::Danger),
                ],
                menu: vec![],
            });
        }
        items
    }

    fn input(&mut self, input: &FormInput, _known: &Known) -> Step {
        match input {
            FormInput::Text(key, text) if key == "code" && self.unlocked => {
                self.draft = text
                    .chars()
                    .filter(|letter| letter.is_ascii_alphanumeric() || *letter == '-')
                    .take(25)
                    .collect();
            }
            FormInput::Press(key) if key == "remove" && !self.original.is_empty() => {
                return ask(
                    "remove",
                    "Remove Custom Invite Link",
                    format!(
                        "discord.gg/{} stops working, and someone else may take it.",
                        self.original
                    ),
                    "Remove Link",
                );
            }
            _ => {}
        }
        Step::Stay
    }

    fn confirmed(&mut self, key: &str, known: &Known) -> Step {
        if key != "remove" {
            return Step::Stay;
        }
        Step::Act(
            "removed".into(),
            vec![RestCall::send(
                "PATCH",
                Self::path(known),
                json!({"code": null}),
            )],
        )
    }

    fn acted(&mut self, _tag: &str, _answers: &[Value], _known: &Known) {
        self.original.clear();
        self.draft.clear();
        self.uses = 0;
    }

    fn changed(&self) -> bool {
        self.draft != self.original
    }

    fn problem(&self) -> Option<String> {
        (self.draft.chars().count() < 2)
            .then(|| "An invite code is 2 to 25 letters, numbers and dashes.".to_owned())
    }

    fn save(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::send(
            "PATCH",
            Self::path(known),
            json!({"code": self.draft}),
        )]
    }

    fn saved(&mut self, answers: &[Value], _known: &Known) {
        match answers.first().filter(|answer| answer.is_object()) {
            Some(value) => self.take(value),
            None => {
                self.original = self.draft.clone();
                self.uses = 0;
            }
        }
    }

    fn reset(&mut self) {
        self.draft = self.original.clone();
    }
}
