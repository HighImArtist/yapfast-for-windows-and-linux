//! A Discord channel's or category's settings, as Discord's client shows
//! them over the window: Overview, its name and, for a text channel, its
//! topic, slowmode and age restriction; and Permissions, its overwrites,
//! which allow or deny each permission to a role or member there. Each page
//! edits a draft against what Discord has, with Discord's unsaved changes
//! bar, as server settings do. See "Channel settings" in docs/discord/server-settings.md.

use super::*;
use crate::chat::{
    ChannelKind, ChannelOverwrite, ChannelSettings, MarkKind, OverwriteChange, Permission,
    RoleMember,
};

mod overwrites;
mod permissions;

pub use overwrites::{OverwriteConfirm, OverwriteRules, OverwriteState, Overwrites};
pub use permissions::{channel_groups, channel_permission};

/// The bit of Manage Permissions, which a channel's overwrites call
/// Discord's Manage Roles.
const MANAGE_ROLES: u32 = 28;

/// The most people a voice channel's user limit holds, and a stage's; 0 is
/// no limit.
const USER_LIMIT_MOST: u32 = 99;
const STAGE_LIMIT_MOST: u32 = 10_000;
/// The lowest bitrate of a voice channel, in bits a second, and the only
/// highest a stage has.
pub const BITRATE_LEAST: u32 = 8_000;
const STAGE_BITRATE_MOST: u32 = 64_000;

/// The highest bitrate a server's boost level gives its voice channels, as
/// Discord's: 96 kbps, then 128, 256 and 384.
pub fn bitrate_most(tier: Option<u8>) -> u32 {
    match tier {
        Some(3..) => 384_000,
        Some(2) => 256_000,
        Some(1) => 128_000,
        _ => 96_000,
    }
}
const VIEW_CHANNEL: u64 = 1 << 10;
const CONNECT: u64 = 1 << 20;

/// A page of a channel's settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChannelSection {
    #[default]
    Overview,
    Permissions,
    Invites,
    Integrations,
}

/// How long a quiet thread stays before it's archived, in minutes, as
/// Discord's client offers them.
pub const ARCHIVE_TIMES: [u32; 4] = [60, 1440, 4320, 10080];
/// The most tags a forum has, and the longest a tag's name is in Discord's
/// client.
pub const FORUM_TAGS_MOST: usize = 20;
pub const FORUM_TAG_NAME_LIMIT: usize = 20;
/// A forum's Require Tags flag.
const REQUIRE_TAG: u64 = 1 << 4;
use yapfast_discord::ready::{HIDES_MEDIA_OPTIONS, SPOILER_CHANNEL};

/// A Discord channel's or category's settings, while they're open.
#[derive(Clone, Debug)]
pub struct ChannelSettingsScreen {
    /// Its room id.
    pub room: String,
    /// The server's id.
    pub server: String,
    pub kind: ChannelKind,
    pub section: ChannelSection,
    /// Overview's settings as Discord has them, and the draft; none while
    /// Discord sends the channel's settings.
    pub overview: Option<(ChannelSettings, ChannelSettings)>,
    /// Overview offers Region Override: a voice channel's, not a stage's,
    /// as Discord's client has it.
    pub region_override: bool,
    pub region_picker: bool,
    /// The highest bitrate the server's boost level allows, and the most
    /// people a user limit holds.
    pub bitrate_most: u32,
    pub limit_most: u32,
    /// Overview offers to make it an announcement channel: a Community
    /// server's, but not the one of its rules or of Discord's updates.
    pub announces: bool,
    /// Its slowmode stays as it is: a thread's, for someone who started it
    /// but doesn't manage threads.
    pub slowmode_kept: bool,
    pub permissions: Overwrites,
    /// Invites' or Integrations' page, while one is open.
    pub form: Option<Form>,
    /// Discord is taking a change.
    pub saving: bool,
    pub error: Option<String>,
    /// How many times leaving was refused for unsaved changes.
    pub nudge: u32,
}

/// When a channel's content shows, as its settings say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelShows {
    Always,
    /// Once someone agrees to see its spoilers.
    Spoilers,
    /// To adults who agree to it.
    Adults,
}

/// What a channel's settings were given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChannelInput {
    Section(ChannelSection),
    /// Overview's fields: the name, topic, slowmode in seconds, and when
    /// its content shows.
    Name(String),
    Topic(String),
    Slowmode(u32),
    Shows(ChannelShows),
    ToggleRegionPicker,
    Region(Option<String>),
    /// A voice channel's user limit, 0 for none, and its bitrate in bits a
    /// second.
    UserLimit(u32),
    Bitrate(u32),
    /// A voice channel's camera quality: 1 auto, 2 full.
    VideoQuality(u8),
    /// The minutes of quiet that archive a thread started here.
    Archive(u32),
    /// Makes a text channel an announcement channel, or back.
    Announcement(bool),
    /// A thread's minutes of quiet that hide it, and whether anyone in a
    /// private one may add people.
    HideAfter(u32),
    Invitable(bool),
    /// Whether a media channel offers to save and copy its media.
    MediaOptions(bool),
    /// A forum's options: its layout (1 list, 2 gallery), sort order (0
    /// latest activity, 1 creation date), whether a post needs a tag, a new
    /// post's slowmode, and the emoji a post shows to react with.
    ForumLayout(u8),
    ForumSort(u8),
    /// Whether picking several tags finds the posts with all of them.
    MatchAll(bool),
    RequireTag(bool),
    PostSlowmode(u32),
    /// An emoji by its key, or nothing.
    Reaction(String),
    /// A forum's tags, by their place in the list.
    AddTag,
    TagName(usize, String),
    TagEmoji(usize, String),
    TagModerated(usize),
    RemoveTag(usize),
    /// Something done on Invites or Integrations.
    Form(FormInput),
    /// Shows a role's or member's overwrite, by its id.
    Select(String),
    /// Sets a permission, by its bit number, in the shown overwrite.
    Set(u32, OverwriteState),
    /// Makes the channel private, or not.
    Private(bool),
    /// Opens the picker of roles and members to add, or closes it.
    Adding(bool),
    /// Members whose names start with this, for the picker.
    FindMembers(String),
    /// Adds a role, or a member with their name, at once.
    Add(String, Option<RoleMember>),
    /// Asks before taking the shown overwrite off.
    Remove,
    /// Asks before giving the channel its category's overwrites.
    Sync,
    Confirm,
    Cancel,
    Undo,
    Save,
    Close,
    /// Delete Channel, last in the sidebar: closes the settings and asks
    /// to delete the channel, as Discord's does.
    Delete,
}

