//! The code two people in an end-to-end encrypted Discord call compare, to
//! know nobody sits between them: both see the same 45 digits. It's made of
//! the keys each has in the call, which are new every call, so who was
//! marked as verified is kept only while Yapfast runs.

use super::*;

/// View Verification Code's dialog, while it's open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verification {
    pub user: String,
    pub name: String,
    /// The keys it opened with: what's marked is these, not a later one's.
    keys: [Vec<u8>; 2],
    /// Its digits, once they're worked out.
    pub code: Option<String>,
    /// These keys were marked as verified before.
    pub verified: bool,
}

impl Application {
    /// This account's key in the call and someone else's in it, while it's
    /// end-to-end encrypted.
    fn call_keys(&self, user: &str) -> Option<[Vec<u8>; 2]> {
        let link = self.state.voice.link.as_ref()?;
        link.read().keys.get(&user.parse().ok()?).cloned()
    }

    /// Whether someone's menu has View Verification Code: they're in the
    /// end-to-end encrypted call this account is in.
    pub fn may_verify(&self, user: &str) -> bool {
        self.state.voice.active() && self.state.voice.end_to_end && self.call_keys(user).is_some()
    }

    pub(super) fn ask_verification(&mut self, user: String) -> Vec<Effect> {
        let Some(keys) = self.call_keys(&user) else {
            return vec![];
        };
        let state = &self.state;
        let name = state
            .person(&user)
            .map(|person| person.name)
            .or_else(|| state.voice_name(&user))
            .unwrap_or_else(|| user.clone());
        self.state.verification = Some(Verification {
            verified: self
                .state
                .verified
                .contains(&(user.clone(), keys[1].clone())),
            user: user.clone(),
            name,
            keys: keys.clone(),
            code: None,
        });
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::VerificationCode { user, keys },
        ))]
    }

    pub(super) fn verification_code(&mut self, user: &str, code: Option<String>) {
        if let Some(open) = self
            .state
            .verification
            .as_mut()
            .filter(|open| open.user == user)
        {
            match code {
                Some(code) => open.code = Some(code),
                None => {
                    self.state.verification = None;
                    self.state.notice =
                        Some(crate::i18n::tr("Unable to display verification code").into());
                }
            }
        }
    }

    /// Marks who the dialog is about as verified, or no longer, once its
    /// code shows, and closes it.
    pub(super) fn mark_verified(&mut self, verified: bool) -> Vec<Effect> {
        if self
            .state
            .verification
            .as_ref()
            .is_some_and(|open| open.code.is_some())
            && let Some(open) = self.state.verification.take()
        {
            let [_, key] = open.keys;
            if verified {
                self.state.verified.insert((open.user, key));
            } else {
                self.state.verified.remove(&(open.user, key));
            }
        }
        vec![]
    }
}

impl AppState {
    /// The 30 digits those in a stream can compare: this account's own
    /// while someone watches it, or one it watches, by whose it is, while
    /// the call and the stream are end-to-end encrypted.
    pub fn stream_code(&self, user: &str) -> Option<String> {
        let voice = &self.voice;
        if !voice.active() || !voice.end_to_end {
            return None;
        }
        let stats = voice.link.as_ref()?.read();
        if voice.watching.iter().any(|watching| watching.user == user) {
            return stats.stream_codes.get(user).cloned();
        }
        let watched = voice
            .sharing
            .as_ref()
            .is_some_and(|sharing| !sharing.viewers.is_empty());
        (watched && self.relation(user) == Relation::Me)
            .then_some(stats.stream)
            .flatten()?
            .privacy_code
    }
}
