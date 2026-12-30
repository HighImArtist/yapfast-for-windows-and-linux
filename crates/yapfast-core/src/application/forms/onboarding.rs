//! Onboarding in a server's settings: whether it's on, the channels every
//! new member gets, and the questions with their answers. A question
//! opens in an editor of its own, and so does one of its answers.

use serde_json::{Value, json};

use super::*;

const TITLE_MOST: usize = 100;
const ANSWER_MOST: usize = 50;
const DESCRIPTION_MOST: usize = 100;
const QUESTIONS_MOST: usize = 15;
const ANSWERS_MOST: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Answer {
    id: String,
    title: String,
    description: String,
    /// A character, or a custom emoji's name with its id.
    emoji: String,
    emoji_id: Option<String>,
    emoji_animated: bool,
    roles: Vec<String>,
    channels: Vec<String>,
}

impl Answer {
    fn of(value: &Value) -> Self {
        let emoji = &value["emoji"];
        Self {
            id: words(&value["id"]),
            title: words(&value["title"]),
            description: words(&value["description"]),
            emoji: words(&emoji["name"]),
            emoji_id: emoji["id"].as_str().map(str::to_owned),
            emoji_animated: emoji["animated"].as_bool().unwrap_or(false),
            roles: ids(&value["role_ids"]),
            channels: ids(&value["channel_ids"]),
        }
    }