impl ChannelSettingsScreen {
    /// Whether a page's draft differs from what Discord has.
    pub fn changed(&self) -> bool {
        self.overview_change().is_some() || self.permissions.changed()
    }

    /// Overview's draft, cleaned up as Discord would take it, if it changed.
    pub fn overview_change(&self) -> Option<ChannelSettings> {
        let (original, draft) = self.overview.as_ref()?;
        let draft = ChannelSettings {
            name: channel_name(&draft.name, self.kind),
            ..draft.clone()
        };
        (draft != *original).then_some(draft)
    }

    /// Why Overview's draft can't be saved as it is.
    pub fn problem(&self) -> Option<String> {
        let (_, draft) = self.overview.as_ref()?;
        let name = channel_name(&draft.name, self.kind);
        if name.is_empty() {
            return Some(crate::i18n::tr("Give it a name.").into());
        }
        if name.chars().count() > places::CHANNEL_NAME_LIMIT {
            return Some(format!(
                "Names can be up to {} characters.",
                places::CHANNEL_NAME_LIMIT
            ));
        }
        let topic = draft.topic.chars().count();
        if draft.extras.forum.is_some() && topic > places::FORUM_TOPIC_LIMIT {
            return Some(format!(
                "Post guidelines can be up to {} characters.",
                places::FORUM_TOPIC_LIMIT
            ));
        }
        if draft.extras.forum.is_none() && topic > places::CHANNEL_TOPIC_LIMIT {
            return Some(format!(
                "Topics can be up to {} characters.",
                places::CHANNEL_TOPIC_LIMIT
            ));
        }
        if draft
            .extras
            .forum
            .as_ref()
            .is_some_and(|forum| forum.tags.iter().any(|tag| tag.name.trim().is_empty()))
        {
            return Some("Give every tag a name.".into());
        }
        None
    }

    /// Whether the draft may be saved.
    pub fn ready(&self) -> bool {
        !self.saving && self.problem().is_none()
    }
}

/// A channel's name as Discord keeps it: trimmed, and for a text channel
/// lowercase with dashes for spaces.
fn channel_name(name: &str, kind: ChannelKind) -> String {
    let name = name.trim();
    if kind == ChannelKind::Text {
        name.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join("-")
    } else {
        name.to_owned()
    }
}

impl Application {
    /// The pages of a channel's settings this account may open.
    pub fn channel_sections(&self, room: &str) -> Vec<ChannelSection> {
        let mut sections = vec![];
        if !self.state.discord_online {
            return sections;
        }
        // A thread has the one page, for whoever may edit it.
        if self.channel_kind(room) == ChannelKind::Thread {
            if self.menu_choices(room).contains(&MenuChoice::EditThread) {
                sections.push(ChannelSection::Overview);
            }
            return sections;
        }
        if self.may(room, Permission::ManageChannels) {
            sections.push(ChannelSection::Overview);
        }
        if self.may(room, Permission::ManageRoles) {
            sections.push(ChannelSection::Permissions);
        }
        let kind = self.channel_kind(room);
        if kind != ChannelKind::Category && self.may(room, Permission::ManageChannels) {
            sections.push(ChannelSection::Invites);
        }
        if kind == ChannelKind::Text && self.may(room, Permission::ManageWebhooks) {
            sections.push(ChannelSection::Integrations);
        }
        sections
    }

    /// Opens a Discord channel's or category's settings from its menu, at
    /// their first page.
    pub(super) fn open_channel_settings(&mut self, room: String) -> Vec<Effect> {
        let edits = |choice: &MenuChoice| {
            matches!(choice, MenuChoice::EditChannel | MenuChoice::EditThread)
        };
        if !self.menu_choices(&room).iter().any(edits) {
            return vec![];
        }
        let Some(&section) = self.channel_sections(&room).first() else {
            return vec![];
        };
        let Some(server) = discord::parse_room(&room).map(|(guild, _)| discord::server_id(guild))
        else {
            return vec![];
        };
        let kind = self.channel_kind(&room);
        let overview = self
            .channel_sections(&room)
            .contains(&ChannelSection::Overview);
        let original = self.snapshot_overwrites(&room).unwrap_or_default();
        let stage = self
            .state
            .rooms
            .iter()
            .any(|known| known.id == room && known.mark.kind == MarkKind::Stage);
        let region_override = kind == ChannelKind::Voice && !stage;
        let (announces, vip_voice) = self.announces(&room);
        let bitrate_most = if stage {
            STAGE_BITRATE_MOST
        } else {
            bitrate_most(if vip_voice {
                Some(3)
            } else {
                self.state
                    .servers
                    .iter()
                    .find(|known| known.id == server)
                    .and_then(|known| known.premium_tier)
            })
        };
        let mut screen = ChannelSettingsScreen {
            room: room.clone(),
            server,
            kind,
            section,
            overview: None,
            region_override,
            region_picker: false,
            bitrate_most,
            limit_most: if stage {
                STAGE_LIMIT_MOST
            } else {
                USER_LIMIT_MOST
            },
            announces,
            slowmode_kept: kind == ChannelKind::Thread
                && !self.may(&room, Permission::ManageThreads),
            permissions: Overwrites::new(original, self.everyone_of(&room)),
            form: None,
            saving: false,
            error: None,
            nudge: 0,
        };
        let load = overview && kind != ChannelKind::Category;
        if !load {
            let settings = ChannelSettings {
                name: self.channel_title(&room),
                ..Default::default()
            };
            screen.overview = Some((settings.clone(), settings));
        }
        let names = screen.permissions.unnamed();
        self.state.channel_settings = Some(screen);
        let mut effects = vec![];
        if load {
            effects.push(Effect::Backend(Command::Discord(
                DiscordCommand::ChannelSettings {
                    room: room.clone(),
                    voice: region_override,
                },
            )));
        }
        if !names.is_empty() {
            effects.push(Effect::Backend(Command::Discord(
                DiscordCommand::OverwriteNames {
                    room,
                    members: names,
                },
            )));
        }
        effects
    }

