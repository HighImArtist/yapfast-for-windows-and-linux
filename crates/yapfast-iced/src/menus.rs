//! Context menus (a message's, the composer's, a place's, someone's). While
//! one is open it has the keys: the window's focus goes to [`NOBODY`]. A
//! row may have a submenu (mute times, notification levels, roles, servers
//! to invite to, apps, channels to move to). By default it opens beside the
//! menu, as Discord's do, under the pointer, on a click, or with Right; Left
//! or Escape closes it, and a row whose submenu is a choice of how (a mute's
//! times) does its own thing when clicked itself. Chosen in Appearance, it
//! folds down under its row instead, inside the menu, on a click, Enter,
//! Space or Right, one at a time, its chevron turning down and the menu
//! sliding taller; another click, Left or Escape folds it.

use std::time::{Duration, Instant};

use crate::widgets::scroll_view;
use iced::{
    Element, Length, Padding, Point, Rectangle, Size, Task, Vector,
    advanced::widget::{Id, Operation, operation::Scrollable},
    keyboard::{self, key},
    widget::{
        Space, column, container, mouse_area, opaque, operation, row, scrollable::AbsoluteOffset,
        stack, text,
    },
};
use yapfast_core::application::{Action, FormItem, FormLook, MenuChoice, SettingsPage, ThreadFrom};

use crate::{
    app::{App, Message, NOBODY},
    controls::{Item, Light, menu_panel_over},
    ctx::Ctx,
    field::MenuEdit,
    picker::{Tab, Target},
    pictures::Icon,
    style::blend,
    widgets::{Anchor, Place, RightPress},
};
use yapfast_core::i18n::{self, tr};

/// How far a menu stays in from the window's edges.
const MENU_MARGIN: f32 = 8.0;
/// The Roles submenu's scrollable, and its rows' height, which
/// [`RevealRole`] counts on.
const ROLE_LIST: &str = "menu-roles";
const ROLE_ROW_HEIGHT: f32 = 36.0;
/// The field over the roles that searches them, and its height with the
/// room under it.
pub const ROLE_SEARCH: &str = "menu-role-search";
const ROLE_SEARCH_HEIGHT: f32 = 42.0;

/// A message's menu's width; the composer's is wider.
pub const WIDTH: f32 = 224.0;
pub const FIELD_WIDTH: f32 = 255.0;
/// How many of the reactions this device uses most a message's menu
/// offers over its rows (the core fills them with Discord's until it has
/// reacted); the first three are on its hover bar.
pub const QUICK: usize = 4;
/// How many of this account's emoji Add Reaction lists, as Discord's does.
const MENU_REACTIONS: usize = 12;

/// An open context menu.
pub struct Menu {
    pub at: Point,
    pub rows: Vec<MenuRow>,
    /// The row lit by the pointer or the arrow keys.
    pub lit: Option<usize>,
    /// The message's item, for a message's menu.
    pub item: Option<String>,
    /// A message's menu in the timeline, opened before its room's apps'
    /// commands came: its Apps row goes in once they have.
    pub apps_due: bool,
    /// The quick reactions above the rows, the most used first, taken as
    /// it opens; none for a menu without them.
    pub reactions: Vec<String>,
    /// The place whose menu it is (`place_menus.rs`), and whether it's a
    /// server's header menu.
    pub place: Option<String>,
    pub header: bool,
    /// Where Discord's client says someone's menu was opened from.
    pub location: &'static str,
    /// How its point is read, and its width.
    pub anchor: Anchor,
    pub width: f32,
    /// Someone in a call, by its room and their network id.
    pub voice: Option<(String, String)>,
    /// The row whose submenu shows, and the submenu's row the keys light.
    pub sub: Option<usize>,
    pub sub_lit: Option<usize>,
    /// Only that submenu shows, without the menu: a profile's Add role.
    pub alone: bool,
    /// What the Roles submenu is searched for.
    pub role_search: String,
    /// Folding down: the row whose list is folding up as another opens or
    /// it's closed, and when the last one began to move.
    pub closing: Option<usize>,
    pub moved: Option<Instant>,
    /// A submenu's row right-clicked, and its own choices beside the
    /// submenu (a folder's server's), with the row the keys light.
    pub side: Option<(usize, Vec<MenuRow>)>,
    pub side_lit: Option<usize>,
    /// How far down its rows are scrolled, when it's taller than the
    /// window: a submenu opens beside its row where it shows.
    pub scrolled: f32,
    /// How wide its rows need it, and each row's submenu, measured once
    /// as it first shows: the words don't change while it's open.
    pub fits: std::cell::OnceCell<Vec<f32>>,
    /// Plugins' rows past the menu's few ([`plugin_rows_shown`]), which its
    /// More from plugins row opens under itself.
    #[cfg(feature = "plugins")]
    pub more_plugins: Vec<MenuRow>,
    /// The window it shows in and that window's room, for a menu opened
    /// in a call's pop-out (`call::popout`); none in Yapfast's own.
    pub window: Option<(iced::window::Id, Size)>,
}

impl Menu {
    /// A menu of `rows` opening at the pointer at `at`.
    pub fn new(at: Point, rows: Vec<MenuRow>) -> Self {
        #[cfg(feature = "plugins")]
        let (rows, more_plugins) = plugin_rows_folded(plugin_rows_tidied(rows));
        Self {
            #[cfg(feature = "plugins")]
            more_plugins,
            at,
            rows,
            lit: None,
            item: None,
            apps_due: false,
            reactions: Vec::new(),
            place: None,
            header: false,
            location: crate::person_menu::CONTEXT_MENU,
            anchor: Anchor::Pointer,
            width: WIDTH,
            voice: None,
            sub: None,
            sub_lit: None,
            alone: false,
            role_search: String::new(),
            closing: None,
            moved: None,
            side: None,
            side_lit: None,
            scrolled: 0.0,
            fits: Default::default(),
            window: None,
        }
    }

    /// Whether its rows leave room for an icon or tick: a message's always,
    /// others when a row has one.
    fn slot(&self) -> bool {
        let radio = self
            .rows
            .iter()
            .any(|row| matches!(row.check, crate::controls::Check::Radio(_)));
        (self.place.is_none() && !radio)
            || ticks(&self.rows)
            || self.rows.iter().any(|row| row.icon.is_some())
    }

    /// How wide the menu shows when its submenus fold down inside it: its
    /// own width, widening with a list as it slides open if the list needs
    /// more room, and narrowing back as it folds.
    fn fit_folding(&self, open: f32) -> f32 {
        let own = self.fit(None);
        let fits = self.fits.get().map(Vec::as_slice).unwrap_or_default();
        let list = |row: Option<usize>| {
            row.and_then(|row| fits.get(row + 1))
                .filter(|fit| **fit > 0.0)
                .map_or(own, |fit| (fit + LIST_INDENT).max(own))
        };
        let (opening, closing) = (list(self.sub), list(self.closing));
        (closing + (opening - closing) * open).ceil()
    }

    /// How far the moving list has gone, 0 to 1, eased.
    fn openness(&self, now: Instant, slides: bool) -> f32 {
        match self.moved {
            Some(moved) if slides => {
                let t = (now.saturating_duration_since(moved).as_secs_f32()
                    / FOLD_TIME.as_secs_f32())
                .clamp(0.0, 1.0);
                // ease-in-out, as Slint's menus did
                t * t * (3.0 - 2.0 * t)
            }
            _ => 1.0,
        }
    }

    /// Whether its submenus fold down inside it.
    fn folds(&self, layout: &crate::layout::Layout) -> bool {
        !self.alone && folds(layout)
    }

    /// Shows the roles with `search` in their names, all of them without
    /// one, and lights the first found.
    fn search_roles(&mut self, search: String) {
        let words = search.trim().to_lowercase();
        for row in self.rows.iter_mut().filter(|row| row.opens_roles()) {
            for role in &mut row.submenu {
                role.hidden = !role.label.to_lowercase().contains(&words);
            }
        }
        self.role_search = search;
        self.sub_lit = self
            .sub
            .filter(|_| !words.is_empty())
            .and_then(|sub| step(&self.rows.get(sub)?.submenu, 0, 1));
    }

    /// Opens row `index`'s list under it, folding up the one open, or
    /// folds it up if it's the one open.
    fn toggle(&mut self, index: usize) {
        let now = Instant::now();
        if self.sub == Some(index) {
            self.closing = Some(index);
            self.sub = None;
        } else {
            self.closing = self.sub;
            self.sub = Some(index);
        }
        self.moved = Some(now);
        self.search_roles(String::new());
        self.sub_lit = None;
        self.side = None;
        self.side_lit = None;
        self.lit = Some(index);
    }

    /// How wide the menu (`None`) or row `sub`'s submenu shows.
    fn fit(&self, sub: Option<usize>) -> f32 {
        let fits = self.fits.get_or_init(|| {
            std::iter::once(fit(&self.rows, self.slot()))
                .chain(self.rows.iter().map(|row| {
                    if row.submenu.is_empty() {
                        0.0
                    } else {
                        fit(&row.submenu, ticks(&row.submenu))
                    }
                }))
                .collect()
        });
        match sub {
            None => fits[0].max(self.width),
            Some(sub) => fits.get(sub + 1).copied().unwrap_or(0.0).max(SUB_WIDTH),
        }
    }

    pub fn anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// What a chosen row acts in: the menu without its rows.
    fn context(&self) -> Context {
        Context {
            at: self.at,
            item: self.item.clone(),
            place: self.place.clone(),
            location: self.location,
            voice: self.voice.clone(),
        }
    }
}

/// What a menu's chosen row acts in.
pub struct Context {
    pub at: Point,
    pub item: Option<String>,
    pub place: Option<String>,
    pub location: &'static str,
    pub voice: Option<(String, String)>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum MenuAct {
    /// Takes a kept deleted row off the timeline.
    #[cfg(feature = "plugins")]
    HideDeleted,
    /// A row a plugin added, telling it what was chosen.
    #[cfg(feature = "plugins")]
    Plugin(yapfast_core::plugins::Input),
    /// A row from a plugin's `menu.message` or `menu.user` drawing: pressing
    /// its button.
    #[cfg(feature = "plugins")]
    PluginAct(crate::plugin_slots::Scope, crate::plugin_tree::Act),
    /// A server's or a DM's Plugins row, which folds the plugins that are on
    /// open under itself, each with whether it runs there; its `key` is the
    /// place (a server's id, or `dms`).
    #[cfg(feature = "plugins")]
    PluginsHere,
    /// One of those plugins, by its id in `key`: its checkbox turns it on or
    /// off in the menu's place.
    #[cfg(feature = "plugins")]
    PluginHere,
    /// The row plugins' rows past a menu's few fold under: it opens them
    /// under itself, in the same menu, and shuts them.
    #[cfg(feature = "plugins")]
    MorePlugins,
    AddReaction,
    /// Reacts with the emoji in the row's `key`.
    ReactWith,
    ViewReactions,
    /// Takes everyone's reactions off, or those with the row's `key`.
    ClearReactions,
    ClearReaction,
    SearchGoogle,
    /// The role in the row's `key`, written in the composer, or opened in the
    /// settings of its server.
    MentionRole,
    RoleSettings(String),
    /// A row of a form's in the server's settings, as its button of this key.
    ServerForm,
    Edit,
    Reply,
    Forward,
    CopyText,
    CopySelection,
    EndPoll,
    /// Sends a message that didn't go again, or takes it out.
    Resend,
    Unsend,
    /// Pin, or unpin.
    Pin,
    /// Publish to the channels following an announcement channel.
    Publish,
    MarkUnread,
    CopyLink,
    CopyId,
    Delete,
    /// Delete without asking, as Shift and the hover bar's Delete do.
    DeleteNow,
    Field(crate::composer::Writing, MenuEdit),
    /// Opens the room in the row's key.
    OpenRoom,
    /// Its rows about spelling and suggestions; the word or the language is
    /// the row's key.
    Write(crate::composer::Writing, crate::spell::Act),
    /// The composer's + menu.
    Upload,
    /// Create Thread, from the composer's + or a message; View Thread.
    NewThread,
    ViewThread,
    NewPoll,
    Place(yapfast_core::application::MenuChoice),
    /// A row of someone's menu (`person_menu.rs`).
    Person(yapfast_core::application::MenuChoice),
    /// A change to the place's notifications: a mute for a time, a level,
    /// a server's switch.
    Notify(yapfast_core::chat::NotificationChange),
    /// A DM muted for a time, its own or the person's.
    MuteDm(yapfast_core::chat::Muting),
    /// Every channel of a community server shown, or only those followed.
    ShowAll,
    /// The rows that carry what they're about in their `key`: a role
    /// given or taken, a server to invite to, an app's command, a voice
    /// channel to move to.
    Role,
    InviteTo,
    App,
    MoveTo,
    /// One of a server's scheduled events, which only shows, or opens the
    /// row that copies its id.
    Event,
    /// A message's picture or video, by its place in the row's `key`:
    /// copied, saved, its address copied or opened.
    CopyImage,
    SaveMedia,
    CopyMediaLink,
    OpenMediaLink,
    /// A link in the message's text, its address in the row's `key`:
    /// copied or opened.
    CopyTextLink,
    OpenTextLink,
    /// What the submenu of a server's event does, its id in the row's
    /// `key`: adds it to a calendar, or starts, ends or cancels it.
    ServerEvent(crate::place_menus::EventAct),
    /// Reads the message aloud, or stops.
    Speak,
    /// Among this account's favourites or out of them: the emoji the row's
    /// `key` names as Discord does, the sticker with that id, or the
    /// message's GIF at that place.
    FavoriteEmoji,
    FavoriteSticker,
    FavoriteGif,
    /// The + under the servers: joining one, or making one.
    AddServer {
        new: bool,
    },
    /// A page of a server's settings, from the list beside Server Settings.
    SettingsPage(yapfast_core::chat::SettingsSection),
    /// An activity's more menu on a profile's card: the full profile's
    /// Activity tab, and one's own game's privacy.
    AllActivity,
    ActivityPrivacy,
    /// An order of the search's Sort menu, by its row's `key`.
    SearchSort,
    /// Where a search from a DM looks, by its row's `key`.
    SearchDms,
    /// A search result's own rows, its item their key.
    FoundPin,
    FoundUnread,
    FoundDelete,
    /// A game the detected games' menu lists, by its name in the row's
    /// `key`: never shown as the game played.
    BlockGame,
    /// A server of a folder's Servers list, by its row's `key`: it opens,
    /// as its icon on the rail does.
    GoServer,
    ViewServerIcon,
    /// A submenu's row that opens the choices beside it, as a right click on
    /// a folder's server does: Move to...'s Category and Folder.
    OpenSide,
    /// A channel or category moved where the row says, and a server or
    /// folder of the rail.
    MoveChannel(yapfast_core::application::Landing),
    MoveServer {
        target: String,
        before: Option<bool>,
    },
    /// A change to the notifications of the server in the row's `key`,
    /// from its own choices beside a folder's Servers list: that server
    /// alone, not the folder.
    NotifyServer(yapfast_core::chat::NotificationChange),
    /// A box of the inbox's Mentions filter, by its row's `key`.
    MentionsFilter,
    /// A row of the menu on the account card's streamer mode pill, by its
    /// `key` (`privacy_notice`).
    Streamer,
    /// A slider in a call menu, with its current percentage.
    Volume(yapfast_core::volume::Kind, u32),
    /// The participant id for watching a stream is in the row's key.
    WatchStream {
        alongside: bool,
    },
    StopWatching,
    StopSharing,
    /// A large stream's zoom, a slider in percent, and whether it fills its
    /// place.
    StreamZoom(u32),
    ToggleFill,
    /// Stream Attenuation's tick and its strength's slider, in percent.
    ToggleAttenuation,
    Attenuation(u8),
    ToggleOwnScreen,
    /// Whether its tile pauses while the window hasn't the focus.
    TogglePauseOwnScreen,
    /// The privacy code of the stream of whoever its key says.
    StreamCode,
    /// This account's own camera in a call: whether its tile shows, a look
    /// at it before it's on, and the settings with it.
    ToggleOwnCamera,
    PreviewCamera,
    VoiceSettings,
    /// Someone's profile, by their id in the row's key.
    ShowPerson,
    /// Whether a forum's new posts are new to this account.
    NewPosts,
    /// A soundboard sound's own, by its id in the row's key.
    Sound(crate::call::popups::soundboard::SoundAct),
    /// The tile in the row's key large in the call, or no longer.
    FocusTile,
    /// Whether the call's grid shows those without a picture.
    ToggleNonVideo,
    StreamResolution(yapfast_core::voice::Resolution),
    StreamFps(u32),
    ChangeStream,
    StreamAudio,
    /// A call tile popped out into a window of its own, the tile by its
    /// row's `key` (`call::popout::key`).
    PopOut,
}

#[derive(Clone)]
pub struct MenuRow {
    pub act: MenuAct,
    pub label: std::borrow::Cow<'static, str>,
    /// Its icon; a row without one keeps its room where another row of
    /// the menu has one.
    pub icon: Option<Icon>,
    pub danger: bool,
    /// A line above it.
    pub separated: bool,
    /// Shown greyed, not to be chosen.
    pub disabled: bool,
    /// A second line under it, and its tick or checkbox.
    pub subtitle: Option<std::borrow::Cow<'static, str>>,
    pub check: crate::controls::Check,
    /// What the row is about, for the acts that need it (a role's or a
    /// server's id, a command, a channel).
    pub key: String,
    /// The submenu it opens beside it; empty for none.
    pub submenu: Vec<MenuRow>,
    /// What a click on the row itself does instead of opening its submenu,
    /// as a mute row mutes until it's turned back on.
    pub click: Option<MenuAct>,
    /// What a right click on it opens beside its submenu: a folder's
    /// server's own choices. Empty for none.
    pub side: Vec<MenuRow>,
    /// The key that chooses it while the menu is open, shown at its end.
    pub shortcut: Option<Shortcut>,
    /// A role the search over it leaves out.
    pub hidden: bool,
    /// Its key is an emoji's, shown where an icon goes.
    pub emoji: bool,
}

/// A key that chooses a message menu's row, shown at the row's end as
/// Slack's message menu shows its keys. They're the keys that act on a
/// message stepped on with the keyboard (`timeline/keys.rs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shortcut {
    /// A letter, lowercase.
    Char(char),
    /// Delete, or Backspace.
    Delete,
    /// The keys that do the same without the menu, only shown.
    Hint(&'static str),
}

impl Shortcut {
    /// What the row shows.
    pub fn label(self) -> String {
        match self {
            Self::Char(c) => c.to_uppercase().collect(),
            Self::Delete => tr("Del").into(),
            Self::Hint(keys) => keys.into(),
        }
    }

