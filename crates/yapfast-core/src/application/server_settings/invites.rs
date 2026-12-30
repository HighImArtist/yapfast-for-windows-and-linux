//! Invites, as Discord's server settings list them: the server's invites,
//! each revoked at once with its X, and Security Actions, which pauses
//! invites and DMs for some hours.

use crate::chat::{GuildSettings, InvitesAction, ServerInvite};

/// The hours Security Actions offers to pause for, as Discord's does.
pub const PAUSE_HOURS: [u8; 6] = [1, 2, 4, 6, 12, 24];

/// Discord's default pause.
const DEFAULT_PAUSE: u8 = 2;

/// Something done on Invites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteInput {
    Revoke(String),
    /// Create Invite Link: the invite dialog.
    Create,
    /// Pause Invites or Enable Invites: Security Actions.
    Security,
    Hours(u8),
    PauseInvites,
    PauseDms,
    SaveSecurity,
    CloseSecurity,
}

/// Security Actions opened from a server's menu, over whatever is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSecurity {
    pub server: String,
    pub draft: SecurityDraft,
}

/// Security Actions, as chosen so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurityDraft {
    pub hours: u8,
    pub invites: bool,
    pub dms: bool,
    /// What it opened with: Save waits for a change.
    pub was: (u8, bool, bool),
    pub saving: bool,
    pub error: Option<String>,
}

impl SecurityDraft {
    /// Opens with what's paused now and the hours it was last paused for.
    pub(in crate::application) fn new(hours: Option<u8>, invites: bool, dms: bool) -> Self {
        let hours = hours
            .filter(|hours| PAUSE_HOURS.contains(hours))
            .unwrap_or(DEFAULT_PAUSE);
        Self {
            hours,
            invites,
            dms,
            was: (hours, invites, dms),
            saving: false,
            error: None,
        }
    }

    pub fn changed(&self) -> bool {
        (self.hours, self.invites, self.dms) != self.was
    }

    /// Takes a choice; what Save asks of Discord, once something changed.
    pub(super) fn choose(&mut self, input: &InviteInput) -> Option<InvitesAction> {
        if self.saving {
            return None;
        }
        match input {
            InviteInput::Hours(hours) if PAUSE_HOURS.contains(hours) => self.hours = *hours,
            InviteInput::PauseInvites => self.invites = !self.invites,
            InviteInput::PauseDms => self.dms = !self.dms,
            InviteInput::SaveSecurity if self.changed() => {
                self.saving = true;
                self.error = None;
                return Some(InvitesAction::Pause {
                    invites: self.invites,
                    dms: self.dms,
                    hours: self.hours,
                });
            }
            _ => {}
        }
        None
    }

    /// Discord refused what was saved.
    pub(super) fn refused(&mut self, error: String) {
        self.saving = false;
        self.error = Some(error);
    }
}

/// Invites, as fetched.
#[derive(Clone, Debug)]
pub struct InvitesPage {
    /// By their inviter's username, as Discord's list orders them.
    pub invites: Vec<ServerInvite>,
    /// The server's settings, which say whether invites are paused.
    pub settings: GuildSettings,
    pub security: Option<SecurityDraft>,
}

impl InvitesPage {
    pub fn new(invites: Vec<ServerInvite>, settings: GuildSettings) -> Self {
        let mut page = Self {
            invites: vec![],
            settings,
            security: None,
        };
        page.take(invites);
        page
    }

    pub(super) fn take(&mut self, mut invites: Vec<ServerInvite>) {
        invites.sort_by_cached_key(|invite| {
            invite
                .inviter
                .as_ref()
                .map(|inviter| inviter.name.to_lowercase())
                .unwrap_or_default()
        });
        self.invites = invites;
    }

    /// Whether invites are paused at `now`, in Unix seconds: for a while,
    /// or by the server's `INVITES_DISABLED`.
    pub fn paused(&self, now: u64) -> bool {
        self.settings.has("INVITES_DISABLED")
            || self
                .settings
                .invites_paused_until
                .is_some_and(|until| until > now)
    }

    pub fn dms_paused(&self, now: u64) -> bool {
        self.settings
            .dms_paused_until
            .is_some_and(|until| until > now)
    }

    /// Opens Security Actions with what's paused now.
    pub(super) fn open_security(&mut self, now: u64) {
        self.security = Some(SecurityDraft::new(
            None,
            self.paused(now),
            self.dms_paused(now),
        ));
    }

    /// Discord paused or resumed; Security Actions closes, or shows why
    /// not.
    pub(super) fn paused_now(&mut self, result: Result<(Option<u64>, Option<u64>), String>) {
        match result {
            Ok((invites, dms)) => {
                self.settings.invites_paused_until = invites;
                self.settings.dms_paused_until = dms;
                self.security = None;
            }
            Err(error) => {
                if let Some(draft) = &mut self.security {
                    draft.refused(error);
                }
            }
        }
    }
}