    /// Whether the channel can be an announcement channel, and whether its
    /// server has the bitrates of a fully boosted one.
    fn announces(&self, room: &str) -> (bool, bool) {
        #[cfg(feature = "discord")]
        if let Some((server, id, _)) = self.discord_place(room) {
            let kept = [&server.rules_channel, &server.updates_channel];
            let kept = kept
                .into_iter()
                .flatten()
                .any(|kept| Some(kept.as_str()) == id);
            return (server.announces && !kept, server.vip_voice);
        }
        let _ = room;
        (false, false)
    }

    /// What a room is: a text or voice channel, a category, or a thread.
    pub(super) fn channel_kind(&self, room: &str) -> ChannelKind {
        if self.state.is_category(room) {
            return ChannelKind::Category;
        }
        if self.is_thread(room) {
            return ChannelKind::Thread;
        }
        let voice = self
            .state
            .rooms
            .iter()
            .any(|known| known.id == room && known.voice);
        if voice {
            ChannelKind::Voice
        } else {
            ChannelKind::Text
        }
    }

    /// A channel's or category's name, as the sidebar lists it.
    pub fn channel_title(&self, room: &str) -> String {
        if let Some(listed) = self.state.rooms.iter().find(|known| known.id == room) {
            return listed.name.clone();
        }
        discord::parse_room(room)
            .and_then(|(guild, _)| {
                self.categories(&discord::server_id(guild))
                    .into_iter()
                    .find(|known| known.id == room)
            })
            .map(|category| category.name)
            .unwrap_or_default()
    }

    /// The Discord id of @everyone in the server a room is in: the server's.
    fn everyone_of(&self, room: &str) -> String {
        discord::parse_room(room)
            .map(|(guild, _)| guild.to_owned())
            .unwrap_or_default()
    }

    /// A channel's or category's overwrites, as the latest snapshot has
    /// them; none for one it doesn't know.
    pub(super) fn snapshot_overwrites(&self, room: &str) -> Option<Vec<ChannelOverwrite>> {
        #[cfg(feature = "discord")]
        if let Some((server, Some(id), _)) = self.discord_place(room) {
            let overwrites = match server.server.channel(id) {
                Some(channel) => &channel.overwrites,
                None => &server.categories.get(id)?.overwrites,
            };
            return Some(
                overwrites
                    .iter()
                    .map(|overwrite| ChannelOverwrite {
                        id: overwrite.id.clone(),
                        member: overwrite.member,
                        allow: overwrite.allow,
                        deny: overwrite.deny,
                    })
                    .collect(),
            );
        }
        let _ = room;
        None
    }

    /// What this account may change in a channel's overwrites, as Discord's
    /// client works it out.
    pub fn overwrite_rules(&self, room: &str) -> OverwriteRules {
        #[cfg(feature = "discord")]
        if let Some((server, Some(_), me)) = self.discord_place(room) {
            use yapfast_discord::ready::permission;
            let roles = &server.marks.roles;
            let held = server.server_permissions(me, roles);
            // Manage Permissions as the channel's own overwrites give it,
            // without the server's.
            let overwrites = self.snapshot_overwrites(room).unwrap_or_default();
            let mut given = 0u64;
            let mut apply = |overwrite: &ChannelOverwrite| {
                given = (given & !overwrite.deny) | overwrite.allow;
            };
            if let Some(everyone) = overwrites
                .iter()
                .find(|known| !known.member && known.id == server.id)
            {
                apply(everyone);
            }
            let (allow, deny) = overwrites
                .iter()
                .filter(|known| !known.member && roles.contains(&known.id))
                .fold((0, 0), |(allow, deny), known| {
                    (allow | known.allow, deny | known.deny)
                });
            apply(&ChannelOverwrite {
                allow,
                deny,
                ..Default::default()
            });
            if let Some(mine) = overwrites
                .iter()
                .find(|known| known.member && known.id == me)
            {
                apply(mine);
            }
            return OverwriteRules {
                me: me.to_owned(),
                all: held == permission::ALL,
                granted: given & (1 << MANAGE_ROLES) != 0,
                held,
            };
        }
        let _ = room;
        OverwriteRules::default()
    }

    /// Whether this account could still do what `bit` allows in a channel
    /// with `overwrites`; Discord's client refuses a change after which it
    /// couldn't.
    fn keeps(&self, room: &str, overwrites: &[ChannelOverwrite], bit: u32) -> bool {
        #[cfg(feature = "discord")]
        if let Some((server, Some(_), me)) = self.discord_place(room) {
            let overwrites: Vec<_> = overwrites
                .iter()
                .map(|overwrite| yapfast_discord::ready::Overwrite {
                    id: overwrite.id.clone(),
                    member: overwrite.member,
                    allow: overwrite.allow,
                    deny: overwrite.deny,
                })
                .collect();
            return server.overwritten(&overwrites, me, &server.marks.roles) & (1 << bit) != 0;
        }
        let _ = (room, overwrites, bit);
        true
    }