    /// Whether `key` is this one.
    pub fn pressed(self, key: &keyboard::Key) -> bool {
        match (self, key.as_ref()) {
            (Self::Delete, keyboard::Key::Named(named)) => {
                matches!(named, key::Named::Delete | key::Named::Backspace)
            }
            (Self::Char(c), keyboard::Key::Character(text)) => text.to_lowercase().chars().eq([c]),
            _ => false,
        }
    }
}

impl MenuAct {
    /// Whether the row is a slider, which moves rather than being chosen.
    fn slides(&self) -> bool {
        matches!(
            self,
            Self::Volume(..) | Self::Attenuation(_) | Self::StreamZoom(_)
        )
    }
}

impl MenuRow {
    /// Whether the keys can light it.
    fn reachable(&self) -> bool {
        !self.disabled && !self.hidden
    }

    fn opens_roles(&self) -> bool {
        matches!(
            self.act,
            MenuAct::Person(MenuChoice::Roles) | MenuAct::Place(MenuChoice::Roles)
        )
    }

    /// A row with its icon.
    pub fn new(act: MenuAct, label: &'static str, icon: Icon) -> Self {
        Self {
            icon: Some(icon),
            ..Self::plain(act, label)
        }
    }

    /// A row without an icon.
    pub fn plain(act: MenuAct, label: impl Into<std::borrow::Cow<'static, str>>) -> Self {
        Self {
            act,
            label: label.into(),
            icon: None,
            danger: false,
            separated: false,
            disabled: false,
            subtitle: None,
            check: crate::controls::Check::None,
            key: String::new(),
            submenu: Vec::new(),
            click: None,
            side: Vec::new(),
            emoji: false,
            shortcut: None,
            hidden: false,
        }
    }

    /// The row with `key`.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }

    /// The row naming the keys that do the same without the menu.
    pub fn hint(self, keys: &'static str) -> Self {
        self.shortcut(Shortcut::Hint(keys))
    }

    /// The row chosen by `shortcut` too.
    fn shortcut(mut self, shortcut: Shortcut) -> Self {
        self.shortcut = Some(shortcut);
        self
    }
}

/// A submenu's width, the composer's menu's.
pub const SUB_WIDTH: f32 = FIELD_WIDTH;
/// Between a menu and its submenu.
pub(crate) const SUB_GAP: f32 = 4.0;
/// A menu's padding, which lifts a submenu so its first row is level with
/// the row that opened it.
pub(crate) const PAD: f32 = 9.0;
/// How far a list folded down under its row stands in, and how long it
/// takes to slide open or shut, as the Slint menus' lists.
const LIST_INDENT: f32 = 12.0;
const FOLD_TIME: Duration = Duration::from_millis(120);

/// Whether a submenu opens beside its menu, rather than folding down under
/// its row, for anyone who hasn't chosen: beside, as Discord's client opens
/// them. The one place the default lives.
pub const SUBMENUS_BESIDE: bool = true;

/// Whether submenus fold down inside the menu, as they do when the person
/// chose that in Appearance.
pub fn folds(layout: &crate::layout::Layout) -> bool {
    !layout.submenus_beside.unwrap_or(SUBMENUS_BESIDE)
}

/// Whether a folding list slides, or snaps, as it does with Reduce motion.
fn slides(layout: &crate::layout::Layout) -> bool {
    layout.submenus_slide.unwrap_or(true) && !layout.reduced_motion()
}

/// Frames while a list folding down is moving, and only then.
pub fn subscription(app: &App) -> Option<iced::Subscription<Message>> {
    let menu = app.win.menu.as_ref()?;
    let moving = slides(&app.layout)
        && menu
            .moved
            .is_some_and(|moved| moved.elapsed() < FOLD_TIME + Duration::from_millis(20));
    moving.then(|| iced::window::frames().map(|_| Message::Menu(Event::Frame)))
}

/// What's done in the open menu, its submenu and a message's hover bar.
#[derive(Clone, Debug)]
pub enum Event {
    /// The menu's row under the pointer or the keys, by its place.
    Light(usize),
    /// A frame while a list folding down moves.
    Frame,
    Choose(usize),
    /// A menu taller than the window was scrolled this far down.
    Scrolled(f32),
    /// A right click on a plugin's row: pinned to always show, or unpinned.
    #[cfg(feature = "plugins")]
    Pin(usize),
    /// The open submenu's row under the pointer, or chosen.
    SubLight(usize),
    SubChoose(usize),
    /// The Roles submenu's search changed, and Enter in it.
    RoleSearch(String),
    RoleEnter,
    /// A right click on the open submenu's row: its own choices beside it.
    SideOpen(usize),
    /// The row of those choices under the pointer, or chosen.
    SideLight(usize),
    SideChoose(usize),
    Close,
    /// A button of a message's hover bar: what it does, to which message,
    /// and where what it opens goes.
    Act(Box<MenuAct>, String, Point),
    /// One of the menu's quick reactions.
    React(String, String),
    /// A right click on what has only an id to copy: the row's words, and
    /// the id.
    Id(&'static str, String),
    /// A right click on a row of the form in the server's settings, by its
    /// place there.
    FormMenu(usize),
}

/// What each of the menu's events does.
pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Light(index) => menu_light(app, index),
        Event::Frame => {
            if let Some(menu) = &mut app.win.menu
                && menu.moved.is_some_and(|moved| moved.elapsed() >= FOLD_TIME)
            {
                menu.moved = None;
                menu.closing = None;
            }
            Task::none()
        }
        Event::RoleSearch(search) => {
            if let Some(menu) = &mut app.win.menu {
                menu.search_roles(search);
            }
            Task::none()
        }
        Event::RoleEnter => match app.win.menu.as_ref().and_then(|menu| menu.sub_lit) {
            Some(lit) => choose_sub(app, lit),
            None => Task::none(),
        },
        Event::SubLight(index) => {
            if let Some(menu) = &mut app.win.menu {
                menu.sub_lit = Some(index);
                if menu.folds(&app.layout) {
                    menu.lit = None;
                }
            }
            Task::none()
        }
        Event::SubChoose(index) => choose_sub(app, index),
        Event::SideOpen(index) => {
            if let Some(menu) = &mut app.win.menu
                && let Some(side) = menu
                    .sub
                    .and_then(|sub| menu.rows.get(sub)?.submenu.get(index))
                    .map(|row| row.side.clone())
                    .filter(|side| !side.is_empty())
            {
                menu.sub_lit = Some(index);
                menu.side = Some((index, side));
                menu.side_lit = None;
            }
            Task::none()
        }
        Event::SideLight(index) => {
            if let Some(menu) = &mut app.win.menu {
                menu.side_lit = Some(index);
            }
            Task::none()
        }
        Event::SideChoose(index) => choose_side(app, index),
        Event::Choose(index) => {
            // Shift and a click on Delete message deletes without asking,
            // as the hover bar's Delete under Shift does.
            if app.modifiers.shift()
                && let Some(menu) = &mut app.win.menu
                && let Some(row) = menu.rows.get_mut(index)
                && matches!(row.act, MenuAct::Delete)
            {
                row.act = MenuAct::DeleteNow;
            }
            choose(app, index)
        }
        Event::Scrolled(down) => {
            if let Some(menu) = &mut app.win.menu {
                menu.scrolled = down;
            }
            Task::none()
        }
        #[cfg(feature = "plugins")]
        Event::Pin(index) => {
            toggle_pin(app, index);
            Task::none()
        }
        Event::Act(act, item, at) => self::act(app, *act, item, at, None),
        Event::Close => {
            app.win.menu = None;
            crate::composer::refocus(app)
        }
        Event::Id(label, id) => show_rows(app, vec![copy_id(label, &id)]),
        Event::FormMenu(place) => open_form_menu(app, place),
        Event::React(item, key) => {
            app.win.menu = None;
            app.client.dispatch(Action::React { item, key });
            app.cue(yapfast_core::themes::media::SoundSlot::ReactionAdd);
            let at = app.pressed.get();
            app.themes.particle_event(
                &app.theme.id,
                yapfast_core::themes::package::art::Trigger::ReactionAdded,
                Some((at.x, at.y)),
            );
            Task::batch([app.sync(), crate::composer::refocus(app)])
        }
    }
}

/// Whether this account may add a reaction nobody added yet in row
/// `index`'s timeline, which Add reaction and the quick reactions need.
pub fn adds_reactions(app: &App, index: usize) -> bool {
    crate::message::reacts(app.ctx(), index) == yapfast_core::chat::Reacts::Any
}

/// A right click on a message: what one may do with it.
/// A kept deleted row's menu: its text and id to copy, and the way to take it
/// off the timeline. Nothing for a row deleted any other way.
#[cfg_attr(
    feature = "plugins",
    allow(
        clippy::needless_return,
        reason = "each build's half ends in its own answer"
    )
)]
fn deleted_menu(
    app: &mut App,
    message: &yapfast_core::chat::ChatMessage,
    at: Point,
) -> Task<Message> {
    #[cfg(feature = "plugins")]
    {
        let row = MenuRow::new;
        let mut rows = Vec::new();
        if !message.body.is_empty() {
            rows.push(row(MenuAct::CopyText, "Copy text", Icon::Copy));
        }
        rows.push(row(MenuAct::CopyId, "Copy Message ID", Icon::Id));
        rows.push(MenuRow {
            separated: true,
            ..row(
                MenuAct::HideDeleted,
                "Hide this deleted message",
                Icon::EyeOff,
            )
        });
        app.win.menu = Some(Menu {
            item: Some(message.item.clone()),
            ..Menu::new(at, rows)
        });
        return iced::widget::operation::focus(crate::app::NOBODY);
    }
    #[cfg(not(feature = "plugins"))]
    {
        let _ = (app, message, at);
        Task::none()
    }
}

