//! Community in a server's settings: turning a server into a Community
//! server, and the overview of one that is.

use serde_json::{Value, json};

use super::*;

const DESCRIPTION_MOST: usize = 300;
/// The languages Discord's client offers for a server, by its codes.
const LOCALES: [(&str, &str); 32] = [
    ("id", "Indonesian"),
    ("da", "Danish"),
    ("de", "German"),
    ("en-GB", "English, UK"),
    ("en-US", "English, US"),
    ("es-ES", "Spanish"),
    ("es-419", "Spanish, Latin America"),
    ("fr", "French"),
    ("hr", "Croatian"),
    ("it", "Italian"),
    ("lt", "Lithuanian"),
    ("hu", "Hungarian"),
    ("nl", "Dutch"),
    ("no", "Norwegian"),
    ("pl", "Polish"),
    ("pt-BR", "Portuguese, Brazil"),
    ("ro", "Romanian"),
    ("fi", "Finnish"),
    ("sv-SE", "Swedish"),
    ("vi", "Vietnamese"),
    ("tr", "Turkish"),
    ("cs", "Czech"),
    ("el", "Greek"),
    ("bg", "Bulgarian"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("hi", "Hindi"),
    ("th", "Thai"),
    ("zh-CN", "Chinese, China"),
    ("ja", "Japanese"),
    ("zh-TW", "Chinese, Taiwan"),
    ("ko", "Korean"),
];
const CREATE: &str = "Create one for me";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Draft {
    /// The rules and updates channels; none asks Discord to make one
    /// while the server isn't a Community server yet.
    rules: Option<String>,
    updates: Option<String>,
    safety: Option<String>,
    locale: String,
    description: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Community {
    /// The server is a Community server.
    on: bool,
    features: Vec<String>,
    verification: u64,
    original: Draft,
    draft: Draft,
}

impl Community {
    fn take(&mut self, guild: &Value) {
        if !guild.is_object() {
            return;
        }
        let id = |key: &str| guild[key].as_str().map(str::to_owned);
        self.features = ids(&guild["features"]);
        self.on = self.features.iter().any(|feature| feature == "COMMUNITY");
        self.verification = guild["verification_level"].as_u64().unwrap_or_default();
        self.original = Draft {
            rules: id("rules_channel_id"),
            updates: id("public_updates_channel_id"),
            safety: id("safety_alerts_channel_id"),
            locale: id("preferred_locale").unwrap_or_else(|| "en-US".to_owned()),
            description: words(&guild["description"]),
        };
        self.draft = self.original.clone();
    }

    fn path(known: &Known) -> String {
        format!("/guilds/{}", known.guild)
    }

    /// A channel's dropdown: `first` over the channels, and which is
    /// chosen.
    fn channel(
        key: &str,
        first: Option<&str>,
        chosen: Option<&str>,
        known: &Known,
    ) -> FormItem {
        let mut options = channel_names(&known.text);
        let mut at = position(&known.text, chosen);
        if let Some(first) = first {
            options.insert(0, first.to_owned());
            at = Some(at.map_or(0, |at| at + 1));
        }
        choice(key, options, at)
    }

    fn picked(first: bool, at: usize, known: &Known) -> Option<Option<String>> {
        if first {
            return match at.checked_sub(1) {
                None => Some(None),
                Some(at) => known.text.get(at).map(|(id, _)| Some(id.clone())),
            };
        }
        known.text.get(at).map(|(id, _)| Some(id.clone()))
    }
}

impl Sheet for Community {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::get(Self::path(known))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        if let Some(guild) = answers.first() {
            self.take(guild);
        }
    }

    fn items(&self, known: &Known) -> Vec<FormItem> {
        let draft = &self.draft;
        if !self.on {
            return vec![
                title("Enable Community"),
                note(
                    "A Community server gets announcement channels, onboarding, a rules \
                     channel and server insights.",
                ),
                note(
                    "Turning it on asks members for a verified email and scans everyone's \
                     media for explicit content. Both are set as it's turned on.",
                ),
                heading("RULES OR GUIDELINES CHANNEL"),
                Self::channel("rules", Some(CREATE), draft.rules.as_deref(), known),
                heading("COMMUNITY UPDATES CHANNEL"),
                note("Where Discord sends news for the server's admins and moderators."),
                Self::channel("updates", Some(CREATE), draft.updates.as_deref(), known),
                FormItem::Buttons(vec![button(
                    "enable",
                    "Enable Community",
                    FormLook::Primary,
                )]),
            ];
        }
        vec![
            title("Community Overview"),
            heading("RULES OR GUIDELINES CHANNEL"),
            Self::channel("rules", None, draft.rules.as_deref(), known),
            heading("COMMUNITY UPDATES CHANNEL"),
            note("Where Discord sends news for the server's admins and moderators."),
            Self::channel("updates", None, draft.updates.as_deref(), known),
            heading("SAFETY NOTIFICATIONS CHANNEL"),
            Self::channel("safety", Some("No channel"), draft.safety.as_deref(), known),
            heading("SERVER PRIMARY LANGUAGE"),
            choice(
                "locale",
                LOCALES.iter().map(|known| known.1.to_owned()).collect(),
                LOCALES.iter().position(|known| known.0 == draft.locale),
            ),
            heading("SERVER DESCRIPTION"),
            entry(
                "description",
                "What is this server about?",
                &draft.description,
            ),
            FormItem::Rule,
            heading("DISABLE COMMUNITY"),
            note("Takes away the features only a Community server has."),
            FormItem::Buttons(vec![button(
                "disable",
                "Disable Community",
                FormLook::Danger,
            )]),
        ]
    }

    fn input(&mut self, input: &FormInput, known: &Known) -> Step {
        let draft = &mut self.draft;
        match input {
            FormInput::Choose(key, at) => match key.as_str() {
                "rules" => {
                    if let Some(picked) = Self::picked(!self.on, *at, known) {
                        draft.rules = picked;
                    }
                }
                "updates" => {
                    if let Some(picked) = Self::picked(!self.on, *at, known) {
                        draft.updates = picked;
                    }
                }
                "safety" => {
                    if let Some(picked) = Self::picked(true, *at, known) {
                        draft.safety = picked;
                    }
                }
                "locale" => {
                    if let Some((code, _)) = LOCALES.get(*at) {
                        draft.locale = (*code).to_owned();
                    }
                }
                _ => {}
            },
            FormInput::Text(key, text) if key == "description" => {
                draft.description = capped(text, DESCRIPTION_MOST);
            }
            FormInput::Press(key) => match key.as_str() {
                "enable" if !self.on => {
                    let mut features = self.features.clone();
                    features.push("COMMUNITY".to_owned());
                    // Discord makes a channel for an id of 1.
                    let channel = |id: &Option<String>| id.clone().unwrap_or_else(|| "1".into());
                    return Step::Act(
                        "changed".into(),
                        vec![RestCall::send(
                            "PATCH",
                            Self::path(known),
                            json!({
                                "features": features,
                                "verification_level": self.verification.max(1),
                                "explicit_content_filter": 2,
                                "rules_channel_id": channel(&draft.rules),
                                "public_updates_channel_id": channel(&draft.updates),
                            }),
                        )],
                    );
                }
                "disable" if self.on => {
                    return ask(
                        "disable",
                        "Disable Community",
                        "Are you sure? The server loses its announcement channels' reach, \
                         onboarding and the other Community features.",
                        "Disable Community",
                    );
                }
                _ => {}
            },
            _ => {}
        }
        Step::Stay
    }

    fn confirmed(&mut self, key: &str, known: &Known) -> Step {
        if key != "disable" || !self.on {
            return Step::Stay;
        }
        let features: Vec<_> = self
            .features
            .iter()
            .filter(|feature| *feature != "COMMUNITY")
            .collect();
        Step::Act(
            "changed".into(),
            vec![RestCall::send(
                "PATCH",
                Self::path(known),
                json!({"features": features}),
            )],
        )
    }

    fn acted(&mut self, _tag: &str, answers: &[Value], _known: &Known) {
        if let Some(guild) = answers.first() {
            self.take(guild);
        }
    }

    fn changed(&self) -> bool {
        self.on && self.draft != self.original
    }

    fn problem(&self) -> Option<String> {
        if self.draft.rules.is_none() || self.draft.updates.is_none() {
            return Some("A Community server needs a rules channel and an updates channel.".into());
        }
        None
    }

    fn save(&self, known: &Known) -> Vec<RestCall> {
        let (was, now) = (&self.original, &self.draft);
        let mut body = json!({});
        if was.rules != now.rules {
            body["rules_channel_id"] = json!(now.rules);
        }
        if was.updates != now.updates {
            body["public_updates_channel_id"] = json!(now.updates);
        }
        if was.safety != now.safety {
            body["safety_alerts_channel_id"] = json!(now.safety);
        }
        if was.locale != now.locale {
            body["preferred_locale"] = json!(now.locale);
        }
        if was.description != now.description {
            let description = now.description.trim();
            body["description"] = json!((!description.is_empty()).then_some(description));
        }
        vec![RestCall::send("PATCH", Self::path(known), body)]
    }

    fn saved(&mut self, answers: &[Value], _known: &Known) {
        if let Some(guild) = answers.first() {
            self.take(guild);
        }
    }

    fn reset(&mut self) {
        self.draft = self.original.clone();
    }
}