    /// The name an overwrite goes by: its role's, or its member's.
    pub fn overwrite_name(&self, room: &str, overwrite: &ChannelOverwrite) -> String {
        let Some(screen) = self.state.channel_settings.as_ref() else {
            return overwrite.id.clone();
        };
        if overwrite.member {
            return screen
                .permissions
                .names
                .iter()
                .find(|known| known.id == overwrite.id)
                .map_or_else(|| overwrite.id.clone(), |known| known.name.clone());
        }
        if overwrite.id == screen.permissions.everyone {
            return "@everyone".into();
        }
        self.server_roles(room)
            .into_iter()
            .find(|role| role.id == overwrite.id)
            .map_or_else(|| overwrite.id.clone(), |role| role.name)
    }

    /// The channel's overwrites as Channel Permissions lists them:
    /// @everyone's first, then roles' highest first, then members' by name.
    pub fn listed_overwrites(&self) -> Vec<ChannelOverwrite> {
        let Some(screen) = self.state.channel_settings.as_ref() else {
            return vec![];
        };
        let page = &screen.permissions;
        let roles = self.server_roles(&screen.room);
        let mut listed = page.draft();
        if !listed.iter().any(|known| page.is_everyone(known)) {
            listed.push(ChannelOverwrite {
                id: page.everyone.clone(),
                ..Default::default()
            });
        }
        let rank = |overwrite: &ChannelOverwrite| -> (u8, i64, String) {
            if page.is_everyone(overwrite) {
                return (0, 0, String::new());
            }
            if overwrite.member {
                let name = page
                    .names
                    .iter()
                    .find(|known| known.id == overwrite.id)
                    .map_or_else(|| overwrite.id.clone(), |known| known.name.to_lowercase());
                return (2, 0, name);
            }
            let position = roles
                .iter()
                .find(|role| role.id == overwrite.id)
                .map_or(0, |role| role.position);
            (1, -position, overwrite.id.clone())
        };
        listed.sort_by_key(rank);
        listed
    }

    /// The category a channel is in, if this account may change the
    /// category's permissions too, as Discord's sync notice needs: its room
    /// id and name.
    pub fn sync_category(&self, room: &str) -> Option<(String, String)> {
        let category = self.category_of(room)?;
        if !self.may(&category, Permission::ManageRoles) {
            return None;
        }
        let name = self.channel_title(&category);
        Some((category, name))
    }

    /// Whether a channel's overwrites match its category's, as Discord
    /// calls a channel synced; one that changes nothing, as Sync Now gives
    /// @everyone, doesn't count.
    pub fn synced(&self, room: &str) -> bool {
        self.category_of(room)
            .is_none_or(|category| self.same_overwrites(room, &category))
    }

    /// Whether two channels' or categories' overwrites match, by their room
    /// ids, as [`Self::synced`] compares them.
    pub(super) fn same_overwrites(&self, room: &str, other: &str) -> bool {
        let sorted = |mut overwrites: Vec<ChannelOverwrite>| {
            overwrites.retain(|known| known.allow != 0 || known.deny != 0);
            overwrites.sort_by(|a, b| a.id.cmp(&b.id));
            overwrites
        };
        let own = self.snapshot_overwrites(room).map(sorted);
        let theirs = self.snapshot_overwrites(other).map(sorted);
        own == theirs
    }