pub fn open_menu(app: &mut App, index: usize, at: Point) -> Task<Message> {
    let Some(message) = crate::timeline::row_message(app, index).cloned() else {
        return Task::none();
    };
    if message.deleted {
        return deleted_menu(app, &message, at);
    }
    let row = MenuRow::new;
    let state = app.client.state();
    let writes = crate::composer::composer_look(app.ctx()).enabled;
    let sent = message.delivery == yapfast_core::chat::Delivery::default();
    let reacts = message.can_react && adds_reactions(app, index);
    let developer = app.layout.developer_mode;
    // Discord's groups, in its order, a line between them.
    let mut selected = Vec::new();
    if crate::timeline::selection::copied_selection(app).is_some() {
        selected.push(row(MenuAct::CopySelection, tr("Copy"), Icon::Copy));
        selected.push(row(
            MenuAct::SearchGoogle,
            tr("Search with Google"),
            Icon::Search,
        ));
    }
    let mut reactions = Vec::new();
    if reacts {
        let room = reacting_room(app, index);
        let used = app.client.app.frequent_reactions_in(room, MENU_REACTIONS);
        let mut choices: Vec<MenuRow> = used
            .into_iter()
            .map(|key| emoji_row(MenuAct::ReactWith, key))
            .collect();
        choices.push(MenuRow {
            separated: true,
            ..row(MenuAct::AddReaction, tr("View More"), Icon::SmilePlus)
        });
        reactions.push(MenuRow {
            submenu: choices,
            click: Some(MenuAct::AddReaction),
            ..row(MenuAct::AddReaction, tr("Add Reaction"), Icon::SmilePlus)
                .shortcut(Shortcut::Char('a'))
        });
    }
    if !message.reactions.is_empty() {
        reactions.push(row(
            MenuAct::ViewReactions,
            tr("View Reactions"),
            Icon::Smile,
        ));
    }
    let mut answers = Vec::new();
    if message.can_edit && writes {
        answers.push(
            row(MenuAct::Edit, tr("Edit Message"), Icon::Pencil).shortcut(Shortcut::Char('e')),
        );
    }
    if message.can_reply && writes {
        answers.push(row(MenuAct::Reply, tr("Reply"), Icon::Reply).shortcut(Shortcut::Char('r')));
    }
    if message.can_forward && crate::forward::allowed(app.client.state()) {
        answers.push(
            row(MenuAct::Forward, tr("Forward"), Icon::Forward).shortcut(Shortcut::Char('f')),
        );
    }
    // A message someone wrote starts a thread, or leads to its own.
    if index < crate::timeline::ASIDE
        && app.client.app.can_start_threads()
        && message.can_reply
        && sent
        && message.thread.is_none()
    {
        answers.push(
            row(MenuAct::NewThread, tr("Create Thread"), Icon::Thread)
                .shortcut(Shortcut::Char('t')),
        );
    }
    if message.can_reply && message.thread.is_some() {
        answers.push(
            row(MenuAct::ViewThread, tr("View Thread"), Icon::Thread).shortcut(Shortcut::Char('t')),
        );
    }
    let mut about = Vec::new();
    if !message.body.is_empty() {
        about.push(
            row(MenuAct::CopyText, tr("Copy Text"), Icon::Copy).shortcut(Shortcut::Char('c')),
        );
    }
    if message.can_pin && sent {
        about.push(if message.pinned {
            row(MenuAct::Pin, tr("Unpin Message"), Icon::PinOff).shortcut(Shortcut::Char('p'))
        } else {
            row(MenuAct::Pin, tr("Pin Message"), Icon::Pin).shortcut(Shortcut::Char('p'))
        });
    }
    // The apps' message commands; not in the thread beside, whose room the
    // index isn't for, nor on an answer only this account sees or one still
    // to come.
    let takes_apps = index < crate::timeline::ASIDE
        && sent
        && message.flags & (crate::message::EPHEMERAL | crate::message::LOADING) == 0;
    let apps = takes_apps.then(|| apps_row(app)).flatten();
    let apps_due = takes_apps && apps.is_none();
    about.extend(apps);
    let failed = message.delivery == yapfast_core::chat::Delivery::Failed;
    if failed {
        about.push(row(MenuAct::Resend, tr("Resend Message"), Icon::Refresh));
    }
    if app.client.app.marks_unread(&message.item) {
        about.push(
            row(MenuAct::MarkUnread, tr("Mark Unread"), Icon::MessageCircle)
                .shortcut(Shortcut::Char('u')),
        );
    }
    let link = state.message_link(&message.item);
    if link.is_some() {
        about.push(
            row(MenuAct::CopyLink, tr("Copy Message Link"), Icon::Chain)
                .shortcut(Shortcut::Char('l')),
        );
    }
    if !message.body.is_empty() && crate::speak::has_voice() {
        let speaks = app
            .speaking
            .as_ref()
            .is_some_and(|speaking| speaking.item == message.item);
        let label = if speaks {
            tr("Stop Speaking Message")
        } else {
            tr("Speak Message")
        };
        about.push(row(MenuAct::Speak, label, Icon::Speaker).shortcut(Shortcut::Char('s')));
    }
    if message.poll.as_ref().is_some_and(|poll| poll.can_end) {
        about.push(row(MenuAct::EndPoll, tr("End Poll Now"), Icon::CircleStop));
    }
    if let Some(used) = &message.app_use {
        about.push(MenuRow {
            submenu: interaction_rows(used, &message.author),
            ..row(
                MenuAct::OpenSide,
                tr("View Interaction Info"),
                Icon::CircleInfoFilled,
            )
        });
    }
    let danger = |row: MenuRow| MenuRow {
        danger: true,
        ..row
    };
    let mut removing = Vec::new();
    if app.client.app.clears_reactions(&message.item) {
        let each = message
            .reactions
            .iter()
            .map(|reaction| reaction.key.clone());
        removing.push(MenuRow {
            submenu: each
                .map(|key| emoji_row(MenuAct::ClearReaction, key))
                .collect(),
            ..danger(row(MenuAct::ClearReaction, tr("Remove Reactions"), Icon::X))
        });
        removing.push(danger(row(
            MenuAct::ClearReactions,
            tr("Remove All Reactions"),
            Icon::X,
        )));
    }
    if failed {
        removing.push(danger(row(
            MenuAct::Unsend,
            tr("Delete Message"),
            Icon::Trash,
        )));
    } else if message.can_delete && writes {
        removing.push(danger(
            row(MenuAct::Delete, tr("Delete Message"), Icon::Trash).shortcut(Shortcut::Delete),
        ));
    }
    let ids = (link.is_some() && developer)
        .then(|| row(MenuAct::CopyId, tr("Copy Message ID"), Icon::Id));
    let recording = (message.voice.is_some() && !state.preview)
        .then(|| row(MenuAct::SaveMedia, tr("Save File"), Icon::Download).key("0".to_owned()));
    // Yapfast's own goes under Discord's.
    let own =
        (message.can_publish && sent).then(|| row(MenuAct::Publish, "Publish", Icon::Announcement));
    let mut rows = Vec::new();
    for mut group in [
        selected,
        reactions,
        answers,
        about,
        removing,
        ids.into_iter().collect(),
        recording.into_iter().collect(),
        own.into_iter().collect(),
    ] {
        if let Some(first) = group.first_mut() {
            first.separated = true;
        }
        rows.append(&mut group);
    }
    // The rows plugins add to a message's menu, under a line, after its own.
    #[cfg(feature = "plugins")]
    if !rows.is_empty()
        && let Some(overrides) = app.plugin_ui.clone()
    {
        use yapfast_core::plugins::ui::{NetworkName, Subject, Target};
        let granted = state
            .selected
            .as_deref()
            .map(|place| crate::plugins_ui::granted(app, place))
            .unwrap_or_default();
        // The author's roles where the member list knows them, for `when.role`.
        let author_roles =
            yapfast_core::discord::sender_user(&message.sender).and_then(|user| state.person(user));
        let subject = Subject {
            network: match state.selected_room().map(|room| room.network) {
                Some(yapfast_core::network::Network::Discord) => NetworkName::Discord,
                _ => NetworkName::Matrix,
            },
            own: message.own,
            dm: state.selected_room().is_some_and(|room| room.direct),
            has_attachment: !message.attachments.is_empty(),
            has_embeds: !message.embeds.is_empty(),
            voice: state.selected_room().is_some_and(|room| room.voice),
            is_bot: message.bot,
            roles: author_roles
                .as_ref()
                .map_or(&[][..], |member| &member.roles[..]),
            granted: &granted,
        };
        crate::plugins_ui::edit_rows(&overrides, Target::Message, &subject, &mut rows);
        rows.extend(crate::plugins_ui::rows(
            &overrides,
            Target::Message,
            &subject,
            &message.item,
        ));
        // A voice message's rows are about its recording, its first
        // attachment, named as a picture is (`<message>:0`).
        if message.voice.is_some() {
            rows.extend(crate::plugins_ui::rows(
                &overrides,
                Target::VoiceMessage,
                &subject,
                &format!("{}:0", message.item),
            ));
        }
    }
    // The rows a running plugin draws for a message's menu.
    #[cfg(feature = "plugins")]
    if !rows.is_empty() {
        rows.extend(crate::plugin_slots::menu_rows(
            state,
            yapfast_core::plugins::slots::Slot::MenuMessage,
            &message.item,
        ));
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        item: Some(message.item.clone()),
        apps_due,
        reactions: if reacts {
            let room = reacting_room(app, index);
            app.client.app.frequent_reactions_in(room, QUICK)
        } else {
            Vec::new()
        },
        ..Menu::new(at, rows)
    });
    // Its Apps follow the permissions as they are now.
    app.client.dispatch(Action::AskAppCommands);
    operation::focus(NOBODY)
}

/// The room a message's reactions go to: the open one, or for a row of the
/// thread beside, its own.
fn reacting_room(app: &App, index: usize) -> Option<&str> {
    let state = app.client.state();
    if index >= crate::timeline::ASIDE {
        state.aside.as_ref().map(|aside| aside.room.as_str())
    } else {
        state.selected.as_deref()
    }
}

/// A submenu's row about an emoji, by its key: its picture and its name.
fn emoji_row(act: MenuAct, key: String) -> MenuRow {
    MenuRow {
        emoji: true,
        ..MenuRow::plain(act, yapfast_core::emoji::shortcode(&key)).key(key)
    }
}

/// Ticks the open menu's roles as the member holds them now, or is to once
/// Discord answers: one it refused goes back.
pub fn menu_roles_sync(app: &mut App) {
    let core = &app.client.app;
    let Some(menu) = &mut app.win.menu else {
        return;
    };
    let person = |place: &String| {
        let room = core.state.rooms.iter().find(|room| room.id == *place);
        room.map_or_else(|| Some(place.clone()), |room| room.person.clone())
    };
    let user = match &menu.voice {
        Some((_, user)) => Some(user.clone()),
        None => menu.place.as_ref().and_then(person),
    };
    let mut roles = menu.rows.iter_mut().filter(|row| row.opens_roles());
    let place = match &menu.voice {
        Some((room, _)) => Some(room.as_str()),
        None => core.state.selected.as_deref(),
    };
    let (Some(row), Some(user), Some(place)) = (roles.next(), user, place) else {
        return;
    };
    let choices = core.role_choices(place, &user);
    for role in &mut row.submenu {
        if let Some(choice) = choices.iter().find(|choice| choice.role.id == role.key) {
            role.check = crate::controls::Check::Box(choice.held);
        }
    }
}

/// The open room's apps' message commands as a menu's Apps row; none
/// while there are none, or its index hasn't come.
fn apps_row(app: &App) -> Option<MenuRow> {
    let room = app.client.state().selected.as_deref()?;
    let apps: Vec<MenuRow> = app
        .client
        .app
        .commands_for_target(room, yapfast_core::application::CommandTarget::Message)
        .into_iter()
        .map(|command| MenuRow {
            subtitle: Some(command.app_name.into()),
            ..MenuRow::plain(MenuAct::App, command.name).key(command.command)
        })
        .collect();
    (!apps.is_empty()).then(|| MenuRow {
        submenu: apps,
        ..MenuRow::new(MenuAct::App, tr("Apps"), Icon::Slash)
    })
}

/// A message's menu opened before its room's apps' commands came: its
/// Apps row goes in where it would have been, once they have, and the
/// rest of the menu (a picture's rows, the light, an open submenu)
/// stays as it is.
pub fn menu_apps_sync(app: &mut App) -> Task<Message> {
    if !app.win.menu.as_ref().is_some_and(|menu| menu.apps_due) {
        return Task::none();
    }
    let Some(apps) = apps_row(app) else {
        return Task::none();
    };
    let Some(menu) = &mut app.win.menu else {
        return Task::none();
    };
    // After Copy Text and pinning, before the rest of their group.
    let after = menu.rows.iter().position(|row| {
        matches!(
            row.act,
            MenuAct::Resend | MenuAct::MarkUnread | MenuAct::CopyLink | MenuAct::EndPoll
        )
    });
    let at = after.unwrap_or(menu.rows.len());
    let mut apps = apps;
    if let Some(next) = menu.rows.get_mut(at) {
        apps.separated = std::mem::take(&mut next.separated);
    }
    menu.rows.insert(at, apps);
    menu.apps_due = false;
    // Rows after it moved down one.
    for index in [&mut menu.lit, &mut menu.sub].into_iter().flatten() {
        if *index >= at {
            *index += 1;
        }
    }
    menu.fits = Default::default();
    Task::none()
}

/// The pointer came onto a row: it's lit, and its submenu opens, or
/// another's closes.
pub fn menu_light(app: &mut App, index: usize) -> Task<Message> {
    if let Some(menu) = &mut app.win.menu {
        menu.lit = Some(index);
        // Folding down, a list opens on a click, not under the pointer.
        if menu.folds(&app.layout) {
            menu.sub_lit = None;
            return Task::none();
        }
        let opens = menu
            .rows
            .get(index)
            .is_some_and(|row| !row.submenu.is_empty() && !row.disabled);
        if menu.sub != Some(index) {
            menu.sub = opens.then_some(index);
            menu.search_roles(String::new());
            menu.side = None;
            menu.side_lit = None;
            if opens && menu.rows[index].opens_roles() {
                return operation::focus(ROLE_SEARCH);
            }
        }
    }
    Task::none()
}

/// A row of the open menu was chosen, by click or key.
pub fn choose(app: &mut App, index: usize) -> Task<Message> {
    // A greyed row does nothing, and the menu stays.
    let Some(row) = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.rows.get(index))
        .filter(|row| !row.disabled && !row.act.slides())
    else {
        return Task::none();
    };
    // The Plugins row folds its rows open or shut, and the menu stays.
    #[cfg(feature = "plugins")]
    if matches!(row.act, MenuAct::PluginsHere) {
        fold_plugins(app, index);
        return Task::none();
    }
    // So does More from plugins.
    #[cfg(feature = "plugins")]
    if matches!(row.act, MenuAct::MorePlugins) {
        fold_more_plugins(app, index);
        return Task::none();
    }
    if matches!(row.act, MenuAct::ToggleFill) {
        let window = app.win.menu.as_ref().and_then(|menu| menu.window);
        let window = window.map(|(id, _)| id);
        return crate::call::update(app, crate::call::Event::ToggleFill(window));
    }
    // Stream Attenuation shows or hides its strength under it.
    if matches!(row.act, MenuAct::ToggleAttenuation) {
        return crate::call::update(app, crate::call::Event::ToggleAttenuation);
    }
    // Folding down, one with a submenu opens its list under it, or folds
    // it up again.
    if !row.submenu.is_empty() && folds(&app.layout) {
        let roles = row.opens_roles();
        if let Some(menu) = &mut app.win.menu {
            menu.toggle(index);
            if roles && menu.sub.is_some() {
                return operation::focus(ROLE_SEARCH);
            }
        }
        return Task::none();
    }
    // One with a submenu opens it, unless clicking it does its own thing.
    if !row.submenu.is_empty() {
        match row.click.clone() {
            Some(click) => {
                let row = MenuRow {
                    act: click,
                    check: crate::controls::Check::None,
                    ..row.clone()
                };
                return pick(app, row, None);
            }
            None => {
                if let Some(menu) = &mut app.win.menu {
                    if menu.sub != Some(index) {
                        menu.side = None;
                        menu.side_lit = None;
                    }
                    menu.sub = Some(index);
                    menu.lit = Some(index);
                }
                return Task::none();
            }
        }
    }
    pick(app, row.clone(), Some(index))
}

/// A row of the open submenu was chosen.
pub fn choose_sub(app: &mut App, index: usize) -> Task<Message> {
    let Some(row) = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.rows.get(menu.sub?)?.submenu.get(index))
        .filter(|row| !row.disabled)
        .cloned()
    else {
        return Task::none();
    };
    if row.act == MenuAct::OpenSide {
        return update(app, Event::SideOpen(index));
    }
    // An emoji of a message's: reacted with, or everyone's with it removed.
    let item = app.win.menu.as_ref().and_then(|menu| menu.item.clone());
    match (&row.act, item) {
        (MenuAct::ReactWith, Some(item)) => {
            return update(app, Event::React(item, row.key));
        }
        (MenuAct::ClearReaction, Some(item)) => {
            app.win.menu = None;
            let asked = crate::dialogs::Asking::Reactions(item, Some(row.key));
            return crate::dialogs::ask(app, asked);
        }
        _ => {}
    }
    if let crate::controls::Check::Box(ticked) = row.check {
        if let Some(menu) = &mut app.win.menu
            && let Some(sub) = menu.sub
            && let Some(row) = menu.rows[sub].submenu.get_mut(index)
        {
            row.check = crate::controls::Check::Box(!ticked);
        }
        return carry_out(app, &row, Some(!ticked), true);
    }
    // Folded down, a choice among ticked ones (a level) applies and the
    // menu stays, its tick moved to it and its row saying it.
    if folds(&app.layout)
        && let Some(menu) = &mut app.win.menu
        && let Some(sub) = menu.sub
        && ticks(&menu.rows[sub].submenu)
        && matches!(
            row.check,
            crate::controls::Check::Current | crate::controls::Check::None
        )
    {
        for (at, shown) in menu.rows[sub].submenu.iter_mut().enumerate() {
            if matches!(
                shown.check,
                crate::controls::Check::Current | crate::controls::Check::None
            ) {
                shown.check = if at == index {
                    crate::controls::Check::Current
                } else {
                    crate::controls::Check::None
                };
            }
        }
        if menu.rows[sub].subtitle.is_some() {
            menu.rows[sub].subtitle = Some(row.label.clone());
        }
        return carry_out(app, &row, None, true);
    }
    carry_out(app, &row, None, false)
}