    fn body(&self) -> Value {
        let description = self.description.trim();
        let emoji = self.emoji.trim();
        json!({
            "id": self.id,
            "title": self.title.trim(),
            "description": (!description.is_empty()).then_some(description),
            "emoji_id": self.emoji_id,
            "emoji_name": (!emoji.is_empty()).then_some(emoji),
            "emoji_animated": self.emoji_animated,
            "role_ids": self.roles,
            "channel_ids": self.channels,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Question {
    id: String,
    /// 0 multiple choice, 1 dropdown.
    kind: u64,
    title: String,
    single: bool,
    required: bool,
    /// Asked before joining, rather than only in Channels & Roles.
    before: bool,
    answers: Vec<Answer>,
}

impl Question {
    fn of(value: &Value) -> Self {
        Self {
            id: words(&value["id"]),
            kind: value["type"].as_u64().unwrap_or_default(),
            title: words(&value["title"]),
            single: value["single_select"].as_bool().unwrap_or(false),
            required: value["required"].as_bool().unwrap_or(false),
            before: value["in_onboarding"].as_bool().unwrap_or(false),
            answers: value["options"]
                .as_array()
                .map(|answers| answers.iter().map(Answer::of).collect())
                .unwrap_or_default(),
        }
    }

    fn body(&self) -> Value {
        json!({
            "id": self.id,
            "type": self.kind,
            "title": self.title.trim(),
            "single_select": self.single,
            "required": self.required,
            "in_onboarding": self.before,
            "options": self.answers.iter().map(Answer::body).collect::<Vec<_>>(),
        })
    }

    fn summary(&self) -> String {
        let mut parts = vec![match self.answers.len() {
            1 => "1 answer".to_owned(),
            count => format!("{count} answers"),
        }];
        if self.required {
            parts.push("required".into());
        }
        if self.before {
            parts.push("asked before joining".into());
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Draft {
    enabled: bool,
    /// 0 default, 1 advanced.
    mode: u64,
    defaults: Vec<String>,
    questions: Vec<Question>,
}

impl Draft {
    fn of(value: &Value) -> Self {
        Self {
            enabled: value["enabled"].as_bool().unwrap_or(false),
            mode: value["mode"].as_u64().unwrap_or_default(),
            defaults: ids(&value["default_channel_ids"]),
            questions: value["prompts"]
                .as_array()
                .map(|questions| questions.iter().map(Question::of).collect())
                .unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Onboarding {
    original: Draft,
    draft: Draft,
    /// The question in the editor, and the answer of it in its own.
    question: Option<usize>,
    answer: Option<usize>,
}

impl Onboarding {
    fn path(known: &Known) -> String {
        format!("/guilds/{}/onboarding", known.guild)
    }

    fn take(&mut self, value: &Value) {
        if !value.is_object() {
            return;
        }
        self.original = Draft::of(value);
        self.draft = self.original.clone();
        self.question = self
            .question
            .filter(|at| *at < self.draft.questions.len());
        if self.question.is_none() {
            self.answer = None;
        }
    }

    fn open_question(&mut self) -> Option<&mut Question> {
        self.draft.questions.get_mut(self.question?)
    }

    fn open_answer(&mut self) -> Option<&mut Answer> {
        let at = self.answer?;
        self.open_question()?.answers.get_mut(at)
    }

    fn overview(&self, known: &Known) -> Vec<FormItem> {
        let draft = &self.draft;
        let mut items = vec![
            title("Onboarding"),
            note(
                "New members choose channels and answer questions before they see the \
                 server.",
            ),
            switch(
                "enabled",
                "Onboarding is on",
                "Discord asks for enough default channels everyone can write in before it \
                 turns on.",
                draft.enabled,
            ),
            heading("MODE"),
            choice(
                "mode",
                vec![
                    "Default: only the default channels count".to_owned(),
                    "Advanced: the questions' channels count too".to_owned(),
                ],
                usize::try_from(draft.mode).ok().filter(|mode| *mode < 2),
            ),
            FormItem::Rule,
            heading("DEFAULT CHANNELS"),
            note("The channels every new member gets."),
            checks("default", &known.text, &draft.defaults, "#"),
            FormItem::Rule,
            heading("QUESTIONS"),
        ];
        if draft.questions.is_empty() {
            items.push(note("No questions yet."));
        }
        for (at, question) in draft.questions.iter().enumerate() {
            items.push(FormItem::Card {
                title: if question.title.trim().is_empty() {
                    "Untitled question".to_owned()
                } else {
                    question.title.clone()
                },
                detail: question.summary(),
                buttons: vec![
                    button(format!("question:{at}"), "Edit", FormLook::Plain),
                    button(format!("drop-question:{at}"), "Remove", FormLook::Danger),
                ],
                menu: vec![],
            });
        }
        if draft.questions.len() < QUESTIONS_MOST {
            items.push(FormItem::Buttons(vec![button(
                "add-question",
                "Add a Question",
                FormLook::Primary,
            )]));
        }
        items
    }

    fn question_editor(question: &Question) -> Vec<FormItem> {
        let mut items = vec![
            FormItem::Buttons(vec![button("close-question", "Back to Onboarding", FormLook::Plain)]),
            title("Question"),
            heading("QUESTION"),
            entry("question-title", "What do you want to ask?", &question.title),
            heading("SHOWN AS"),
            choice(
                "question-kind",
                vec!["Multiple choice".to_owned(), "Dropdown".to_owned()],
                usize::try_from(question.kind).ok().filter(|kind| *kind < 2),
            ),
            switch(
                "question-single",
                "Only one answer",
                "Members choose one answer rather than any number.",
                question.single,
            ),
            switch("question-required", "Required", "", question.required),
            switch(
                "question-before",
                "Ask before joining",
                "Off, it's asked only in Channels & Roles.",
                question.before,
            ),
            FormItem::Rule,
            heading("ANSWERS"),
        ];
        if question.answers.is_empty() {
            items.push(note("No answers yet."));
        }
        for (at, answer) in question.answers.iter().enumerate() {
            let roles = match answer.roles.len() {
                1 => "1 role".to_owned(),
                count => format!("{count} roles"),
            };
            let channels = match answer.channels.len() {
                1 => "1 channel".to_owned(),
                count => format!("{count} channels"),
            };
            let name = if answer.title.trim().is_empty() {
                "Untitled answer"
            } else {
                answer.title.as_str()
            };
            items.push(FormItem::Card {
                title: if answer.emoji.is_empty() || answer.emoji_id.is_some() {
                    name.to_owned()
                } else {
                    format!("{} {name}", answer.emoji)
                },
                detail: format!("{roles} · {channels}"),
                buttons: vec![
                    button(format!("answer:{at}"), "Edit", FormLook::Plain),
                    button(format!("drop-answer:{at}"), "Remove", FormLook::Danger),
                ],
                menu: vec![],
            });
        }
        if question.answers.len() < ANSWERS_MOST {
            items.push(FormItem::Buttons(vec![button(
                "add-answer",
                "Add an Answer",
                FormLook::Primary,
            )]));
        }
        items
    }

    fn answer_editor(answer: &Answer, known: &Known) -> Vec<FormItem> {
        vec![
            FormItem::Buttons(vec![button("close-answer", "Back to the Question", FormLook::Plain)]),
            title("Answer"),
            heading("ANSWER"),
            entry("answer-title", "What members choose", &answer.title),
            heading("DESCRIPTION"),
            entry("answer-description", "A few words about it (optional)", &answer.description),
            heading("EMOJI"),
            entry("answer-emoji", "An emoji (optional)", &answer.emoji),
            FormItem::Rule,
            heading("ROLES IT GIVES"),
            checks("answer-role", &known.roles, &answer.roles, "@"),
            heading("CHANNELS IT ADDS"),
            checks("answer-channel", &known.text, &answer.channels, "#"),
        ]
    }
}

impl Sheet for Onboarding {
    fn load(&self, known: &Known) -> Vec<RestCall> {
        vec![RestCall::get(Self::path(known))]
    }

    fn loaded(&mut self, answers: &[Value], _known: &Known) {
        if let Some(value) = answers.first() {
            self.take(value);
        }
    }

    fn items(&self, known: &Known) -> Vec<FormItem> {
        let question = self.question.and_then(|at| self.draft.questions.get(at));
        let answer = question.and_then(|question| question.answers.get(self.answer?));
        match (question, answer) {
            (_, Some(answer)) => Self::answer_editor(answer, known),
            (Some(question), None) => Self::question_editor(question),
            (None, None) => self.overview(known),
        }
    }

    fn input(&mut self, input: &FormInput, known: &Known) -> Step {
        let index = |key: &str, verb: &str| {
            key.strip_prefix(verb)
                .and_then(|rest| rest.strip_prefix(':'))
                .and_then(|at| at.parse::<usize>().ok())
        };
        match input {
            FormInput::Text(key, text) => match key.as_str() {
                "question-title" => {
                    if let Some(question) = self.open_question() {
                        question.title = capped(text, TITLE_MOST);
                    }
                }
                "answer-title" => {
                    if let Some(answer) = self.open_answer() {
                        answer.title = capped(text, ANSWER_MOST);
                    }
                }
                "answer-description" => {
                    if let Some(answer) = self.open_answer() {
                        answer.description = capped(text, DESCRIPTION_MOST);
                    }
                }
                "answer-emoji" => {
                    if let Some(answer) = self.open_answer() {
                        // What's typed is a character, not the custom
                        // emoji that was there.
                        answer.emoji = capped(text.trim(), 16);
                        answer.emoji_id = None;
                        answer.emoji_animated = false;
                    }
                }
                _ => {}
            },
            FormInput::Toggle(key) => match key.as_str() {
                "enabled" if self.question.is_none() => {
                    self.draft.enabled = !self.draft.enabled;
                }
                "question-single" => {
                    if let Some(question) = self.open_question() {
                        question.single = !question.single;
                    }
                }
                "question-required" => {
                    if let Some(question) = self.open_question() {
                        question.required = !question.required;
                    }
                }
                "question-before" => {
                    if let Some(question) = self.open_question() {
                        question.before = !question.before;
                    }
                }
                _ => {}
            },
            FormInput::Choose(key, at) => match key.as_str() {
                "mode" if *at < 2 && self.question.is_none() => self.draft.mode = *at as u64,
                "question-kind" if *at < 2 => {
                    if let Some(question) = self.open_question() {
                        question.kind = *at as u64;
                    }
                }
                _ => {}
            },
            FormInput::Check(key, at) => match key.as_str() {
                "default" if self.question.is_none() => {
                    if let Some((id, _)) = known.text.get(*at) {
                        flip(&mut self.draft.defaults, id);
                    }
                }
                "answer-role" => {
                    if let (Some((id, _)), Some(answer)) = (known.roles.get(*at), self.open_answer())
                    {
                        flip(&mut answer.roles, id);
                    }
                }
                "answer-channel" => {
                    if let (Some((id, _)), Some(answer)) = (known.text.get(*at), self.open_answer())
                    {
                        flip(&mut answer.channels, id);
                    }
                }
                _ => {}
            },
            FormInput::Press(key) => match key.as_str() {
                "add-question" if self.draft.questions.len() < QUESTIONS_MOST => {
                    self.draft.questions.push(Question {
                        id: fresh_id(),
                        before: true,
                        ..Question::default()
                    });
                    self.question = Some(self.draft.questions.len() - 1);
                    self.answer = None;
                }
                "close-question" => {
                    self.question = None;
                    self.answer = None;
                }
                "add-answer" => {
                    if let Some(question) = self.open_question()
                        && question.answers.len() < ANSWERS_MOST
                    {
                        question.answers.push(Answer {
                            id: fresh_id(),
                            ..Answer::default()
                        });
                        self.answer = Some(question.answers.len() - 1);
                    }
                }
                "close-answer" => self.answer = None,
                key => {
                    if let Some(at) = index(key, "question") {
                        if at < self.draft.questions.len() {
                            self.question = Some(at);
                            self.answer = None;
                        }
                    } else if let Some(at) = index(key, "drop-question") {
                        if at < self.draft.questions.len() {
                            self.draft.questions.remove(at);
                            self.question = None;
                            self.answer = None;
                        }
                    } else if let Some(at) = index(key, "answer") {
                        if self
                            .open_question()
                            .is_some_and(|question| at < question.answers.len())
                        {
                            self.answer = Some(at);
                        }
                    } else if let Some(at) = index(key, "drop-answer")
                        && let Some(question) = self.open_question()
                        && at < question.answers.len()
                    {
                        question.answers.remove(at);
                        self.answer = None;
                    }
                }
            },
            FormInput::Confirm | FormInput::Cancel => {}
        }
        Step::Stay
    }

    fn changed(&self) -> bool {
        self.draft != self.original
    }

    fn problem(&self) -> Option<String> {
        for question in &self.draft.questions {
            if question.title.trim().is_empty() {
                return Some("Give every question a title.".into());
            }
            if question.answers.is_empty() {
                return Some(format!("\"{}\" needs an answer.", question.title.trim()));
            }
            for answer in &question.answers {
                if answer.title.trim().is_empty() {
                    return Some(format!(
                        "Give every answer of \"{}\" a title.",
                        question.title.trim()
                    ));
                }
                if answer.roles.is_empty() && answer.channels.is_empty() {
                    return Some(format!(
                        "\"{}\" needs a role or a channel.",
                        answer.title.trim()
                    ));
                }
            }
        }
        None
    }

    fn save(&self, known: &Known) -> Vec<RestCall> {
        let draft = &self.draft;
        vec![RestCall::send(
            "PUT",
            Self::path(known),
            json!({
                "prompts": draft.questions.iter().map(Question::body).collect::<Vec<_>>(),
                "default_channel_ids": draft.defaults,
                "enabled": draft.enabled,
                "mode": draft.mode,
            }),
        )]
    }

    fn saved(&mut self, answers: &[Value], _known: &Known) {
        if let Some(value) = answers.first() {
            self.take(value);
        }
    }

    fn reset(&mut self) {
        self.draft = self.original.clone();
        self.question = None;
        self.answer = None;
    }
}