    pub(super) fn channel_input(&mut self, input: ChannelInput) -> Vec<Effect> {
        let Some(room) = self
            .state
            .channel_settings
            .as_ref()
            .map(|screen| screen.room.clone())
        else {
            return vec![];
        };
        if input == ChannelInput::Delete {
            return self.delete_from_channel_settings(room);
        }
        let input = match input {
            ChannelInput::Form(input) => return self.form_input(input),
            input => input,
        };
        // What Invites' or Integrations' page knows of the server, as one
        // opens.
        let form_known = match &input {
            ChannelInput::Section(ChannelSection::Invites | ChannelSection::Integrations) => {
                let server = self
                    .state
                    .channel_settings
                    .as_ref()
                    .map(|screen| screen.server.clone())
                    .unwrap_or_default();
                Some(self.form_known(&server, Some(&room)))
            }
            _ => None,
        };
        let sections = self.channel_sections(&room);
        let rules = self.overwrite_rules(&room);
        let synced = self.synced(&room);
        let category = self.category_of(&room);
        let category_overwrites = category
            .as_deref()
            .and_then(|category| self.snapshot_overwrites(category));
        // Discord's client refuses a change that would take a permission
        // from this account in the channel, unless it has every one.
        let refusal = match &input {
            ChannelInput::Set(bit, state) if !rules.all => {
                self.state.channel_settings.as_ref().and_then(|screen| {
                    let page = &screen.permissions;
                    let changed = page.with(&page.shown(), *bit, *state);
                    let mut draft = page.draft();
                    draft.retain(|known| known.id != changed.id);
                    draft.push(changed);
                    (!self.keeps(&room, &draft, *bit)).then(|| page.selected.clone())
                })
            }
            _ => None,
        };
        let refused_name = refusal.map(|id| {
            let shown = self
                .state
                .channel_settings
                .as_ref()
                .map(|screen| screen.permissions.shown())
                .unwrap_or(ChannelOverwrite {
                    id,
                    ..Default::default()
                });
            self.overwrite_name(&room, &shown)
        });
        let Some(screen) = self.state.channel_settings.as_mut() else {
            return vec![];
        };
        let changed = screen.changed();
        let command = |change: OverwriteChange| {
            vec![Effect::Backend(Command::Discord(
                DiscordCommand::ChangeOverwrites {
                    room: room.clone(),
                    change,
                },
            ))]
        };
        let editable = !screen.saving && sections.contains(&ChannelSection::Permissions);
        match input {
            ChannelInput::Section(section) => {
                if section == screen.section || !sections.contains(&section) {
                    return vec![];
                }
                if changed || screen.saving {
                    screen.nudge = screen.nudge.wrapping_add(1);
                    return vec![];
                }
                screen.region_picker = false;
                screen.section = section;
                screen.error = None;
                screen.form = None;
                let kind = match section {
                    ChannelSection::Invites => Some(FormKind::Invites),
                    ChannelSection::Integrations => Some(FormKind::Webhooks),
                    ChannelSection::Overview | ChannelSection::Permissions => None,
                };
                if let (Some(kind), Some(known)) = (kind, &form_known) {
                    let (form, effects) = Form::open(kind, known);
                    screen.form = Some(form);
                    return effects;
                }
            }
            ChannelInput::Name(text) => {
                if let Some((_, draft)) = &mut screen.overview {
                    draft.name = text;
                }
            }
            ChannelInput::Topic(text) => {
                if let Some((_, draft)) = &mut screen.overview {
                    draft.topic = text;
                }
            }
            ChannelInput::Slowmode(seconds) => {
                if let Some((_, draft)) = &mut screen.overview
                    && !screen.slowmode_kept
                    && seconds <= places::SLOWMODE_MOST
                {
                    draft.slowmode = seconds;
                }
            }
            ChannelInput::Shows(shows) => {
                if let Some((_, draft)) = &mut screen.overview {
                    draft.nsfw = shows == ChannelShows::Adults;
                    draft.extras.spoiler = shows == ChannelShows::Spoilers;
                }
            }
            ChannelInput::ToggleRegionPicker => {
                if !screen.saving && screen.region_override {
                    screen.region_picker = !screen.region_picker;
                }
            }
            ChannelInput::Region(region) => {
                screen.region_picker = false;
                if !screen.saving
                    && screen.region_override
                    && sections.contains(&ChannelSection::Overview)
                    && let Some((_, draft)) = &mut screen.overview
                    && region
                        .as_ref()
                        .is_none_or(|id| draft.voice_regions.iter().any(|known| known.id == *id))
                {
                    draft.rtc_region = region;
                }
            }
            ChannelInput::UserLimit(limit) => {
                if !screen.saving
                    && limit <= screen.limit_most
                    && let Some((_, draft)) = &mut screen.overview
                    && draft.user_limit.is_some()
                {
                    draft.user_limit = Some(limit);
                }
            }
            ChannelInput::Bitrate(bitrate) => {
                if !screen.saving
                    && (BITRATE_LEAST..=screen.bitrate_most).contains(&bitrate)
                    && let Some((_, draft)) = &mut screen.overview
                    && draft.bitrate.is_some()
                {
                    draft.bitrate = Some(bitrate);
                }
            }
            ChannelInput::VideoQuality(mode) => {
                if !screen.saving
                    && matches!(mode, 1 | 2)
                    && let Some((_, draft)) = &mut screen.overview
                    && draft.extras.video_quality.is_some()
                {
                    draft.extras.video_quality = Some(mode);
                }
            }
            ChannelInput::Archive(minutes) => {
                if !screen.saving
                    && ARCHIVE_TIMES.contains(&minutes)
                    && let Some((_, draft)) = &mut screen.overview
                    && draft.extras.archive.is_some()
                {
                    draft.extras.archive = Some(minutes);
                }
            }
            ChannelInput::Announcement(on) => {
                if !screen.saving
                    && screen.announces
                    && let Some((_, draft)) = &mut screen.overview
                    && matches!(draft.extras.kind, 0 | 5)
                {
                    draft.extras.kind = if on { 5 } else { 0 };
                }
            }
            ChannelInput::HideAfter(minutes) => {
                if !screen.saving
                    && ARCHIVE_TIMES.contains(&minutes)
                    && let Some((_, draft)) = &mut screen.overview
                    && let Some(thread) = &mut draft.extras.thread
                {
                    thread.archive = minutes;
                }
            }
            ChannelInput::Invitable(on) => {
                if !screen.saving
                    && let Some((_, draft)) = &mut screen.overview
                    && let Some(thread) = &mut draft.extras.thread
                    && thread.invitable.is_some()
                {
                    thread.invitable = Some(on);
                }
            }
            ChannelInput::MediaOptions(on) => {
                if !screen.saving
                    && let Some((_, draft)) = &mut screen.overview
                    && draft.extras.kind == 16
                {
                    draft.extras.hides_media = !on;
                }
            }
            ChannelInput::ForumLayout(_)
            | ChannelInput::ForumSort(_)
            | ChannelInput::MatchAll(_)
            | ChannelInput::RequireTag(_)
            | ChannelInput::PostSlowmode(_)
            | ChannelInput::Reaction(_)
            | ChannelInput::AddTag
            | ChannelInput::TagName(..)
            | ChannelInput::TagEmoji(..)
            | ChannelInput::TagModerated(_)
            | ChannelInput::RemoveTag(_) => {
                if !screen.saving
                    && let Some((_, draft)) = &mut screen.overview
                    && let Some(forum) = &mut draft.extras.forum
                {
                    forum_input(forum, input);
                }
            }
            ChannelInput::Form(_) => {}
            ChannelInput::Select(id) => {
                let page = &mut screen.permissions;
                if page.draft().iter().any(|known| known.id == id) || id == page.everyone {
                    page.selected = id;
                }
            }
            ChannelInput::Set(bit, state) => {
                if !editable || rules.locked(bit) {
                    return vec![];
                }
                if let Some(name) = refused_name {
                    screen.permissions.confirm = Some(OverwriteConfirm::DenySelf(name));
                    return vec![];
                }
                let page = &mut screen.permissions;
                let changed = page.with(&page.shown(), bit, state);
                page.edit(changed);
            }
            ChannelInput::Private(on) => {
                let access = match screen.kind {
                    ChannelKind::Voice => VIEW_CHANNEL | CONNECT,
                    _ => VIEW_CHANNEL,
                };
                let locked = (0..64).any(|bit| access & (1 << bit) != 0 && rules.locked(bit));
                if !editable || locked {
                    return vec![];
                }
                screen.permissions.make_private(on, access, &rules);
            }
            ChannelInput::Adding(open) => {
                if !editable {
                    return vec![];
                }
                screen.permissions.adding = open.then(Default::default);
            }
            ChannelInput::FindMembers(query) => {
                let Some(adding) = &mut screen.permissions.adding else {
                    return vec![];
                };
                adding.query.clone_from(&query);
                adding.found.clear();
                if query.trim().is_empty() {
                    return vec![];
                }
                return vec![Effect::Backend(Command::Discord(
                    DiscordCommand::RoleAction {
                        server: screen.server.clone(),
                        action: crate::chat::RoleAction::FindMembers(query),
                    },
                ))];
            }
            ChannelInput::Add(id, member) => {
                let page = &mut screen.permissions;
                if !editable
                    || page.adding.is_none()
                    || page.draft().iter().any(|known| known.id == id)
                {
                    return vec![];
                }
                let overwrite = ChannelOverwrite {
                    id: id.clone(),
                    member: member.is_some(),
                    ..Default::default()
                };
                if let Some(member) = member
                    && !page.names.iter().any(|known| known.id == member.id)
                {
                    page.names.push(member);
                }
                page.adding = None;
                page.pending = Some(OverwriteChange::Put(vec![overwrite.clone()]));
                page.selected = id;
                screen.saving = true;
                screen.error = None;
                return command(OverwriteChange::Put(vec![overwrite]));
            }
            ChannelInput::Remove => {
                let page = &mut screen.permissions;
                if editable && page.selected != page.everyone && page.has(&page.selected) {
                    page.confirm = Some(OverwriteConfirm::Remove(page.selected.clone()));
                }
            }
            ChannelInput::Sync => {
                if editable && !synced && category_overwrites.is_some() {
                    screen.permissions.confirm = Some(OverwriteConfirm::Sync);
                }
            }
            ChannelInput::Cancel => screen.permissions.confirm = None,
            ChannelInput::Confirm => {
                // Asked before Discord went away: it waits for Discord.
                if !sections.contains(&ChannelSection::Permissions) {
                    return vec![];
                }
                let confirm = screen.permissions.confirm.take();
                let change = match confirm {
                    Some(OverwriteConfirm::Remove(id)) => OverwriteChange::Delete(id),
                    Some(OverwriteConfirm::Sync) => {
                        let mut theirs = category_overwrites.unwrap_or_default();
                        let everyone = screen.permissions.everyone.clone();
                        if !theirs
                            .iter()
                            .any(|known| !known.member && known.id == everyone)
                        {
                            theirs.push(ChannelOverwrite {
                                id: everyone,
                                ..Default::default()
                            });
                        }
                        OverwriteChange::Sync(theirs)
                    }
                    Some(OverwriteConfirm::DenySelf(_)) | None => return vec![],
                };
                if changed || screen.saving {
                    screen.nudge = screen.nudge.wrapping_add(1);
                    return vec![];
                }
                screen.permissions.pending = Some(change.clone());
                screen.saving = true;
                screen.error = None;
                return command(change);
            }
            ChannelInput::Undo => {
                if screen.saving {
                    return vec![];
                }
                if let Some((original, draft)) = &mut screen.overview {
                    *draft = original.clone();
                }
                screen.permissions.undo();
                screen.error = None;
            }
            ChannelInput::Save => return self.save_channel_settings(),
            ChannelInput::Close => {
                if changed || screen.saving {
                    screen.nudge = screen.nudge.wrapping_add(1);
                    return vec![];
                }
                self.state.channel_settings = None;
            }
            ChannelInput::Delete => {}
        }
        vec![]
    }

