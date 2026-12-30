//! Invites and Integrations in a channel's settings: the invites that lead
//! to the channel, and its webhooks.

use serde_json::{Value, json};

use super::*;

const WEBHOOK_NAME_MOST: usize = 80;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Invite {
    code: String,
    inviter: String,
    uses: u64,
    max_uses: u64,
    /// When it stops working, as Discord wrote it, when it said, and how
    /// many seconds it lasts from when it was made; 0 for good.
    expires: Option<String>,
    max_age: u64,
    temporary: bool,
}

impl Invite {
    fn of(value: &Value) -> Self {
        let inviter = &value["inviter"];
        Self {
            code: words(&value["code"]),
            inviter: inviter["global_name"]
                .as_str()
                .or(inviter["username"].as_str())
                .unwrap_or_default()
                .to_owned(),
            uses: value["uses"].as_u64().unwrap_or_default(),
            max_uses: value["max_uses"].as_u64().unwrap_or_default(),
            expires: value["expires_at"].as_str().map(str::to_owned),
            max_age: value["max_age"].as_u64().unwrap_or_default(),
            temporary: value["temporary"].as_bool().unwrap_or(false),
        }
    }

    fn detail(&self) -> String {
        let mut parts = vec![];
        if !self.inviter.is_empty() {
            parts.push(format!("by {}", self.inviter));
        }
        parts.push(match (self.uses, self.max_uses) {
            (1, 0) => "1 use".to_owned(),
            (uses, 0) => format!("{uses} uses"),
            (uses, most) => format!("{uses} of {most} uses"),
        });
        parts.push(match &self.expires {
            // Its day and minute, as Discord wrote them in UTC.
            Some(when) => match when.get(..16) {
                Some(minute) => format!("expires {} UTC", minute.replace('T', " ")),
                None => format!("expires {when}"),
            },
            None => match self.max_age {
                0 => "never expires".to_owned(),
                seconds if seconds % 86400 == 0 => match seconds / 86400 {
                    1 => "lasts 1 day".to_owned(),
                    days => format!("lasts {days} days"),
                },
                seconds if seconds % 3600 == 0 => match seconds / 3600 {
                    1 => "lasts 1 hour".to_owned(),
                    hours => format!("lasts {hours} hours"),
                },
                seconds => format!("lasts {} minutes", seconds.div_ceil(60)),
            },
        });
        if self.temporary {
            parts.push("temporary membership".to_owned());
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Invites {
    invites: Vec<Invite>,
}

impl Sheet for Invites {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        let channel = known.channel.as_deref().unwrap_or_default();
        vec![RestCall::get(format!("/channels/{channel}/invites"))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        self.invites = answers
            .first()
            .and_then(Value::as_array)
            .map(|invites| invites.iter().map(Invite::of).collect())
            .unwrap_or_default();
    }

    fn items(&self, _known: &Known) -> Vec<FormItem> {
        let mut items = vec![
            title("Invites"),
            note("The invite links that lead to this channel."),
        ];
        if self.invites.is_empty() {
            items.push(note("No invites to this channel yet."));
        }
        for invite in &self.invites {
            let link = format!("https://discord.gg/{}", invite.code);
            items.push(FormItem::Card {
                title: format!("discord.gg/{}", invite.code),
                detail: invite.detail(),
                buttons: vec![
                    copy("Copy Link", link),
                    button(format!("revoke:{}", invite.code), "Revoke", FormLook::Danger),
                ],
                menu: vec![],
            });
        }
        items
    }

    fn input(&mut self, input: &FormInput, _known: &Known) -> Step {
        if let FormInput::Press(key) = input
            && let Some(code) = key.strip_prefix("revoke:")
            && self.invites.iter().any(|invite| invite.code == code)
        {
            return ask(
                key.clone(),
                "Revoke Invite",
                format!("Are you sure you want to revoke discord.gg/{code}? It stops working."),
                "Revoke",
            );
        }
        Step::Stay
    }

    fn confirmed(&mut self, key: &str, _known: &Known) -> Step {
        match key.strip_prefix("revoke:") {
            Some(code) => Step::Act(
                key.to_owned(),
                vec![RestCall::delete(format!("/invites/{code}"))],
            ),
            None => Step::Stay,
        }
    }

    fn acted(&mut self, tag: &str, _answers: &[Value], _known: &Known) {
        if let Some(code) = tag.strip_prefix("revoke:") {
            self.invites.retain(|invite| invite.code != code);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Hook {
    id: String,
    name: String,
    /// Its secret, which its address ends in; only an incoming webhook
    /// has one.
    token: String,
    /// 1 incoming, 2 channel follower, 3 application.
    kind: u64,
    /// The channel a follower brings the posts of.
    source: String,
}

impl Hook {
    fn of(value: &Value) -> Self {
        Self {
            id: words(&value["id"]),
            name: words(&value["name"]),
            token: words(&value["token"]),
            kind: value["type"].as_u64().unwrap_or(1),
            source: words(&value["source_channel"]["name"]),
        }
    }

    fn detail(&self) -> String {
        match self.kind {
            2 if !self.source.is_empty() => format!("Follows #{}", self.source),
            2 => "Channel follower".to_owned(),
            3 => "Application".to_owned(),
            _ => "Incoming webhook".to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Webhooks {
    hooks: Vec<Hook>,
    new_name: String,
    /// The webhook being renamed, by id, and the name typed so far.
    renaming: Option<(String, String)>,
}

impl Sheet for Webhooks {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        let channel = known.channel.as_deref().unwrap_or_default();
        vec![RestCall::get(format!("/channels/{channel}/webhooks"))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        self.hooks = answers
            .first()
            .and_then(Value::as_array)
            .map(|hooks| hooks.iter().map(Hook::of).collect())
            .unwrap_or_default();
    }

    fn items(&self, _known: &Known) -> Vec<FormItem> {
        let mut items = vec![
            title("Integrations"),
            note("Webhooks post messages to this channel from other apps and websites."),
            heading("NEW WEBHOOK"),
            entry("new-name", "Webhook name", &self.new_name),
            FormItem::Buttons(vec![button("create", "New Webhook", FormLook::Primary)]),
            FormItem::Rule,
            heading("WEBHOOKS"),
        ];
        if self.hooks.is_empty() {
            items.push(note("No webhooks in this channel yet."));
        }
        for hook in &self.hooks {
            if let Some((id, name)) = &self.renaming
                && *id == hook.id
            {
                items.push(entry("rename", "Webhook name", name));
                items.push(FormItem::Buttons(vec![
                    button("rename-save", "Save Name", FormLook::Primary),
                    button("rename-cancel", "Cancel", FormLook::Plain),
                ]));
                continue;
            }
            let mut buttons = vec![];
            if !hook.token.is_empty() {
                buttons.push(copy(
                    "Copy Webhook URL",
                    format!("https://discord.com/api/webhooks/{}/{}", hook.id, hook.token),
                ));
            }
            buttons.push(button(format!("rename:{}", hook.id), "Rename", FormLook::Plain));
            buttons.push(button(format!("delete:{}", hook.id), "Delete", FormLook::Danger));
            items.push(FormItem::Card {
                title: hook.name.clone(),
                detail: hook.detail(),
                buttons,
                menu: vec![],
            });
        }
        items
    }

    fn input(&mut self, input: &FormInput, known: &Known) -> Step {
        match input {
            FormInput::Text(key, text) => match key.as_str() {
                "new-name" => self.new_name = capped(text, WEBHOOK_NAME_MOST),
                "rename" => {
                    if let Some((_, name)) = &mut self.renaming {
                        *name = capped(text, WEBHOOK_NAME_MOST);
                    }
                }
                _ => {}
            },
            FormInput::Press(key) => match key.as_str() {
                "create" => {
                    let channel = known.channel.as_deref().unwrap_or_default();
                    let name = match self.new_name.trim() {
                        "" => "Captain Hook",
                        name => name,
                    };
                    return Step::Act(
                        "created".into(),
                        vec![RestCall::send(
                            "POST",
                            format!("/channels/{channel}/webhooks"),
                            json!({"name": name}),
                        )],
                    );
                }
                "rename-cancel" => self.renaming = None,
                "rename-save" => {
                    if let Some((id, name)) = &self.renaming
                        && !name.trim().is_empty()
                    {
                        return Step::Act(
                            "renamed".into(),
                            vec![RestCall::send(
                                "PATCH",
                                format!("/webhooks/{id}"),
                                json!({"name": name.trim()}),
                            )],
                        );
                    }
                }
                key => {
                    if let Some(id) = key.strip_prefix("rename:") {
                        if let Some(hook) = self.hooks.iter().find(|hook| hook.id == id) {
                            self.renaming = Some((hook.id.clone(), hook.name.clone()));
                        }
                    } else if let Some(id) = key.strip_prefix("delete:")
                        && let Some(hook) = self.hooks.iter().find(|hook| hook.id == id)
                    {
                        return ask(
                            key,
                            &format!("Delete {}", hook.name),
                            format!(
                                "Are you sure you want to delete the {} webhook? This can't be \
                                 undone.",
                                hook.name
                            ),
                            "Delete",
                        );
                    }
                }
            },
            _ => {}
        }
        Step::Stay
    }

    fn confirmed(&mut self, key: &str, _known: &Known) -> Step {
        match key.strip_prefix("delete:") {
            Some(id) => Step::Act(
                key.to_owned(),
                vec![RestCall::delete(format!("/webhooks/{id}"))],
            ),
            None => Step::Stay,
        }
    }

    fn acted(&mut self, tag: &str, answers: &[Value], _known: &Known) {
        if let Some(id) = tag.strip_prefix("delete:") {
            self.hooks.retain(|hook| hook.id != id);
            return;
        }
        let Some(hook) = answers.first().filter(|answer| answer.is_object()) else {
            return;
        };
        let hook = Hook::of(hook);
        match tag {
            "created" => {
                self.hooks.push(hook);
                self.new_name.clear();
            }
            "renamed" => {
                self.renaming = None;
                if let Some(known) = self.hooks.iter_mut().find(|known| known.id == hook.id) {
                    // Discord's answer to a rename may leave the secret out.
                    let token = std::mem::take(&mut known.token);
                    *known = hook;
                    if known.token.is_empty() {
                        known.token = token;
                    }
                }
            }
            _ => {}
        }
    }
}