/// A row of the choices beside the submenu was chosen: it applies and the
/// menu stays, its choice checked in place (a level, a switch); a mute,
/// whose rows change once Discord confirms it, puts the choices away.
pub fn choose_side(app: &mut App, index: usize) -> Task<Message> {
    let Some(row) = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.side.as_ref()?.1.get(index))
        .filter(|row| !row.disabled)
        .cloned()
    else {
        return Task::none();
    };
    let ticked = match row.check {
        crate::controls::Check::Box(ticked) => Some(!ticked),
        _ => None,
    };
    if let Some(menu) = &mut app.win.menu
        && let Some((_, rows)) = &mut menu.side
    {
        match row.check {
            crate::controls::Check::Box(ticked) => {
                rows[index].check = crate::controls::Check::Box(!ticked);
            }
            crate::controls::Check::Current | crate::controls::Check::None
                if matches!(
                    row.act,
                    MenuAct::NotifyServer(yapfast_core::chat::NotificationChange::Level(_))
                ) =>
            {
                for (at, shown) in rows.iter_mut().enumerate() {
                    if matches!(
                        shown.act,
                        MenuAct::NotifyServer(yapfast_core::chat::NotificationChange::Level(_))
                    ) {
                        shown.check = if at == index {
                            crate::controls::Check::Current
                        } else {
                            crate::controls::Check::None
                        };
                    }
                }
            }
            _ => {
                menu.side = None;
                menu.side_lit = None;
            }
        }
    }
    // A move is done with the menu; a server's notifications may have more.
    let stays = matches!(row.act, MenuAct::NotifyServer(_));
    carry_out(app, &row, ticked, stays)
}

/// Carries out a chosen row of the menu's own: a checkbox's flips and
/// the menu stays; anything else closes it.
fn pick(app: &mut App, row: MenuRow, index: Option<usize>) -> Task<Message> {
    if let (crate::controls::Check::Box(ticked), Some(index)) = (row.check, index) {
        if let Some(shown) = app
            .win
            .menu
            .as_mut()
            .and_then(|menu| menu.rows.get_mut(index))
        {
            shown.check = crate::controls::Check::Box(!ticked);
        }
        return carry_out(app, &row, Some(!ticked), true);
    }
    carry_out(app, &row, None, false)
}

/// What a chosen row does, in the open menu's place: `ticked` is a
/// checkbox's new state, and `stays` keeps the menu open.
fn carry_out(app: &mut App, row: &MenuRow, ticked: Option<bool>, stays: bool) -> Task<Message> {
    if let Some(on) = ticked {
        app.cue(if on {
            yapfast_core::themes::media::SoundSlot::ToggleOn
        } else {
            yapfast_core::themes::media::SoundSlot::ToggleOff
        });
    }
    let Some(menu) = (if stays {
        app.win.menu.as_ref().map(Menu::context)
    } else {
        app.win.menu.take().map(|menu| menu.context())
    }) else {
        return Task::none();
    };
    let focus = if stays {
        Task::none()
    } else {
        crate::composer::refocus(app)
    };
    match row.act.clone() {
        MenuAct::Person(choice) => match &menu.voice {
            Some((room, user)) => {
                let task = crate::call::popups::person::choose_voice(
                    app,
                    room.clone(),
                    user.clone(),
                    choice,
                    ticked,
                );
                Task::batch([focus, task])
            }
            None => {
                let user = menu.place.clone().unwrap_or_default();
                Task::batch([
                    focus,
                    crate::person_menu::choose_person(app, user, menu.location, choice, ticked),
                ])
            }
        },
        MenuAct::Notify(_)
        | MenuAct::ToggleAttenuation
        | MenuAct::ToggleFill
        | MenuAct::NotifyServer(_)
        | MenuAct::MoveChannel(_)
        | MenuAct::MoveServer { .. }
        | MenuAct::MuteDm(_)
        | MenuAct::ShowAll
        | MenuAct::NewPosts
        | MenuAct::SettingsPage(_)
        | MenuAct::Role
        | MenuAct::InviteTo
        | MenuAct::App
        | MenuAct::MoveTo => {
            Task::batch([focus, crate::place_menus::sub_act(app, &menu, row, ticked)])
        }
        MenuAct::Write(which, act) => crate::spell::chosen(app, which, act, row.key.clone()),
        MenuAct::OpenRoom => {
            app.client.dispatch(Action::Open(row.key.clone()));
            Task::batch([focus, app.sync()])
        }
        MenuAct::CopyImage
        | MenuAct::SaveMedia
        | MenuAct::CopyMediaLink
        | MenuAct::OpenMediaLink => {
            let item = menu.item.clone().unwrap_or_default();
            let index = row.key.parse().unwrap_or_default();
            Task::batch([
                focus,
                crate::image_viewer::media_act(app, row.act.clone(), item, index),
            ])
        }
        MenuAct::CopyTextLink => Task::batch([focus, iced::clipboard::write(row.key.clone())]),
        MenuAct::ShowPerson => {
            app.client.dispatch(Action::ShowProfile {
                user: row.key.clone(),
                large: true,
            });
            Task::batch([focus, app.sync()])
        }
        MenuAct::FavoriteEmoji | MenuAct::FavoriteSticker | MenuAct::FavoriteGif => {
            let key = row.key.clone();
            app.client.dispatch(match row.act {
                MenuAct::FavoriteEmoji => Action::FavoriteEmoji(key),
                MenuAct::FavoriteSticker => Action::FavoriteSticker(key),
                _ => Action::FavoriteMessageGif {
                    item: menu.item.clone().unwrap_or_default(),
                    index: key.parse().unwrap_or_default(),
                },
            });
            Task::batch([focus, app.sync()])
        }
        MenuAct::AddServer { new } => {
            app.client.dispatch(if new {
                Action::OpenCreateServer
            } else {
                Action::OpenJoinServer
            });
            Task::batch([focus, app.sync()])
        }
        MenuAct::ServerEvent(act) => {
            let server = menu.place.clone().unwrap_or_default();
            Task::batch([
                focus,
                crate::place_menus::event_act(app, &server, &row.key, menu.item.clone(), act),
            ])
        }
        MenuAct::MentionRole => {
            app.client.dispatch(Action::MentionRole(row.key.clone()));
            let draft = app.client.state().draft().to_owned();
            app.composer.draft.reset(&draft);
            app.composer.draft_known = draft;
            Task::batch([app.sync(), operation::focus(crate::composer::COMPOSER)])
        }
        MenuAct::RoleSettings(ref server) => {
            app.client.dispatch(Action::OpenRoleSettings {
                server: server.clone(),
                role: row.key.clone(),
            });
            app.sync()
        }
        MenuAct::ServerForm => Task::done(crate::server_settings::press(row.key.clone())),
        MenuAct::Streamer => {
            Task::batch([focus, Task::done(crate::privacy_notice::choose(&row.key))])
        }
        MenuAct::BlockGame => {
            crate::settings::block_game(app, &row.key);
            focus
        }
        #[cfg(feature = "plugins")]
        MenuAct::PluginsHere | MenuAct::MorePlugins => focus,
        #[cfg(feature = "plugins")]
        MenuAct::PluginHere => {
            let (Ok(plugin), Some(place)) = (
                yapfast_plugin_api::PluginId::parse(&row.key),
                menu.place.as_deref().and_then(plugins_place),
            ) else {
                return focus;
            };
            app.client
                .dispatch(yapfast_core::application::Action::Plugin(
                    yapfast_core::application::plugins::Action::SetPlaceOn {
                        plugin,
                        place,
                        on: ticked.unwrap_or(true),
                    },
                ));
            Task::batch([focus, app.sync()])
        }
        MenuAct::FoundPin | MenuAct::FoundUnread | MenuAct::FoundDelete => {
            crate::search::found_act(app, &row.act, &row.key)
        }
        MenuAct::SearchSort => {
            let sort = crate::search::sort_of(&row.key);
            app.client
                .dispatch(yapfast_core::application::Action::SearchSort(sort));
            Task::batch([focus, app.sync(), crate::search::to_top()])
        }
        MenuAct::SearchDms => {
            let all = row.key == "all";
            app.client
                .dispatch(yapfast_core::application::Action::SearchAllDms(all));
            Task::batch([focus, app.sync(), crate::search::to_top()])
        }
        MenuAct::OpenTextLink => {
            crate::browser::open(&row.key);
            focus
        }
        MenuAct::GoServer => {
            let server = row.key.clone();
            app.client
                .dispatch(yapfast_core::application::Action::Navigate(
                    yapfast_core::application::Navigation::Server(server),
                ));
            Task::batch([focus, app.sync()])
        }
        MenuAct::ViewServerIcon => {
            let server = app
                .client
                .state()
                .servers
                .iter()
                .find(|server| Some(server.id.as_str()) == menu.place.as_deref());
            let Some((name, icon)) =
                server.and_then(|server| Some((server.name.clone(), server.icon.clone()?)))
            else {
                return focus;
            };
            app.image_event(crate::image_viewer::Event::OpenAvatar(name, icon))
        }
        MenuAct::MentionsFilter => {
            if let Some(on) = ticked {
                crate::window_bar::change_filter(app, &row.key, on);
            }
            focus
        }
        MenuAct::WatchStream { alongside } => {
            let watch = if alongside {
                crate::call::Event::WatchAlongside
            } else {
                crate::call::Event::Watch
            };
            Task::batch([focus, crate::call::update(app, watch(row.key.clone()))])
        }
        MenuAct::StopWatching => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::StopWatching(row.key.clone())),
        ]),
        MenuAct::StopSharing => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::StopSharing),
        ]),
        MenuAct::ToggleOwnScreen => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::ToggleOwnScreen),
        ]),
        MenuAct::TogglePauseOwnScreen => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::TogglePauseOwnScreen),
        ]),
        MenuAct::StreamCode => {
            app.client
                .dispatch(Action::ShowStreamCode(Some(row.key.clone())));
            app.sync()
        }
        MenuAct::ToggleOwnCamera => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::ToggleOwnCamera),
        ]),
        MenuAct::Sound(act) => Task::batch([
            focus,
            crate::call::popups::soundboard::sound_act(app, act, row.key.clone()),
        ]),
        MenuAct::ToggleNonVideo => Task::batch([
            focus,
            crate::call::update(app, crate::call::Event::ToggleNonVideo),
        ]),
        MenuAct::FocusTile => {
            if let Some(tile) = crate::call::popout::tile_of_key(&row.key) {
                crate::call::stage::toggle_focus(app, tile);
            }
            focus
        }
        MenuAct::PreviewCamera | MenuAct::VoiceSettings => {
            use crate::settings::{Event, Section, voice};
            let opened = app.settings_event(Event::Open(Section::Voice));
            if row.act == MenuAct::VoiceSettings {
                return opened;
            }
            let shown = app.settings_event(Event::Voice(voice::Event::TestCamera));
            Task::batch([opened, shown])
        }
        MenuAct::ChangeStream => {
            crate::call::update(app, crate::call::Event::Open(crate::call::Popup::Share))
        }
        MenuAct::StreamAudio => crate::call::popups::share::toggle_audio(app, ticked == Some(true)),
        MenuAct::StreamResolution(resolution) => crate::call::popups::share::change_quality(
            app,
            yapfast_core::voice::Command::StreamResolution(resolution),
        ),
        MenuAct::StreamFps(fps) => crate::call::popups::share::change_quality(
            app,
            yapfast_core::voice::Command::StreamFps(fps),
        ),
        MenuAct::PopOut => match crate::call::popout::tile_of_key(&row.key) {
            Some(tile) => Task::batch([
                focus,
                crate::call::update(app, crate::call::Event::PopOut(tile)),
            ]),
            None => focus,
        },
        act => {
            let item = menu.item.clone().unwrap_or_default();
            self::act(app, act, item, menu.at, menu.place)
        }
    }
}

/// What a place's menu turns plugins on and off in: a server's id, or
/// `dms` for any DM's.
#[cfg(feature = "plugins")]
pub fn plugins_place(menu_place: &str) -> Option<String> {
    match yapfast_core::plugins::scopes::Place::of_room(menu_place) {
        yapfast_core::plugins::scopes::Place::Unscoped => None,
        place => place.name().map(str::to_owned),
    }
}

/// Folds the plugins that are on open under the Plugins row at `index`, each
/// a checkbox for whether it runs in the menu's place, or shuts them: the
/// rows stay in the one menu, under the row that opened them.
#[cfg(feature = "plugins")]
fn fold_plugins(app: &mut App, index: usize) {
    let Some(menu) = app.win.menu.as_mut() else {
        return;
    };
    let Some(row) = menu.rows.get_mut(index) else {
        return;
    };
    let crate::controls::Check::Fold(open) = row.check else {
        return;
    };
    row.check = crate::controls::Check::Fold(!open);
    let place = row.key.clone();
    let after = index + 1;
    if open {
        let end = menu.rows[after..]
            .iter()
            .position(|row| !matches!(row.act, MenuAct::PluginHere))
            .map_or(menu.rows.len(), |at| after + at);
        menu.rows.drain(after..end);
    } else {
        let rows: Vec<MenuRow> = app
            .client
            .app
            .plugins_in_place(&place)
            .into_iter()
            .map(|(plugin, name, on)| MenuRow {
                check: crate::controls::Check::Box(on),
                ..MenuRow::plain(MenuAct::PluginHere, name).key(plugin.to_string())
            })
            .collect();
        menu.rows.splice(after..after, rows);
    }
    menu.lit = Some(index);
    menu.fits = Default::default();
}

/// The web address a link in a message's text leads to: a masked link's,
/// behind the question asked before leaving. A mention or one of Yapfast's
/// own links has none.
pub fn web_address(link: &str) -> Option<&str> {
    let link = yapfast_core::links::masked(link).unwrap_or(link);
    (yapfast_core::links::openable(link) && yapfast_core::mention::target(link).is_none())
        .then_some(link)
}

/// Where Yapfast's own and plugins' rows start in a message's menu, which
/// Discord's go above.
pub fn own_rows(rows: &[MenuRow]) -> usize {
    rows.iter()
        .position(|row| match row.act {
            MenuAct::Publish => true,
            #[cfg(feature = "plugins")]
            MenuAct::Plugin(_) | MenuAct::PluginAct(..) | MenuAct::MorePlugins => true,
            _ => false,
        })
        .unwrap_or(rows.len())
}

/// What the rows that copy and open an address are called: a picture on
/// Discord's own servers and any other picture or video by what they are.
pub fn link_names(address: &str) -> (&'static str, &'static str) {
    let path = address.split(['?', '#']).next().unwrap_or_default();
    let ends = |kinds: &[&str]| {
        path.rsplit_once('.')
            .is_some_and(|(_, kind)| kinds.iter().any(|known| kind.eq_ignore_ascii_case(known)))
    };
    let picture = ends(&["png", "jpg", "jpeg", "webp", "avif", "bmp", "svg"]);
    if picture && address.starts_with("https://cdn.discordapp.com/") {
        (tr("Copy Image Link"), tr("Open Image Link"))
    } else if picture || ends(&["gif", "mp4", "webm", "mov"]) {
        (tr("Copy Media Link"), tr("Open Media Link"))
    } else {
        (tr("Copy Link"), tr("Open Link"))
    }
}

/// Puts `rows` under Discord's own in a message's menu, a group of their
/// own, above Yapfast's and plugins' rows.
pub fn add_group(menu: &mut Menu, mut rows: Vec<MenuRow>) {
    let Some(first) = rows.first_mut() else {
        return;
    };
    first.separated = true;
    let at = own_rows(&menu.rows);
    menu.rows.splice(at..at, rows);
}

/// With Developer Mode on, the message's id goes into Message Details beside
/// it, with the id and the picture of the emoji or sticker pointed at.
pub fn add_details(menu: &mut Menu, sticker: bool, id: &str, picture: &str) {
    let Some(row) = menu.rows.iter_mut().find(|row| row.act == MenuAct::CopyId) else {
        return;
    };
    let (copy, copy_picture, open_picture) = if sticker {
        (
            tr("Copy Sticker ID"),
            tr("Copy Sticker Image Link"),
            tr("Open Sticker Image Link"),
        )
    } else {
        (
            tr("Copy Emoji ID"),
            tr("Copy Emoji Image Link"),
            tr("Open Emoji Image Link"),
        )
    };
    let message = MenuRow {
        separated: false,
        ..row.clone()
    };
    *row = MenuRow {
        separated: row.separated,
        submenu: vec![
            message,
            copy_id(copy, id),
            MenuRow::new(MenuAct::CopyTextLink, copy_picture, Icon::Chain).key(picture.to_owned()),
            MenuRow::new(MenuAct::OpenTextLink, open_picture, Icon::Link).key(picture.to_owned()),
        ],
        ..MenuRow::new(
            MenuAct::OpenSide,
            tr("Message Details"),
            Icon::CircleInfoFilled,
        )
    };
}