    /// Whether channel settings show Delete Channel: as the channel's menu
    /// offers it.
    pub fn may_delete_channel(&self, room: &str) -> bool {
        self.menu_choices(room).contains(&MenuChoice::DeleteChannel)
    }

    fn delete_from_channel_settings(&mut self, room: String) -> Vec<Effect> {
        let may = self.may_delete_channel(&room);
        let Some(screen) = self.state.channel_settings.as_mut() else {
            return vec![];
        };
        if screen.changed() || screen.saving {
            screen.nudge = screen.nudge.wrapping_add(1);
            return vec![];
        }
        if !may {
            return vec![];
        }
        self.state.channel_settings = None;
        self.dispatch(Action::AskChannel(ChannelAsk::Delete(room)))
    }

    /// Saves the open page's draft: Overview's fields, or the overwrites
    /// changed, one at a time.
    fn save_channel_settings(&mut self) -> Vec<Effect> {
        let Some(room) = self
            .state
            .channel_settings
            .as_ref()
            .map(|screen| &screen.room)
        else {
            return vec![];
        };
        let me = self.overwrite_rules(room).me;
        let online = self.state.discord_online;
        let Some(screen) = self.state.channel_settings.as_mut() else {
            return vec![];
        };
        if !screen.ready() || !online {
            return vec![];
        }
        let room = screen.room.clone();
        if let Some(mut settings) = screen.overview_change() {
            let change_region = screen.region_override
                && screen
                    .overview
                    .as_ref()
                    .is_some_and(|(original, _)| original.rtc_region != settings.rtc_region);
            // A voice channel's limit and bitrate go only when changed.
            if let Some((original, _)) = &screen.overview {
                if original.user_limit == settings.user_limit {
                    settings.user_limit = None;
                }
                if original.bitrate == settings.bitrate {
                    settings.bitrate = None;
                }
                settings.patch = overview_patch(original, &settings, screen.kind);
            }
            screen.region_picker = false;
            screen.saving = true;
            screen.error = None;
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::EditChannel {
                    room,
                    kind: screen.kind,
                    change_region,
                    settings: Box::new(settings),
                },
            ))];
        }
        if screen.permissions.changed() {
            let change = OverwriteChange::Put(screen.permissions.to_save(&me));
            screen.permissions.pending = Some(change.clone());
            screen.saving = true;
            screen.error = None;
            return vec![Effect::Backend(Command::Discord(
                DiscordCommand::ChangeOverwrites { room, change },
            ))];
        }
        vec![]
    }

    /// Takes a channel's settings for Overview, if they're open.
    pub(super) fn channel_settings_loaded(
        &mut self,
        room: &str,
        result: Result<ChannelSettings, String>,
    ) {
        let Some(screen) = self
            .state
            .channel_settings
            .as_mut()
            .filter(|screen| screen.room == room && screen.overview.is_none())
        else {
            return;
        };
        match result {
            Ok(settings) => screen.overview = Some((settings.clone(), settings)),
            Err(error) => screen.error = Some(error),
        }
    }

    /// Takes Discord's answer to Overview's save, if it was the settings
    /// that saved. Whether it was.
    pub(super) fn channel_settings_saved(
        &mut self,
        result: &Result<Option<String>, String>,
    ) -> bool {
        let Some(screen) = self
            .state
            .channel_settings
            .as_mut()
            .filter(|screen| screen.saving && screen.permissions.pending.is_none())
        else {
            return false;
        };
        screen.saving = false;
        match result {
            Ok(_) => {
                if let Some(saved) = screen.overview_change()
                    && let Some((original, draft)) = &mut screen.overview
                {
                    *draft = saved.clone();
                    *original = saved;
                }
            }
            Err(error) => screen.error = Some(error.clone()),
        }
        true
    }

    /// Asks for the channel again once a save made forum tags, for the ids
    /// Discord gave them: a later save names its tags by them.
    pub(super) fn reload_forum_tags(&mut self) -> Vec<Effect> {
        let Some(screen) = self.state.channel_settings.as_mut() else {
            return vec![];
        };
        // A post's new title may take it out of a search of its forum.
        if screen.kind == ChannelKind::Thread && screen.error.is_none() {
            let room = screen.room.clone();
            return match self.state.forum.as_mut() {
                Some(forum) => forum.post_changed(&room),
                None => vec![],
            };
        }
        let fresh = screen.overview.as_ref().is_some_and(|(original, _)| {
            original
                .extras
                .forum
                .as_ref()
                .is_some_and(|forum| forum.tags.iter().any(|tag| tag.id.is_none()))
        });
        if !fresh || screen.saving || screen.error.is_some() {
            return vec![];
        }
        screen.overview = None;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ChannelSettings {
                room: screen.room.clone(),
                voice: screen.region_override,
            },
        ))]
    }

    pub(super) fn overwrites_changed(&mut self, room: String, result: Result<(), String>) {
        let Some(screen) = self
            .state
            .channel_settings
            .as_mut()
            .filter(|screen| screen.room == room && screen.saving)
        else {
            return;
        };
        screen.saving = false;
        let change = screen.permissions.pending.take();
        match (result, change) {
            (Ok(()), Some(change)) => screen.permissions.took(change),
            (Ok(()), None) => {}
            (Err(error), _) => {
                screen.error = Some(error);
                // A role or member Add put in isn't there after all.
                let page = &mut screen.permissions;
                if !page.has(&page.selected) {
                    page.selected = page.everyone.clone();
                }
            }
        }
    }

    pub(super) fn overwrite_names(&mut self, room: String, members: Vec<RoleMember>) {
        if let Some(screen) = self
            .state
            .channel_settings
            .as_mut()
            .filter(|screen| screen.room == room)
        {
            for member in members {
                let page = &mut screen.permissions;
                page.names.retain(|known| known.id != member.id);
                page.names.push(member);
            }
        }
    }

    /// Takes members the picker found, if it's still asking for them.
    /// Whether it was.
    pub(super) fn overwrite_candidates(
        &mut self,
        server: &str,
        query: &str,
        members: &[RoleMember],
    ) -> bool {
        let Some(adding) = self
            .state
            .channel_settings
            .as_mut()
            .filter(|screen| screen.server == server)
            .and_then(|screen| screen.permissions.adding.as_mut())
            .filter(|adding| adding.query == query)
        else {
            return false;
        };
        adding.found = members.to_vec();
        true
    }

    /// Keeps the open settings to what this account may still change, as
    /// a new snapshot says, and takes overwrites changed elsewhere.
    #[cfg(feature = "discord")]
    pub(super) fn follow_channel_settings(&mut self) -> Vec<Effect> {
        // While Discord is away nothing may change, but the draft waits
        // for it rather than closing with the settings.
        if !self.state.discord_online {
            return vec![];
        }
        let Some(room) = self
            .state
            .channel_settings
            .as_ref()
            .map(|screen| screen.room.clone())
        else {
            return vec![];
        };
        let sections = self.channel_sections(&room);
        let overwrites = self.snapshot_overwrites(&room);
        let Some(screen) = self.state.channel_settings.as_mut() else {
            return vec![];
        };
        let (Some(overwrites), true) = (overwrites, sections.contains(&screen.section)) else {
            self.state.channel_settings = None;
            return vec![];
        };
        screen.permissions.follow(overwrites);
        let members = screen.permissions.unnamed();
        if members.is_empty() {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::OverwriteNames { room, members },
        ))]
    }
}

/// Something done to a forum's options in Overview.
fn forum_input(forum: &mut crate::chat::ForumOptions, input: ChannelInput) {
    use crate::chat::ForumTagDraft;
    match input {
        ChannelInput::ForumLayout(layout) if layout <= 2 => forum.layout = layout,
        ChannelInput::ForumSort(sort) if sort <= 1 => forum.sort = Some(sort),
        ChannelInput::MatchAll(on) => forum.match_all = on,
        ChannelInput::RequireTag(on) => forum.require_tag = on,
        ChannelInput::PostSlowmode(seconds) if seconds <= places::SLOWMODE_MOST => {
            forum.post_slowmode = seconds;
        }
        ChannelInput::Reaction(key) => forum.reaction = forum_emoji(&key),
        ChannelInput::AddTag if forum.tags.len() < FORUM_TAGS_MOST => {
            forum.tags.push(ForumTagDraft::default());
        }
        ChannelInput::TagName(at, text) => {
            if let Some(tag) = forum.tags.get_mut(at) {
                tag.name = text.chars().take(FORUM_TAG_NAME_LIMIT).collect();
            }
        }
        ChannelInput::TagEmoji(at, key) => {
            if let Some(tag) = forum.tags.get_mut(at) {
                tag.emoji = forum_emoji(&key);
            }
        }
        ChannelInput::TagModerated(at) => {
            if let Some(tag) = forum.tags.get_mut(at) {
                tag.moderated = !tag.moderated;
            }
        }
        ChannelInput::RemoveTag(at) if at < forum.tags.len() => {
            forum.tags.remove(at);
        }
        _ => {}
    }
}