/// Adds what the message's menu just opened offers about the emoji in its
/// text the pointer was on: a favourite or not, and one of a server's its
/// id and picture.
pub fn add_emoji(app: &mut App, link: &str) {
    use yapfast_core::emoji::{
        card::{self, Target},
        discord_name,
    };
    let (name, custom) = match card::target(link) {
        Some(Target::Custom(id)) => (Some(id.clone()), Some(id)),
        Some(Target::Unicode(emoji)) => (discord_name(&emoji), None),
        None => return,
    };
    let state = app.client.state();
    let starred = name
        .as_ref()
        .is_some_and(|name| state.discord_emojis.favorites.contains(name));
    let animated = custom.as_ref().is_some_and(|id| {
        let item = app.win.menu.as_ref().and_then(|menu| menu.item.as_deref());
        item.and_then(|item| state.message(item))
            .is_some_and(|message| {
                message
                    .emoji
                    .iter()
                    .any(|known| known.id == *id && known.animated)
            })
    });
    let Some(menu) = &mut app.win.menu else {
        return;
    };
    if let Some(id) = custom {
        let picture = format!(
            "https://cdn.discordapp.com/emojis/{id}.webp?size=96{}",
            if animated { "&animated=true" } else { "" }
        );
        add_details(menu, false, &id, &picture);
    }
    if let Some(name) = name {
        add_group(menu, vec![favorite(MenuAct::FavoriteEmoji, starred, name)]);
    }
}

/// Who installed an app and who used it, as the menu of its message says:
/// a person opens their profile.
fn interaction_rows(used: &yapfast_core::chat::AppUse, app: &str) -> Vec<MenuRow> {
    let person = |(id, name): &(String, String), says: String| MenuRow {
        subtitle: Some(says.into()),
        icon: Some(Icon::User),
        ..MenuRow::plain(MenuAct::ShowPerson, name.clone()).key(id.clone())
    };
    let installed = i18n::fill(tr("Installed {}"), &[&app]);
    let mut rows = Vec::new();
    match (&used.server, &used.installer) {
        (Some(server), _) => rows.push(MenuRow {
            subtitle: Some(installed.into()),
            disabled: true,
            ..MenuRow::plain(MenuAct::Event, server.clone())
        }),
        (None, Some(installer)) => rows.push(person(installer, installed)),
        (None, None) => {}
    }
    rows.push(person(&used.user, tr("Triggered this message").to_owned()));
    rows
}

/// The row that puts an emoji, sticker or GIF among the favourites, or takes
/// it out.
pub fn favorite(act: MenuAct, starred: bool, key: String) -> MenuRow {
    let label = match (&act, starred) {
        (MenuAct::FavoriteEmoji, false) => tr("Favorite Emoji"),
        (MenuAct::FavoriteEmoji, true) => tr("Unfavorite Emoji"),
        (MenuAct::FavoriteSticker, false) => tr("Favorite Sticker"),
        (MenuAct::FavoriteSticker, true) => tr("Unfavorite Sticker"),
        (_, false) => tr("Add to Favorites"),
        (_, true) => tr("Remove from Favorites"),
    };
    let icon = if starred {
        Icon::StarFilled
    } else {
        Icon::Star
    };
    MenuRow::new(act, label, icon).key(key)
}

/// Adds Copy Link and Open Link to the message's menu just opened, for the
/// link in its text the pointer was on, last of Discord's rows as there.
pub fn add_link_rows(app: &mut App, link: &str) {
    use yapfast_core::links::Contact;
    let contact = yapfast_core::links::contact(link);
    let address = match &contact {
        Some(contact) => contact.link(),
        None => match web_address(link) {
            Some(address) => address.to_owned(),
            None => return,
        },
    };
    let Some(menu) = &mut app.win.menu else {
        return;
    };
    let row = |act, label, icon, key: &str| MenuRow::new(act, label, icon).key(key.to_owned());
    let (copy, open) = link_names(&address);
    let mut rows = vec![MenuRow {
        separated: true,
        ..row(MenuAct::CopyTextLink, copy, Icon::Chain, &address)
    }];
    // A mail address or phone number is also copied without its scheme.
    if let Some(contact) = &contact {
        let label = match contact {
            Contact::Mail(_) => tr("Copy Email Address"),
            Contact::Phone(_) => tr("Copy Phone Number"),
        };
        rows.push(row(
            MenuAct::CopyTextLink,
            label,
            Icon::Copy,
            contact.address(),
        ));
    }
    if let Some(Contact::Phone(number)) = &contact {
        rows.push(row(
            MenuAct::OpenTextLink,
            tr("Send Text Message"),
            Icon::MessageCircle,
            &format!("sms:{number}"),
        ));
    }
    rows.push(row(MenuAct::OpenTextLink, open, Icon::Link, &address));
    let at = own_rows(&menu.rows);
    menu.rows.splice(at..at, rows);
}

/// A row that copies `id`, as Discord shows with Developer Mode on.
pub fn copy_id(label: &'static str, id: &str) -> MenuRow {
    MenuRow::new(MenuAct::CopyTextLink, label, Icon::Id).key(id.to_owned())
}

/// The menu of a role on a profile or in a message, `<server>:<role>` or the
/// role alone, as Discord's: Mention, Open in Server Settings, and its id to
/// copy with Developer Mode on; then what plugins add.
pub fn open_role_menu(app: &mut App, role: &str) -> Task<Message> {
    let (server, id) = match role.rsplit_once(':') {
        Some((server, id)) => (Some(yapfast_core::discord::server_id(server)), id),
        None => (None, role),
    };
    let core = &app.client.app;
    let mut rows = Vec::new();
    if core.role_mention(id).is_some() {
        rows.push(MenuRow::new(MenuAct::MentionRole, tr("Mention"), Icon::AtSign).key(id));
    }
    let edits = |server: &String| {
        core.settings_sections(server)
            .contains(&yapfast_core::chat::SettingsSection::Roles)
    };
    if let Some(server) = server.filter(edits) {
        rows.push(MenuRow {
            separated: true,
            ..MenuRow::new(
                MenuAct::RoleSettings(server),
                tr("Open in Server Settings"),
                Icon::Settings,
            )
            .key(id)
        });
    }
    if app.layout.developer_mode {
        rows.push(MenuRow {
            separated: true,
            ..copy_id(tr("Copy Role ID"), id)
        });
    }
    #[cfg(feature = "plugins")]
    rows.extend(crate::plugins_ui::rows_here(
        app,
        yapfast_core::plugins::ui::Target::Role,
        role,
    ));
    show_rows(app, rows)
}

/// `shown`, which a right click offers the id of with Developer Mode on.
pub fn with_id<'a>(
    ctx: Ctx<'_>,
    shown: impl Into<Element<'a, Message>>,
    label: &'static str,
    id: &str,
) -> Element<'a, Message> {
    if !ctx.layout.developer_mode {
        return shown.into();
    }
    let id = id.to_owned();
    crate::widgets::RightPress::new(shown, move |_| Message::Menu(Event::Id(label, id.clone())))
        .into()
}

/// The menu of the row at `place` of the form in the server's settings.
fn open_form_menu(app: &mut App, place: usize) -> Task<Message> {
    let page = app.client.state().server_settings.as_ref();
    let choices = match page.and_then(|open| open.page.as_ref()) {
        Some(SettingsPage::Form(form)) => match form.items.get(place) {
            Some(FormItem::Card { menu, .. }) => menu.clone(),
            _ => return Task::none(),
        },
        _ => return Task::none(),
    };
    let mut rows: Vec<MenuRow> = Vec::new();
    for choice in &choices {
        match &choice.copy {
            Some(_) if !app.layout.developer_mode => {}
            Some(id) => rows.push(MenuRow {
                separated: true,
                icon: Some(Icon::Id),
                key: id.clone(),
                ..MenuRow::plain(MenuAct::CopyTextLink, choice.label.clone())
            }),
            None => {
                let icon = match choice.key.split_once(':') {
                    Some(("delete", _)) => Icon::Trash,
                    _ => Icon::Pencil,
                };
                rows.push(MenuRow {
                    icon: Some(icon),
                    key: choice.key.clone(),
                    danger: choice.look == FormLook::Danger,
                    disabled: !choice.enabled,
                    ..MenuRow::plain(MenuAct::ServerForm, choice.label.clone())
                });
            }
        }
    }
    show_rows(app, rows)
}

/// Opens a menu of `rows` where the pointer is; none without any.
fn show_rows(app: &mut App, mut rows: Vec<MenuRow>) -> Task<Message> {
    let Some(first) = rows.first_mut() else {
        return Task::none();
    };
    first.separated = false;
    app.win.menu = Some(Menu::new(app.pressed.get(), rows));
    operation::focus(crate::app::NOBODY)
}

/// The menu of whom or what a mention in a message names, which a right
/// click on it opens in place of the message's, as in Discord: the person's
/// own, the role's, or the channel's link and id. None for a link that isn't
/// a mention, or one of everyone.
pub fn open_mention_menu(app: &mut App, link: &str) -> Option<Task<Message>> {
    use yapfast_core::{
        application::{network_id, network_link},
        mention::{Target, target},
    };
    match target(link)? {
        Target::User(user) => {
            let at = app.pressed.get();
            let from = crate::person_menu::CONTEXT_MENU;
            Some(crate::person_menu::open_person_menu(app, &user, at, from))
        }
        Target::Role(role) => {
            let state = app.client.state();
            let room = state.selected.as_deref();
            let server = room
                .and_then(yapfast_core::discord::parse_room)
                .map(|(server, _)| format!("{server}:{role}"));
            Some(open_role_menu(app, &server.unwrap_or(role)))
        }
        Target::Channel(room) => {
            let mut rows = vec![
                MenuRow::new(MenuAct::CopyTextLink, tr("Copy Link"), Icon::Chain)
                    .key(network_link(&room)),
            ];
            if app.layout.developer_mode {
                rows.push(MenuRow {
                    separated: true,
                    ..copy_id(tr("Copy Channel ID"), network_id(&room))
                });
            }
            Some(show_rows(app, rows))
        }
        Target::Everyone => None,
    }
}

/// Adds the rows plugins give an emoji to the message's menu just opened, for
/// the custom emoji in its text the pointer was on (`link` is the emoji's own
/// link), under Discord's own rows: what Discord's message menu
/// offers on a custom emoji (favourite, and what Vencord's plugins add).
/// The emoji is named as a reaction's is, by its markup.
#[cfg(feature = "plugins")]
pub fn add_emoji_rows(app: &mut App, item: &str, link: &str) {
    use yapfast_core::emoji::card::{self, Target};
    let Some(Target::Custom(id)) = card::target(link) else {
        return;
    };
    let Some(markup) = app.client.state().message(item).and_then(|message| {
        let known = message.emoji.iter().find(|known| known.id == id)?;
        let kind = if known.animated { "a" } else { "" };
        Some(format!("<{kind}:{}:{id}>", known.text.trim_matches(':')))
    }) else {
        return;
    };
    let mut rows =
        crate::plugins_ui::rows_here(app, yapfast_core::plugins::ui::Target::Emoji, &markup);
    let Some(menu) = &mut app.win.menu else {
        return;
    };
    if rows.is_empty() {
        return;
    }
    add_group(menu, std::mem::take(&mut rows));
    menu.rows = plugin_rows_tidied(std::mem::take(&mut menu.rows));
}