/// An emoji's key as a forum keeps it: a character, or a colon and a custom
/// one's id, without the name Discord doesn't send back.
fn forum_emoji(key: &str) -> String {
    match key.split_once(':') {
        Some((_, id)) => format!(":{id}"),
        None => key.trim().chars().take(16).collect(),
    }
}

/// The id and the character Discord takes for it, never both.
fn forum_emoji_sent(kept: &str) -> (Option<&str>, Option<&str>) {
    match kept.strip_prefix(':') {
        Some(id) => (Some(id), None),
        None => (None, Some(kept).filter(|character| !character.is_empty())),
    }
}

/// The fields of a channel's extras that changed, by Discord's names, for
/// a save to send; none when none did.
fn overview_patch(
    was: &ChannelSettings,
    now: &ChannelSettings,
    kind: ChannelKind,
) -> Option<serde_json::Value> {
    use serde_json::json;
    let mut patch = serde_json::Map::new();
    // A text channel's go with every save.
    if kind != ChannelKind::Text {
        if was.slowmode != now.slowmode {
            patch.insert("rate_limit_per_user".into(), json!(now.slowmode));
        }
        if was.nsfw != now.nsfw {
            patch.insert("nsfw".into(), json!(now.nsfw));
        }
    }
    let (was, now) = (&was.extras, &now.extras);
    if let (Some(was), Some(now)) = (was.thread, now.thread) {
        if was.archive != now.archive {
            patch.insert("auto_archive_duration".into(), json!(now.archive));
        }
        if was.invitable != now.invitable {
            patch.insert("invitable".into(), json!(now.invitable));
        }
    }
    if was.kind != now.kind {
        patch.insert("type".into(), json!(now.kind));
    }
    if was.video_quality != now.video_quality
        && let Some(mode) = now.video_quality
    {
        patch.insert("video_quality_mode".into(), json!(mode));
    }
    if was.archive != now.archive
        && let Some(minutes) = now.archive
    {
        patch.insert("default_auto_archive_duration".into(), json!(minutes));
    }
    if let (Some(was), Some(now)) = (&was.forum, &now.forum) {
        if was.tags != now.tags {
            let tags: Vec<_> = now
                .tags
                .iter()
                .map(|tag| {
                    let (id, character) = forum_emoji_sent(&tag.emoji);
                    let mut body = json!({
                        "name": tag.name.trim(),
                        "moderated": tag.moderated,
                        "emoji_id": id,
                        "emoji_name": character,
                    });
                    if let Some(id) = &tag.id {
                        body["id"] = json!(id);
                    }
                    body
                })
                .collect();
            patch.insert("available_tags".into(), json!(tags));
        }
        if was.reaction != now.reaction {
            patch.insert(
                "default_reaction_emoji".into(),
                match forum_emoji_sent(&now.reaction) {
                    (None, None) => serde_json::Value::Null,
                    (id, character) => json!({"emoji_id": id, "emoji_name": character}),
                },
            );
        }
        if was.layout != now.layout {
            patch.insert("default_forum_layout".into(), json!(now.layout));
        }
        if was.sort != now.sort {
            patch.insert("default_sort_order".into(), json!(now.sort));
        }
        if was.match_all != now.match_all {
            let setting = if now.match_all {
                "match_all"
            } else {
                "match_some"
            };
            patch.insert("default_tag_setting".into(), json!(setting));
        }
        if was.post_slowmode != now.post_slowmode {
            patch.insert(
                "default_thread_rate_limit_per_user".into(),
                json!(now.post_slowmode),
            );
        }
    }
    let flags = channel_flags(now);
    if flags != channel_flags(was) {
        patch.insert("flags".into(), json!(flags));
    }
    (!patch.is_empty()).then_some(serde_json::Value::Object(patch))
}

/// A channel's flags with what Overview has of them put in, the others as
/// Discord sent them.
fn channel_flags(extras: &crate::chat::ChannelExtras) -> u64 {
    let with = |flags: u64, bit: u64, on: bool| if on { flags | bit } else { flags & !bit };
    let mut flags = with(extras.flags, SPOILER_CHANNEL, extras.spoiler);
    flags = with(flags, HIDES_MEDIA_OPTIONS, extras.hides_media);
    match &extras.forum {
        Some(forum) => with(flags, REQUIRE_TAG, forum.require_tag),
        None => flags,
    }
}