/// What a menu's row, or the button of a message's hover bar, does:
/// to the message `item`, or the place `place`, opened at `at`.
pub fn act(
    app: &mut App,
    act: MenuAct,
    item: String,
    at: Point,
    place: Option<String>,
) -> Task<Message> {
    let focus = crate::composer::refocus(app);
    match act {
        // A place's menu carries these out itself (`carry_out`).
        #[cfg(feature = "plugins")]
        MenuAct::PluginsHere | MenuAct::PluginHere | MenuAct::MorePlugins => focus,
        #[cfg(feature = "plugins")]
        MenuAct::Plugin(input) => {
            app.client.dispatch(Action::PluginInput(input));
            Task::batch([app.sync(), focus])
        }
        #[cfg(feature = "plugins")]
        MenuAct::PluginAct(scope, act) => {
            crate::plugin_slots::act(app, scope, act);
            Task::batch([app.sync(), focus])
        }
        MenuAct::AddReaction => {
            crate::picker::open_picker(app, Target::React(item, at), Tab::Emoji)
        }
        MenuAct::ClearReactions => {
            let asked = crate::dialogs::Asking::Reactions(item, None);
            crate::dialogs::ask(app, asked)
        }
        MenuAct::SearchGoogle => {
            if let Some(words) = crate::timeline::selection::copied_selection(app) {
                crate::browser::open(&google(&words));
            }
            focus
        }
        MenuAct::ViewReactions => {
            app.client
                .dispatch(Action::ShowReactions { item, key: None });
            Task::batch([app.sync(), operation::focus(crate::app::NOBODY)])
        }
        MenuAct::Edit => crate::edit::begin_edit(app, item),
        MenuAct::Reply => {
            app.client.dispatch(Action::Reply(item));
            Task::batch([app.sync(), focus])
        }
        #[cfg(feature = "plugins")]
        MenuAct::HideDeleted => {
            app.client
                .dispatch(yapfast_core::application::Action::Plugin(
                    yapfast_core::application::plugins::Action::HideRetained(item),
                ));
            Task::batch([app.sync(), focus])
        }
        MenuAct::CopyText => {
            let body = app
                .client
                .state()
                .message(&item)
                .map(|message| message.body.clone())
                .unwrap_or_default();
            Task::batch([iced::clipboard::write(body), focus])
        }
        MenuAct::CopySelection => match crate::timeline::selection::copied_selection(app) {
            Some(copied) => Task::batch([iced::clipboard::write(copied), focus]),
            None => focus,
        },
        MenuAct::Delete => {
            app.client.dispatch(Action::RequestDelete(item));
            app.confirm_focus = true;
            Task::batch([app.sync(), operation::focus(NOBODY)])
        }
        MenuAct::DeleteNow => {
            app.client.dispatch(Action::DeleteNow(item));
            Task::batch([app.sync(), focus])
        }
        MenuAct::Forward => {
            app.client.dispatch(Action::StartForward(item));
            Task::batch([app.sync(), app.forward.open(app.client.state())])
        }
        MenuAct::Speak => {
            crate::speak::toggle(app, &item);
            focus
        }
        MenuAct::Resend => {
            app.client.dispatch(Action::Retry(item));
            Task::batch([app.sync(), focus])
        }
        MenuAct::Unsend => {
            app.client.dispatch(Action::CancelSend(item));
            Task::batch([app.sync(), focus])
        }
        MenuAct::EndPoll => {
            app.client.dispatch(Action::AskEndPoll(item));
            Task::batch([app.sync(), operation::focus(NOBODY)])
        }
        // Discord's client asks before it pins or unpins, unless Shift is
        // held.
        MenuAct::Pin => {
            let state = app.client.state();
            let message = state.message(&item).filter(|message| message.can_pin);
            let (Some(message), Some(room)) = (message.cloned(), state.room_of(&item).cloned())
            else {
                return focus;
            };
            let change = yapfast_core::chat::MessageChange::Pinned(!message.pinned);
            let found = crate::found::found(app, std::sync::Arc::new(message));
            Task::batch([
                focus,
                crate::dialogs::ask(
                    app,
                    crate::dialogs::Asking::Message {
                        room,
                        found,
                        change,
                        timeline: true,
                    },
                ),
            ])
        }
        MenuAct::Publish => {
            app.client.dispatch(Action::PublishMessage(item));
            Task::batch([app.sync(), focus])
        }
        MenuAct::MarkUnread => {
            app.client.dispatch(Action::MarkUnread(item));
            Task::batch([app.sync(), focus])
        }
        MenuAct::CopyLink | MenuAct::CopyId => {
            let (link, id) = app.client.state().message_link(&item).unwrap_or_default();
            let copied = if act == MenuAct::CopyLink { link } else { id };
            Task::batch([iced::clipboard::write(copied), focus])
        }
        MenuAct::Field(which, edit) => crate::composer::field_menu(app, which, edit),
        MenuAct::Upload => Task::batch([focus, crate::uploads::attach(app)]),
        MenuAct::NewThread if item.is_empty() => {
            app.client
                .dispatch(crate::thread::start_from(ThreadFrom::PlusButton));
            Task::batch([app.sync(), operation::focus(crate::thread::FIRST)])
        }
        MenuAct::NewThread => crate::thread::update(app, crate::thread::Event::Start(item)),
        MenuAct::ViewThread => {
            let room = app
                .client
                .state()
                .message(&item)
                .and_then(|message| message.thread.as_ref())
                .map(|thread| thread.room.clone());
            match room {
                Some(room) => crate::thread::update(app, crate::thread::Event::Open(room)),
                None => focus,
            }
        }
        MenuAct::Event => focus,
        MenuAct::AllActivity => {
            Task::batch([focus, app.profile_event(crate::profile::Event::AllActivity)])
        }
        MenuAct::ActivityPrivacy => Task::batch([
            focus,
            app.profile_event(crate::profile::Event::ActivityPrivacy),
        ]),
        MenuAct::NewPoll => app.switcher_event(crate::switcher::Event::OpenPoll),
        MenuAct::Place(choice) => {
            let place = place.unwrap_or_default();
            let chose = crate::place_menus::choose_place(app, place, choice);
            if choice == MenuChoice::SearchThread {
                return chose;
            }
            // Asked after the choice, which may have opened settings
            // that keep the keys from the composer.
            Task::batch([chose, crate::composer::refocus(app)])
        }
        MenuAct::Person(choice) => {
            let user = place.unwrap_or_default();
            Task::batch([
                focus,
                crate::person_menu::choose_person(
                    app,
                    user,
                    crate::person_menu::CONTEXT_MENU,
                    choice,
                    None,
                ),
            ])
        }
        // A menu's own, which `carry_out` hands to `sub_act`.
        MenuAct::FoundPin
        | MenuAct::FoundUnread
        | MenuAct::FoundDelete
        | MenuAct::SearchSort
        | MenuAct::SearchDms
        | MenuAct::GoServer
        | MenuAct::ViewServerIcon
        | MenuAct::NotifyServer(_)
        | MenuAct::OpenSide
        | MenuAct::ReactWith
        | MenuAct::ClearReaction
        | MenuAct::MentionRole
        | MenuAct::RoleSettings(_)
        | MenuAct::ServerForm
        | MenuAct::MoveChannel(_)
        | MenuAct::MoveServer { .. }
        | MenuAct::MentionsFilter
        | MenuAct::Volume(..)
        | MenuAct::Attenuation(_)
        | MenuAct::StreamZoom(_)
        | MenuAct::ToggleFill
        | MenuAct::Write(..)
        | MenuAct::OpenRoom
        | MenuAct::ToggleAttenuation
        | MenuAct::WatchStream { .. }
        | MenuAct::StopWatching
        | MenuAct::StopSharing
        | MenuAct::ToggleOwnScreen
        | MenuAct::TogglePauseOwnScreen
        | MenuAct::StreamCode
        | MenuAct::ToggleOwnCamera
        | MenuAct::PreviewCamera
        | MenuAct::VoiceSettings
        | MenuAct::FocusTile
        | MenuAct::Sound(_)
        | MenuAct::ShowPerson
        | MenuAct::ToggleNonVideo
        | MenuAct::StreamResolution(_)
        | MenuAct::StreamFps(_)
        | MenuAct::ChangeStream
        | MenuAct::StreamAudio
        | MenuAct::PopOut
        | MenuAct::Notify(_)
        | MenuAct::MuteDm(_)
        | MenuAct::ShowAll
        | MenuAct::NewPosts
        | MenuAct::SettingsPage(_)
        | MenuAct::Role
        | MenuAct::InviteTo
        | MenuAct::App
        | MenuAct::MoveTo
        | MenuAct::CopyImage
        | MenuAct::SaveMedia
        | MenuAct::CopyMediaLink
        | MenuAct::OpenMediaLink
        | MenuAct::CopyTextLink
        | MenuAct::OpenTextLink
        | MenuAct::ServerEvent(_)
        | MenuAct::AddServer { .. }
        | MenuAct::FavoriteEmoji
        | MenuAct::FavoriteSticker
        | MenuAct::FavoriteGif
        | MenuAct::Streamer
        | MenuAct::BlockGame => focus,
    }
}

/// Which of a message menu's quick reactions a key picks, from 0: the
/// digits 1 to 4 as typed, or the keys in their place where the layout
/// types something else there (Czech's ě, š, č, ř).
fn quick_pick(key: &keyboard::Key, physical: Option<key::Physical>) -> Option<usize> {
    use key::Code::{Digit1, Digit2, Digit3, Digit4, Numpad1, Numpad2, Numpad3, Numpad4};
    if let keyboard::Key::Character(text) = key.as_ref()
        && let Ok(digit @ 1..=4) = text.parse::<usize>()
    {
        return Some(digit - 1);
    }
    match physical? {
        key::Physical::Code(Digit1 | Numpad1) => Some(0),
        key::Physical::Code(Digit2 | Numpad2) => Some(1),
        key::Physical::Code(Digit3 | Numpad3) => Some(2),
        key::Physical::Code(Digit4 | Numpad4) => Some(3),
        _ => None,
    }
}

/// The open menu's keys: the arrows, Tab, Home and End light a row
/// (Shift+Tab the one before, as Up), Enter or Space chooses it, Right
/// opens its submenu and Left leaves it, Escape closes the submenu, then
/// the menu. A row's own key, shown at its end, chooses it while no
/// submenu has the keys.
pub fn menu_key(app: &mut App, key: &keyboard::Key, named: Option<key::Named>) -> Task<Message> {
    let named = match named {
        Some(key::Named::Tab) if app.modifiers.shift() => Some(key::Named::ArrowUp),
        named => named,
    };
    let Some(menu) = &mut app.win.menu else {
        return Task::none();
    };
    let plain = !app.modifiers.command() && !app.modifiers.alt();
    if plain
        && menu.sub_lit.is_none()
        && menu.side.is_none()
        && let Some(act) = menu
            .lit
            .and_then(|i| menu.rows.get(i))
            .map(|row| &row.act)
            .filter(|act| act.slides())
        && let Some(key @ (key::Named::ArrowLeft | key::Named::ArrowRight)) = named
    {
        let moved = |value: u32| {
            if key == key::Named::ArrowLeft {
                value.saturating_sub(5)
            } else {
                value + 5
            }
        };
        let event = match act {
            MenuAct::Volume(kind, value) => crate::call::Event::Volume(*kind, moved(*value), true),
            MenuAct::Attenuation(percent) => {
                let percent = moved(u32::from(*percent)).min(100) as u8;
                crate::call::Event::Attenuation(percent, true)
            }
            MenuAct::StreamZoom(percent) => {
                let scale = moved(*percent).clamp(100, 300) as f32 / 100.0;
                crate::call::Event::ZoomTo(menu.window.map(|(id, _)| id), scale)
            }
            _ => return Task::none(),
        };
        return crate::call::update(app, event);
    }
    if plain
        && app.layout.reaction_digits
        && menu.side.is_none()
        && menu.sub_lit.is_none()
        && let Some(item) = menu.item.clone()
        && let Some(pick) = quick_pick(key, app.pressed_physical)
        && let Some(reaction) = menu.reactions.get(pick).cloned()
    {
        return update(app, Event::React(item, reaction));
    }
    if plain
        && menu.side.is_none()
        && menu.sub_lit.is_none()
        && let Some(index) = menu.rows.iter().position(|row| {
            !row.disabled && row.shortcut.is_some_and(|shortcut| shortcut.pressed(key))
        })
    {
        return choose(app, index);
    }
    // Beside a submenu, a row's own choices take the keys first.
    if let Some((_, rows)) = &menu.side {
        let count = rows.len();
        match named {
            Some(key::Named::ArrowDown | key::Named::Tab) => {
                menu.side_lit = step(rows, menu.side_lit.map_or(0, |lit| lit + 1), 1);
            }
            Some(key::Named::ArrowUp) if count > 0 => {
                let from = menu.side_lit.map_or(count - 1, |lit| lit + count - 1);
                menu.side_lit = step(rows, from, count - 1);
            }
            Some(key::Named::Enter | key::Named::Space) => {
                if let Some(lit) = menu.side_lit {
                    return choose_side(app, lit);
                }
            }
            Some(key::Named::ArrowLeft | key::Named::Escape) => {
                menu.side = None;
                menu.side_lit = None;
            }
            _ => {}
        }
        return Task::none();
    }
    // Letters search the open roles, wherever the keys are.
    if let keyboard::Key::Character(typed) = key
        && !app.modifiers.command()
        && menu.sub.is_some_and(|sub| menu.rows[sub].opens_roles())
    {
        let search = format!("{}{typed}", menu.role_search);
        menu.search_roles(search);
        return Task::batch([
            operation::focus(ROLE_SEARCH),
            operation::move_cursor_to_end(ROLE_SEARCH),
        ]);
    }
    if menu.alone {
        match named {
            Some(key::Named::Escape) => return app.escape(),
            Some(key::Named::ArrowLeft) => return Task::none(),
            _ => {}
        }
    } else if folds(&app.layout) {
        return fold_key(app, named);
    }
    // In a submenu the keys move through its rows.
    if let Some(sub) = menu.sub {
        let rows = &menu.rows[sub].submenu;
        if let Some(lit) = menu.sub_lit {
            match named {
                Some(key::Named::ArrowDown | key::Named::Tab) => {
                    menu.sub_lit = step(rows, lit + 1, 1).or(Some(lit));
                }
                Some(key::Named::ArrowUp) => {
                    let count = rows.len();
                    menu.sub_lit = step(rows, lit + count - 1, count - 1).or(Some(lit));
                }
                Some(key::Named::Home) => menu.sub_lit = step(rows, 0, 1),
                Some(key::Named::End) => {
                    let count = rows.len();
                    menu.sub_lit = step(rows, count - 1, count - 1);
                }
                Some(key::Named::Enter | key::Named::Space) => return choose_sub(app, lit),
                Some(key::Named::ArrowLeft | key::Named::Escape) => {
                    menu.sub = None;
                    menu.sub_lit = None;
                }
                _ => {}
            }
            if menu.sub_lit != Some(lit) {
                return reveal_role(menu);
            }
            return Task::none();
        }
        if named == Some(key::Named::Escape) || named == Some(key::Named::ArrowLeft) {
            menu.sub = None;
            return Task::none();
        }
        // From the search over the roles into them.
        if menu.rows[sub].opens_roles()
            && matches!(named, Some(key::Named::ArrowDown | key::Named::Tab))
        {
            menu.sub_lit = step(rows, 0, 1);
            return reveal_role(menu);
        }
    }
    let count = menu.rows.len();
    if count == 0 {
        return Task::none();
    }
    let lit = menu.lit;
    let rows = &menu.rows;
    match named {
        Some(key::Named::ArrowDown | key::Named::Tab) => {
            menu.lit = step(rows, lit.map_or(0, |lit| lit + 1), 1).or(lit);
            menu.sub = None;
        }
        Some(key::Named::ArrowUp) => {
            let from = lit.map_or(count - 1, |lit| lit + count - 1);
            menu.lit = step(rows, from, count - 1).or(lit);
            menu.sub = None;
        }
        Some(key::Named::Home) => menu.lit = step(rows, 0, 1),
        Some(key::Named::End) => menu.lit = step(rows, count - 1, count - 1),
        Some(key::Named::ArrowRight | key::Named::Enter | key::Named::Space) => {
            let Some(lit) = lit else {
                return Task::none();
            };
            if !rows[lit].submenu.is_empty() && !rows[lit].disabled {
                menu.sub = Some(lit);
                menu.search_roles(String::new());
                menu.sub_lit = step(&menu.rows[lit].submenu, 0, 1);
                return reveal_role(menu);
            } else if named != Some(key::Named::ArrowRight) {
                return choose(app, lit);
            }
        }
        Some(key::Named::Escape) => return app.escape(),
        _ => {}
    }
    Task::none()
}

/// The keys while submenus fold down: Up and Down go through the rows and
/// the open list under its row as one, Enter, Space or Right opens a row's
/// list (Enter and Space fold it up again), Left or Escape in a list folds
/// it up and lights its row, and Escape then closes the menu.
fn fold_key(app: &mut App, named: Option<key::Named>) -> Task<Message> {
    let Some(menu) = &mut app.win.menu else {
        return Task::none();
    };
    let count = menu.rows.len();
    if count == 0 {
        return Task::none();
    }
    // In the open list.
    if let (Some(sub), Some(lit)) = (menu.sub, menu.sub_lit) {
        let rows = &menu.rows[sub].submenu;
        let last = rows.len().saturating_sub(1);
        match named {
            Some(key::Named::ArrowDown | key::Named::Tab) => {
                match (lit + 1..rows.len()).find(|&at| rows[at].reachable()) {
                    Some(next) => menu.sub_lit = Some(next),
                    None => {
                        menu.sub_lit = None;
                        menu.lit = step(&menu.rows, (sub + 1) % count, 1);
                    }
                }
            }
            Some(key::Named::ArrowUp) => match (0..lit).rev().find(|&at| rows[at].reachable()) {
                Some(before) => menu.sub_lit = Some(before),
                None => {
                    menu.sub_lit = None;
                    menu.lit = Some(sub);
                }
            },
            Some(key::Named::Home) => menu.sub_lit = step(rows, 0, 1),
            Some(key::Named::End) => menu.sub_lit = step(rows, last, last.max(1)),
            Some(key::Named::Enter | key::Named::Space) => return choose_sub(app, lit),
            Some(key::Named::ArrowLeft | key::Named::Escape) => menu.toggle(sub),
            _ => {}
        }
        return Task::none();
    }
    let lit = menu.lit;
    match named {
        Some(key::Named::ArrowDown | key::Named::Tab) => {
            // From an open list's row into its list.
            if let Some(sub) = menu.sub
                && lit == Some(sub)
                && let Some(first) = step(&menu.rows[sub].submenu, 0, 1)
            {
                menu.sub_lit = Some(first);
                menu.lit = None;
            } else {
                menu.lit = step(&menu.rows, lit.map_or(0, |lit| lit + 1), 1).or(lit);
            }
        }
        Some(key::Named::ArrowUp) => {
            let from = lit.map_or(count - 1, |lit| lit + count - 1);
            let before = step(&menu.rows, from, count - 1).or(lit);
            // Up into the open list above, from the row after it.
            match menu.sub {
                Some(sub) if before == Some(sub) && lit != Some(sub) => {
                    let rows = &menu.rows[sub].submenu;
                    menu.sub_lit = (0..rows.len()).rev().find(|&at| !rows[at].disabled);
                    menu.lit = menu.sub_lit.is_none().then_some(sub);
                }
                _ => menu.lit = before,
            }
        }
        Some(key::Named::Home) => menu.lit = step(&menu.rows, 0, 1),
        Some(key::Named::End) => menu.lit = step(&menu.rows, count - 1, count - 1),
        Some(key::Named::ArrowRight) => {
            if let Some(lit) = lit
                && !menu.rows[lit].submenu.is_empty()
                && !menu.rows[lit].disabled
                && menu.sub != Some(lit)
            {
                menu.toggle(lit);
            }
        }
        Some(key::Named::ArrowLeft) => {
            if let Some(sub) = menu.sub
                && lit == Some(sub)
            {
                menu.toggle(sub);
            }
        }
        Some(key::Named::Enter | key::Named::Space) => {
            if let Some(lit) = lit {
                return choose(app, lit);
            }
        }
        Some(key::Named::Escape) => {
            if let Some(sub) = menu.sub {
                menu.toggle(sub);
                return Task::none();
            }
            return app.escape();
        }
        _ => {}
    }
    Task::none()
}

/// Keeps the keyboard selection in view using the scrollable's current layout.
struct RevealRole(usize);

/// Lights the submenu's row the keys came to, in view.
fn reveal_role(menu: &Menu) -> Task<Message> {
    let shown = menu.sub.zip(menu.sub_lit).and_then(|(sub, lit)| {
        let row = menu.rows.get(sub).filter(|row| row.opens_roles())?;
        let above = row.submenu.get(..lit)?;
        Some(above.iter().filter(|role| !role.hidden).count())
    });
    shown.map_or_else(Task::none, |at| iced_runtime::task::widget(RevealRole(at)))
}

impl Operation<Message> for RevealRole {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&Id::new(ROLE_LIST)) {
            return;
        }
        let top = self.0 as f32 * ROLE_ROW_HEIGHT;
        let bottom = top + ROLE_ROW_HEIGHT;
        let offset = if top < translation.y {
            top
        } else if bottom > translation.y + bounds.height {
            bottom - bounds.height
        } else {
            return;
        };
        state.scroll_by(
            AbsoluteOffset {
                x: 0.0,
                y: offset - translation.y,
            },
            bounds,
            content_bounds,
        );
    }
}

/// The menu open, at its place, with its submenu beside its row or folded
/// down under it.
pub fn view<'a>(menu: &'a Menu, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    View { s: menu, cx }.view()
}

/// The menu and what it reads, as its parts draw them.
#[derive(Clone, Copy)]
struct View<'a> {
    s: &'a Menu,
    cx: Ctx<'a>,
}

impl<'a> View<'a> {
    /// The room the menu shows in: its own window's, or Yapfast's.
    fn room(&self) -> Size {
        self.s.window.map_or(self.cx.look.window, |(_, room)| room)
    }

    fn view(self) -> Option<Element<'a, Message>> {
        let menu = self.s;
        if menu.alone {
            let panel = opaque(self.submenu_view(menu, menu.sub?));
            return Some(
                Place::new(panel, menu.at, MENU_MARGIN)
                    .anchor(menu.anchor)
                    .into(),
            );
        }
        let theme = self.cx.look.theme;
        let surface = yapfast_core::themes::package::art::ArtSurface::Menu;
        let decorated = self.cx.themes.decorates(&theme.id, surface);
        let mut rows = column![].padding(PAD);
        if !menu.reactions.is_empty()
            && let Some(item) = &menu.item
        {
            let mut quick = row![].spacing(4).padding(Padding {
                top: 0.0,
                right: 2.0,
                bottom: 4.0,
                left: 2.0,
            });
            // The quick reactions: the field's ground, lifted under the
            // pointer.
            let (ground, lifted) = (theme.field, blend(theme.field, theme.wash(0.12)));
            // Each with its key, 1 to 4, small in its corner, where
            // Settings → Messages turned the keys on.
            let digits = self.cx.layout.reaction_digits;
            for (place, key) in menu.reactions.iter().enumerate() {
                let button = crate::suggest::emoji_button(
                    self.cx,
                    key,
                    24,
                    44.0,
                    (Some(ground), lifted),
                    Message::Menu(Event::React(item.clone(), key.clone())),
                );
                let digit = container(
                    text((place + 1).to_string())
                        .size(10.0)
                        .font(crate::fonts::MEDIUM)
                        .color(theme.muted),
                )
                .padding(Padding::ZERO.right(4).bottom(1))
                .align_right(44.0)
                .align_bottom(44.0);
                quick = quick.push(if digits {
                    stack![button, digit].into()
                } else {
                    button
                });
            }
            rows = rows.push(quick);
        }
        // Rows line up past a tick's room when one row has a tick, and the
        // menu widens to its widest row, or list folding down under one.
        let folding = folds(self.cx.layout);
        let (slot, width) = (menu.slot(), menu.fit(None));
        let open = menu.openness(Instant::now(), slides(self.cx.layout));
        let width = if folding {
            menu.fit_folding(open)
        } else {
            width
        };
        // The child of the rows' column the open submenu lines up with.
        let mut children = usize::from(!menu.reactions.is_empty() && menu.item.is_some());
        let mut sub_child = None;
        for (index, entry) in menu.rows.iter().enumerate() {
            if entry.separated && index > 0 {
                rows = rows.push(crate::controls::menu_separator(theme));
                children += 1;
            }
            let lit = (menu.lit == Some(index) && menu.sub_lit.is_none())
                || (!folding && menu.sub == Some(index));
            let slider = match entry.act {
                MenuAct::Volume(kind, value) => Some(
                    crate::call::volume_slider(entry.label.as_ref(), value, move |value| {
                        Message::Call(crate::call::Event::Volume(kind, value, false))
                    })
                    .on_release(Message::Call(crate::call::Event::Volume(kind, value, true)))
                    .view(theme),
                ),
                MenuAct::Attenuation(percent) => Some(
                    crate::controls::slider(
                        entry.label.as_ref(),
                        u32::from(percent),
                        100,
                        |percent| {
                            let percent = percent.min(100) as u8;
                            Message::Call(crate::call::Event::Attenuation(percent, false))
                        },
                    )
                    .shown(format!("{percent}%"))
                    .on_release(Message::Call(crate::call::Event::Attenuation(
                        percent, true,
                    )))
                    .view(theme),
                ),
                // From 100%, fitted.
                MenuAct::StreamZoom(percent) => {
                    let window = menu.window.map(|(id, _)| id);
                    Some(
                        crate::controls::slider(
                            entry.label.as_ref(),
                            percent.saturating_sub(100),
                            200,
                            move |more| {
                                let scale = (100 + more) as f32 / 100.0;
                                Message::Call(crate::call::Event::ZoomTo(window, scale))
                            },
                        )
                        .shown(format!("{percent}%"))
                        .view(theme),
                    )
                }
                _ => None,
            };
            if let Some(slider) = slider {
                let fill = theme.wash(0.06);
                let slider = container(slider)
                    .padding([6, 8])
                    .style(move |_| container::Style {
                        background: lit.then(|| fill.into()),
                        border: iced::Border::default().rounded(4),
                        ..Default::default()
                    });
                rows = rows.push(mouse_area(slider).on_enter(Message::Menu(Event::Light(index))));
                children += 1;
                continue;
            }
            let light = Light::Lit(lit && !entry.disabled);
            let mut item = self.menu_entry(entry, slot);
            if folding && !entry.submenu.is_empty() {
                // Its chevron turns down as its list opens.
                let turned = if menu.sub == Some(index) {
                    open
                } else if menu.closing == Some(index) {
                    1.0 - open
                } else {
                    0.0
                };
                item.check = crate::controls::Check::Folds((turned * 100.0).round() as u8);
            }
            let shown = mouse_area(self.cx.look.context_item_keyed(
                item,
                entry.shortcut.map(|shortcut| shortcut.label().into()),
                light,
                Message::Menu(Event::Choose(index)),
            ))
            .on_enter(Message::Menu(Event::Light(index)));
            // A plugin's row pins or unpins with a right click.
            #[cfg(feature = "plugins")]
            let shown = if row_plugin(entry).is_some() {
                shown.on_right_press(Message::Menu(Event::Pin(index)))
            } else {
                shown
            };
            rows = rows.push(shown);
            children += 1;
            if folding && (menu.sub == Some(index) || menu.closing == Some(index)) {
                let shown = if menu.sub == Some(index) {
                    open
                } else {
                    1.0 - open
                };
                if menu.sub == Some(index) {
                    sub_child = Some(children);
                }
                rows = rows.push(self.folded_list(menu, index, shown, menu.sub == Some(index)));
                children += 1;
            } else if !folding && menu.sub == Some(index) {
                sub_child = Some(children - 1);
            }
        }
        let panel = container(rows)
            .width(width)
            .style(menu_panel_over(theme, decorated));
        let panel = crate::theme_art::surface(panel, self.cx, surface);
        let panel = crate::theme_art::outlined(
            panel,
            self.cx,
            yapfast_core::themes::layout::BorderPlace::Menu,
            "menu",
            8.0,
            1.0,
            theme.menu_line,
        );
        // A menu taller than the window scrolls. Its shadow lies outside the
        // scroll, which would cut it off (Zine's hard blue offset).
        let shadow = theme.surface_shadow("menu", iced::Shadow::default());
        let panel = container(
            scroll_view(panel)
                .height(Length::Shrink)
                .on_scroll(|viewport| Message::Menu(Event::Scrolled(viewport.absolute_offset().y)))
                .style(crate::style::scrollbar(theme)),
        )
        .max_height(self.room().height - 2.0 * MENU_MARGIN)
        .style(move |_| container::Style {
            shadow,
            ..Default::default()
        });
        let mut place = Place::new(opaque(panel), menu.at, MENU_MARGIN).anchor(menu.anchor);
        if folding {
            // A list's row's own choices, beside the menu level with it.
            if let (Some(sub), Some(child), Some((at, side))) = (menu.sub, sub_child, &menu.side) {
                let mut path = self.rows_path();
                let entries = &menu.rows[sub].submenu;
                let lines = entries
                    .iter()
                    .take(*at + 1)
                    .enumerate()
                    .filter(|(index, entry)| entry.separated && *index > 0)
                    .count();
                path.extend([child, 0, *at + lines]);
                place = place.beside(
                    self.side_panel(menu, side),
                    path,
                    PAD + menu.scrolled,
                    SUB_GAP,
                );
            }
            return Some(place.into());
        }
        if let (Some(sub), Some(child)) = (menu.sub, sub_child) {
            let mut path = self.rows_path();
            path.push(child);
            // The layout's places are the rows' unscrolled ones.
            let lift = PAD + menu.scrolled;
            place = place.beside(self.submenu_view(menu, sub), path, lift, SUB_GAP);
        }
        Some(place.into())
    }

    /// The path through the menu's frame, its theme's layers and the
    /// scrollable to the column of its rows, for [`Place::beside`].
    fn rows_path(self) -> Vec<usize> {
        let theme = self.cx.look.theme;
        let surface = yapfast_core::themes::package::art::ArtSurface::Menu;
        // Through the frame and the scrollable to the rows.
        let mut path = vec![0, 0];
        if self
            .cx
            .themes
            .package_layout(&theme.id)
            .and_then(|layout| {
                layout
                    .borders
                    .get(&yapfast_core::themes::layout::BorderPlace::Menu)
            })
            .is_some()
        {
            path.push(0);
        }
        if !self.cx.themes.overlays(&theme.id, false).is_empty()
            || !self
                .cx
                .themes
                .procedural_overlays(&theme.id, false)
                .is_empty()
            || self.cx.themes.particles(&theme.id).is_some()
        {
            path.push(0);
        }
        // The rows over what `theme_art::surface` lays under them.
        if let Some(index) = crate::theme_art::surface_content_index(self.cx, surface) {
            path.push(index);
        }
        if self.cx.themes.art_reserve(&theme.id, surface).is_some() {
            path.push(0);
        }
        path.push(0);
        path
    }

    /// A menu row as [`App::menu_item`] draws it, with its submenu's
    /// chevron.
    fn menu_entry(self, entry: &'a MenuRow, slot: bool) -> Item<'a> {
        Item {
            label: entry.label.as_ref().into(),
            icon: entry.icon,
            danger: entry.danger,
            slot,
            disabled: entry.disabled,
            subtitle: entry.subtitle.as_deref().map(Into::into),
            check: if entry.submenu.is_empty() && entry.act != MenuAct::OpenSide {
                entry.check
            } else {
                crate::controls::Check::Submenu
            },
        }
    }

    /// A row with its emoji's picture where its icon would be.
    fn with_emoji(self, entry: &'a MenuRow, row: Element<'a, Message>) -> Element<'a, Message> {
        if !entry.emoji {
            return row;
        }
        let face = container(crate::suggest::emoji_face(self.cx, &entry.key, 18))
            .padding(Padding::ZERO.left(8))
            .center_y(Length::Fill);
        stack![row, face].into()
    }

    /// The open submenu: its rows, beside the row that opened it.
    fn submenu_view(self, menu: &'a Menu, sub: usize) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let surface = yapfast_core::themes::package::art::ArtSurface::Menu;
        let decorated = self.cx.themes.decorates(&theme.id, surface);
        let parent = &menu.rows[sub];
        let roles = parent.opens_roles();
        let entries = &parent.submenu;
        let slot = ticks(entries) || entries.iter().any(|entry| entry.emoji);
        let mut rows = column![].padding(if roles { [0.0, PAD] } else { [PAD, PAD] });
        for (index, entry) in entries.iter().enumerate() {
            if entry.hidden {
                continue;
            }
            if entry.separated && index > 0 {
                rows = rows.push(crate::controls::menu_separator(theme));
            }
            let light = Light::Lit(menu.sub_lit == Some(index) && !entry.disabled);
            let item = self.menu_entry(entry, slot);
            let press = Message::Menu(Event::SubChoose(index));
            let row = if roles {
                self.cx
                    .look
                    .menu_item_sized(item, light, press, ROLE_ROW_HEIGHT)
            } else {
                self.cx.look.context_item(item, light, press)
            };
            let row = self.with_emoji(entry, row);
            let item: Element<'a, Message> = mouse_area(row)
                .on_enter(Message::Menu(Event::SubLight(index)))
                .into();
            // A row with choices of its own opens them on a right click.
            rows = rows.push(if entry.side.is_empty() {
                item
            } else {
                RightPress::new(item, move |_| Message::Menu(Event::SideOpen(index))).into()
            });
        }
        let rows: Element<'a, Message> = if roles {
            let list: Element<'a, Message> = if entries.iter().all(|entry| entry.hidden) {
                self.no_roles()
            } else {
                scroll_view(rows)
                    .id(ROLE_LIST)
                    .height(Length::Shrink)
                    .style(crate::style::scrollbar(theme))
                    .into()
            };
            column![container(self.role_search()).padding([0.0, PAD]), list].into()
        } else {
            rows.into()
        };
        // Each panel takes the pointer; the room above the choices beside
        // it doesn't, so a click there still closes the menu.
        let panel = self.menu_surface(
            container(rows)
                .width(menu.fit(Some(sub)))
                .padding(if roles { [PAD, 0.0] } else { [0.0, 0.0] })
                // As tall as the window allows, as Discord's submenus are.
                .max_height(if roles {
                    (self.cx.look.window.height - 2.0 * MENU_MARGIN).max(0.0)
                } else {
                    f32::INFINITY
                })
                .style(menu_panel_over(theme, decorated))
                .into(),
        );
        let Some((at, side)) = &menu.side else {
            return panel;
        };
        // The choices beside the submenu, their first row level with the
        // row right-clicked: the rows above it are as tall as Discord's.
        let above: f32 = entries
            .iter()
            .take(*at)
            .enumerate()
            .map(|(index, entry)| {
                let line = if entry.separated && index > 0 {
                    SEPARATOR
                } else {
                    0.0
                };
                line + row_height(entry)
            })
            .sum::<f32>()
            + if entries.get(*at).is_some_and(|entry| entry.separated) && *at > 0 {
                SEPARATOR
            } else {
                0.0
            };
        row![
            panel,
            column![Space::new().height(above), self.side_panel(menu, side)]
        ]
        .spacing(SUB_GAP)
        .into()
    }

    /// The field over the roles that searches them.
    fn role_search(self) -> Element<'a, Message> {
        let field = crate::controls::field(
            self.cx.look.theme,
            ROLE_SEARCH,
            tr("Search roles"),
            &self.s.role_search,
            false,
            true,
        )
        .size(14)
        .padding([7, 10])
        .on_input(|search| Message::Menu(Event::RoleSearch(search)))
        .on_submit(Message::Menu(Event::RoleEnter));
        container(field).height(ROLE_SEARCH_HEIGHT).into()
    }

    /// Said in place of the roles when the search finds none.
    fn no_roles(self) -> Element<'a, Message> {
        container(
            text(tr("No roles found"))
                .size(14)
                .color(self.cx.look.theme.muted),
        )
        .height(ROLE_ROW_HEIGHT)
        .padding([0.0, PAD + ROW_PAD])
        .align_y(iced::Alignment::Center)
        .into()
    }

    /// A list row's own choices (a folder's server's), in a panel of their
    /// own.
    fn side_panel(self, menu: &'a Menu, side: &'a [MenuRow]) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let side_slot = ticks(side);
        let mut choices = column![].padding(PAD);
        for (index, entry) in side.iter().enumerate() {
            if entry.separated && index > 0 {
                choices = choices.push(crate::controls::menu_separator(theme));
            }
            let light = Light::Lit(menu.side_lit == Some(index) && !entry.disabled);
            choices = choices.push(
                mouse_area(self.cx.look.context_item(
                    self.menu_entry(entry, side_slot),
                    light,
                    Message::Menu(Event::SideChoose(index)),
                ))
                .on_enter(Message::Menu(Event::SideLight(index))),
            );
        }
        let width = fit(side, side_slot).max(SUB_WIDTH);
        let decorated = self.cx.themes.decorates(
            &theme.id,
            yapfast_core::themes::package::art::ArtSurface::Menu,
        );
        self.menu_surface(
            container(choices)
                .width(width)
                .style(menu_panel_over(theme, decorated))
                .into(),
        )
    }

    /// Row `sub`'s list folded down under it, stood in from the menu's
    /// edge, `shown` of its height showing as it slides; `live` while it's
    /// the open one, and not while it folds up.
    fn folded_list(
        self,
        menu: &'a Menu,
        sub: usize,
        shown: f32,
        live: bool,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let entries = &menu.rows[sub].submenu;
        let slot = ticks(entries) || entries.iter().any(|entry| entry.emoji);
        let mut rows = column![];
        let mut full = 0.0;
        if menu.rows[sub].opens_roles() {
            rows = rows.push(self.role_search());
            full += ROLE_SEARCH_HEIGHT;
            if entries.iter().all(|entry| entry.hidden) {
                rows = rows.push(self.no_roles());
                full += ROLE_ROW_HEIGHT;
            }
        }
        for (index, entry) in entries.iter().enumerate() {
            if entry.hidden {
                continue;
            }
            if entry.separated && index > 0 {
                rows = rows.push(crate::controls::menu_separator(theme));
                full += SEPARATOR;
            }
            full += row_height(entry);
            let light = Light::Lit(live && menu.sub_lit == Some(index) && !entry.disabled);
            let press = if live {
                Message::Menu(Event::SubChoose(index))
            } else {
                Message::Nothing
            };
            let row = self
                .cx
                .look
                .context_item(self.menu_entry(entry, slot), light, press);
            let mut item = mouse_area(self.with_emoji(entry, row));
            if live {
                item = item.on_enter(Message::Menu(Event::SubLight(index)));
            }
            let item: Element<'a, Message> = item.into();
            // A row with choices of its own opens them on a right click.
            rows = rows.push(if live && !entry.side.is_empty() {
                RightPress::new(item, move |_| Message::Menu(Event::SideOpen(index))).into()
            } else {
                item
            });
        }
        let list = container(rows)
            .padding(Padding::ZERO.left(LIST_INDENT))
            .width(Length::Fill)
            .clip(true);
        if shown >= 1.0 {
            list.into()
        } else {
            list.height((full * shown).max(0.0).floor()).into()
        }
    }
}

impl<'a> View<'a> {
    /// A menu panel as the theme draws menus: its art surface and outline,
    /// taking the pointer so a click on it doesn't close the menu.
    fn menu_surface(self, panel: Element<'a, Message>) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let panel = crate::theme_art::surface(
            panel,
            self.cx,
            yapfast_core::themes::package::art::ArtSurface::Menu,
        );
        opaque(crate::theme_art::outlined(
            panel,
            self.cx,
            yapfast_core::themes::layout::BorderPlace::Menu,
            "menu",
            8.0,
            1.0,
            theme.menu_line,
        ))
    }
}

/// The plugin whose row this is, for a row a plugin added.
#[cfg(feature = "plugins")]
pub(crate) fn row_plugin(row: &MenuRow) -> Option<&str> {
    match &row.act {
        MenuAct::Plugin(yapfast_core::plugins::Input::Menu { plugin, .. }) => Some(plugin),
        MenuAct::PluginAct(scope, _) => Some(&scope.plugin),
        _ => None,
    }
}

/// Plugins' rows as Discord draws an app's: one line over each plugin's run
/// of rows rather than one over every row, and one line high, the plugin
/// named under a row only where another row of the menu has its words, so
/// no plugin's row passes for Yapfast's own (or another plugin's). A row
/// added twice (a plugin targeting both `user` and `user_profile`) shows
/// once.
#[cfg(feature = "plugins")]
pub(crate) fn plugin_rows_tidied(mut rows: Vec<MenuRow>) -> Vec<MenuRow> {
    if !rows.iter().any(|row| row_plugin(row).is_some()) {
        return rows;
    }
    let mut seen: Vec<(MenuAct, std::borrow::Cow<'static, str>)> = Vec::new();
    rows.retain(|row| {
        if row_plugin(row).is_none() {
            return true;
        }
        let key = (row.act.clone(), row.label.clone());
        if seen.contains(&key) {
            return false;
        }
        seen.push(key);
        true
    });
    let words: Vec<String> = rows.iter().map(|row| row.label.to_lowercase()).collect();
    for at in 0..rows.len() {
        let Some(plugin) = row_plugin(&rows[at]).map(str::to_owned) else {
            continue;
        };
        // All plugins' rows are one section after the menu's own, under one
        // line, as an app's rows are in Discord's menus: no line between
        // one plugin's rows and the next's.
        if at > 0 && row_plugin(&rows[at - 1]).is_some() {
            rows[at].separated = false;
        }
        let _ = plugin;
        let shared = words
            .iter()
            .enumerate()
            .any(|(other, label)| other != at && *label == words[at]);
        if !shared {
            rows[at].subtitle = None;
        }
    }
    rows
}

/// How many plugins' rows a menu shows before the rest fold under More from
/// plugins, unless Settings says otherwise (`plugin_menu_rows`).
#[cfg(feature = "plugins")]
pub const PLUGIN_ROWS: u32 = 6;

#[cfg(feature = "plugins")]
thread_local! {
    /// What `layout.json` says of plugins' menu rows, for [`Menu::new`],
    /// which is built without the window's state at hand: how many show
    /// (0 for all) and the rows pinned to always show. The window runs on
    /// one thread.
    static MENU_PLUGINS: std::cell::RefCell<(u32, Vec<String>)> =
        const { std::cell::RefCell::new((PLUGIN_ROWS, Vec::new())) };
}

/// Brings what menus read of the plugins' rows up to `layout`.
#[cfg(feature = "plugins")]
pub fn keep_plugin_rows(layout: &crate::layout::Layout) {
    MENU_PLUGINS.with(|kept| {
        let shown = layout.plugin_menu_rows.unwrap_or(PLUGIN_ROWS);
        let mut kept = kept.borrow_mut();
        if kept.0 != shown || kept.1 != layout.plugin_menu_pins {
            *kept = (shown, layout.plugin_menu_pins.clone());
        }
    });
}

/// How a plugin's row is named among the pinned: its plugin and its words.
#[cfg(feature = "plugins")]
pub fn pin_key(row: &MenuRow) -> Option<String> {
    Some(format!("{}\u{1f}{}", row_plugin(row)?, row.label))
}

/// Folds plugins' rows past the menu's few under one More from plugins
/// row, at the end of their section, which opens them under itself: a
/// hundred plugins' rows don't run a menu off the window. Rows pinned in
/// Settings, or with a right click, always show, then the first rows in the
/// menu's order up to the few; the rest keep their order under the fold.
#[cfg(feature = "plugins")]
fn plugin_rows_folded(mut rows: Vec<MenuRow>) -> (Vec<MenuRow>, Vec<MenuRow>) {
    let (shown, pins) = MENU_PLUGINS.with(|kept| kept.borrow().clone());
    let plugin_rows = rows.iter().filter(|row| row_plugin(row).is_some()).count();
    if shown == 0 || plugin_rows <= shown as usize {
        return (rows, Vec::new());
    }
    let pinned = |row: &MenuRow| pin_key(row).is_some_and(|key| pins.contains(&key));
    let mut room = (shown as usize).saturating_sub(rows.iter().filter(|row| pinned(row)).count());
    let mut more = Vec::new();
    let mut kept = Vec::with_capacity(rows.len());
    let mut last_plugin = None;
    for row in rows.drain(..) {
        if row_plugin(&row).is_none() {
            kept.push(row);
            continue;
        }
        if pinned(&row) {
            last_plugin = Some(kept.len());
            kept.push(row);
        } else if room > 0 {
            room -= 1;
            last_plugin = Some(kept.len());
            kept.push(row);
        } else {
            more.push(MenuRow {
                separated: false,
                ..row
            });
        }
    }
    if more.is_empty() {
        return (kept, more);
    }
    let at = last_plugin.map_or(kept.len(), |at| at + 1);
    kept.insert(
        at,
        MenuRow {
            icon: Some(Icon::Plugins),
            separated: last_plugin.is_none(),
            check: crate::controls::Check::Fold(false),
            ..MenuRow::plain(
                MenuAct::MorePlugins,
                format!("{} more from plugins", more.len()),
            )
        },
    );
    (kept, more)
}

/// Opens the plugins' rows folded under More from plugins at `index` under
/// it, or shuts them, in the same menu.
#[cfg(feature = "plugins")]
fn fold_more_plugins(app: &mut App, index: usize) {
    let Some(menu) = app.win.menu.as_mut() else {
        return;
    };
    let Some(row) = menu.rows.get_mut(index) else {
        return;
    };
    let crate::controls::Check::Fold(open) = row.check else {
        return;
    };
    row.check = crate::controls::Check::Fold(!open);
    let after = index + 1;
    if open {
        let end = (after + menu.more_plugins.len()).min(menu.rows.len());
        menu.rows.drain(after..end);
    } else {
        let rows = menu.more_plugins.clone();
        menu.rows.splice(after..after, rows);
    }
    menu.lit = Some(index);
    menu.fits = Default::default();
}

/// A right click on a plugin's row pins it to show in every menu before the
/// fold, or unpins it, kept in `layout.json` (`plugin_menu_pins`).
#[cfg(feature = "plugins")]
pub fn toggle_pin(app: &mut App, index: usize) {
    let Some(key) = app
        .win
        .menu
        .as_ref()
        .and_then(|menu| menu.rows.get(index))
        .and_then(pin_key)
    else {
        return;
    };
    let pins = &mut app.layout.plugin_menu_pins;
    match pins.iter().position(|pinned| *pinned == key) {
        Some(at) => {
            pins.remove(at);
        }
        None => pins.push(key),
    }
    crate::layout::store(
        app.client.root(),
        "plugin_menu_pins",
        &app.layout.plugin_menu_pins,
    );
    keep_plugin_rows(&app.layout);
    app.dirty = true;
}

/// A separator's height between rows, as `controls::menu_separator`
/// draws it: a line with 8 px either side.
const SEPARATOR: f32 = 17.0;

/// How tall a menu row stands, as `Look::context_item` draws it.
fn row_height(row: &MenuRow) -> f32 {
    use crate::controls::Check;
    if row.subtitle.is_some() {
        51.0
    } else if row.icon.is_some()
        || (row.submenu.is_empty() && matches!(row.check, Check::Current | Check::Box(_)))
    {
        36.0
    } else {
        // 32 px and 2 under, or 34 with a submenu's arrow.
        34.0
    }
}

/// Whether a row of `rows` has a tick, so that all leave room for one.
fn ticks(rows: &[MenuRow]) -> bool {
    rows.iter()
        .any(|row| row.check == crate::controls::Check::Current)
}

/// How wide a menu of `rows` has to be to show each whole: a row's padding,
/// its icon or tick's room, its words, and its checkbox or chevron, inside
/// the panel's padding.
fn fit(rows: &[MenuRow], slot: bool) -> f32 {
    use crate::controls::{Check, ITEM_ICON};
    use iced::advanced::{
        graphics::text::Paragraph,
        text::{self, LineHeight, Paragraph as _, Shaping, Wrapping},
    };
    let words = |content: &str, size: f32, font| {
        Paragraph::with_text(text::Text {
            content,
            bounds: iced::Size::INFINITE,
            size: size.into(),
            line_height: LineHeight::default(),
            font,
            align_x: text::Alignment::Default,
            align_y: iced::alignment::Vertical::Top,
            shaping: Shaping::Advanced,
            wrapping: Wrapping::None,
        })
        .min_width()
    };
    rows.iter()
        .map(|row| {
            let current = row.check == Check::Current;
            let font = if current {
                crate::fonts::BOLD
            } else {
                crate::fonts::MEDIUM
            };
            let label = words(&row.label, 14.0, font);
            let subtitle = row
                .subtitle
                .as_deref()
                .map_or(0.0, |subtitle| words(subtitle, 12.0, crate::fonts::REGULAR));
            let icon = if slot || row.icon.is_some() || current {
                ITEM_ICON as f32 + ROW_GAP
            } else {
                0.0
            };
            let end = match row.check {
                Check::Box(_) | Check::Radio(_) => CHECKBOX + ROW_GAP,
                Check::Fold(_) => crate::controls::SUBMENU_ARROW as f32 + ROW_GAP,
                _ if !row.submenu.is_empty() => crate::controls::SUBMENU_ARROW as f32 + ROW_GAP,
                _ => 0.0,
            };
            let end = end
                + row.shortcut.map_or(0.0, |shortcut| {
                    words(&shortcut.label(), 12.0, crate::fonts::MEDIUM) + KEY_GAP
                });
            2.0 * (ROW_PAD + PAD) + icon + label.max(subtitle) + end
        })
        .fold(MENU_NARROWEST, f32::max)
        .ceil()
}

/// The narrowest a menu is, as Discord's.
pub(crate) const MENU_NARROWEST: f32 = 188.0;

/// A row's padding at each side, the gap between its parts, and its
/// checkbox, as [`App::menu_item`] draws them.
const ROW_PAD: f32 = 8.0;
const ROW_GAP: f32 = 8.0;
const CHECKBOX: f32 = 18.0;
/// At least this between a row's label and its key.
const KEY_GAP: f32 = 24.0;

/// The next row the keys can light from `from` on (wrapping), `step` at a
/// time, past greyed ones.
fn step(rows: &[MenuRow], from: usize, step: usize) -> Option<usize> {
    let count = rows.len();
    (0..count)
        .map(|offset| (from + offset * step) % count)
        .find(|&index| rows[index].reachable())
}

/// Closes every open folder on the rail, as Discord's folder menu does. A
/// tree that opens one folder at a time keeps it apart from the rail's open
/// folders, as a click on a folder does.
pub fn close_folders(app: &mut App) -> Task<Message> {
    if crate::sidebar::tree::one_folder(app) {
        app.layout.tree_folder = None;
        crate::layout::store(app.client.root(), "tree_folder", &app.layout.tree_folder);
    } else {
        app.layout.open_folders.clear();
        crate::layout::store(app.client.root(), "open_folders", &app.layout.open_folders);
    }
    app.rail.items = crate::rail::rail(app, &crate::sidebar::tree::folders_shown(app));
    app.ask()
}

/// A Google search for `words`, as Discord's Search with Google opens.
fn google(words: &str) -> String {
    let mut query = String::new();
    for byte in words.trim().bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                query.push(char::from(byte));
            }
            b' ' => query.push('+'),
            _ => query.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("https://www.google.com/search?q={query}")
}
