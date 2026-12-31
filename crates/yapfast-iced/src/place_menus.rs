//! The menus of places: a server's (from its name over the channels), a
//! channel's, a category's or a DM's (a right click on its row), built
//! from the core's `menu_choices`: Discord's wording and order
//! (`menu_order.rs`), each row with its icon, a line between groups, and
//! the ids only with Developer Mode on.
//! Muting opens the times it mutes for (a click on the row itself
//! mutes until it's turned back on), notification settings their levels,
//! and a server's switches tick in place. The header's bell opens the open
//! channel's notification choices.

use std::borrow::Cow;

use iced::{Point, Task, widget::operation};
use yapfast_core::{
    application::{
        Action, ChannelAsk, MUTE_TIMES, MenuChoice, RailPlace, network_id, network_link,
    },
    chat::{
        ChannelKind, MemberChange, Muting, NotificationChange, Notifications, NotifyLevel,
        SettingsSection,
    },
    i18n::{self, tr},
};

use crate::{
    app::{App, Message, NOBODY},
    controls::Check,
    menu_order::{Kind, spot},
    menus::{Context, Menu, MenuAct, MenuRow},
    pictures::Icon,
};

/// Opens the menu of the place `id` at `at`: the server's header menu
/// when `header`.
pub fn open_place_menu(app: &mut App, id: &str, at: Point, header: bool) -> Task<Message> {
    let core = &app.client.app;
    if header {
        place_menu(app, id, at, From::Header, core.header_choices(id))
    } else {
        place_menu(app, id, at, From::Row, core.menu_choices(id))
    }
}

/// The menu of the empty space in a server's channel list, as Discord's:
/// hiding muted channels, making one, and inviting.
pub fn open_blank_menu(app: &mut App, server: &str, at: Point) -> Task<Message> {
    let choices = app.client.app.menu_choices(server);
    place_menu(app, server, at, From::Blank, choices)
}

/// The menu of the + under the servers.
pub fn open_add_menu(app: &mut App, at: Point) -> Task<Message> {
    let rows = vec![
        MenuRow::new(
            MenuAct::AddServer { new: false },
            tr("Join a server"),
            Icon::Plus,
        ),
        MenuRow::new(
            MenuAct::AddServer { new: true },
            tr("Create a server"),
            Icon::Pencil,
        ),
    ];
    app.win.menu = Some(Menu::new(at, rows).width(crate::menus::FIELD_WIDTH));
    operation::focus(NOBODY)
}

/// Where a place's menu was opened from: its row or icon, its name at the
/// top, or the empty space of its list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum From {
    Row,
    Header,
    Blank,
}

/// A thread's header's More, beside its channel or in full view: its
/// menu without Mark as read.
pub fn open_thread_more(app: &mut App, room: &str, at: Point) -> Task<Message> {
    let mut choices = app.client.app.thread_more_choices(room);
    if app
        .client
        .state()
        .aside
        .as_ref()
        .is_some_and(|aside| aside.room == room)
    {
        choices.insert(0, MenuChoice::ExpandThread);
    }
    if app
        .client
        .app
        .may(room, yapfast_core::chat::Permission::ReadHistory)
    {
        let at = choices
            .iter()
            .position(|choice| {
                matches!(
                    choice,
                    MenuChoice::CloseThread
                        | MenuChoice::ReopenThread
                        | MenuChoice::DeleteChannel
                        | MenuChoice::CopyLink
                )
            })
            .unwrap_or(choices.len());
        choices.splice(at..at, [MenuChoice::SearchThread, MenuChoice::ThreadPins]);
    }
    place_menu(app, room, at, From::Row, choices)
}

fn place_menu(
    app: &mut App,
    id: &str,
    at: Point,
    from: From,
    mut choices: Vec<MenuChoice>,
) -> Task<Message> {
    let (header, blank) = (from == From::Header, from == From::Blank);
    let core = &app.client.app;
    let state = &core.state;
    let server = state.servers.iter().any(|server| server.id == id);
    let folder = !server && state.is_folder(id);
    let thread = core.is_thread(id);
    let post = thread && core.is_forum_post(id);
    let category = !server && !folder && !thread && state.is_category(id);
    let voice = state.rooms.iter().any(|room| room.id == id && room.voice);
    // A DM with people in its call offers to join it rather than start one.
    let in_call = state
        .rooms
        .iter()
        .any(|room| room.id == id && !room.people.is_empty());
    // A conversation's and a server's menu starts with Mark as read,
    // greyed when there's nothing to read.
    let mut unread = !folder || state.folder_unread(id);
    if !header
        && !state.preview
        && (server || state.rooms.iter().any(|room| room.id == id))
        && !choices.contains(&MenuChoice::MarkRead)
        && !choices.contains(&MenuChoice::MarkUnread)
    {
        choices.insert(0, MenuChoice::MarkRead);
        unread = false;
    }
    let developer = app.layout.developer_mode;
    let twelve = app.layout.prefs.twelve_hour();
    let server_notifications = if server {
        core.server_notifications(id)
    } else {
        None
    };
    // A channel's or category's own notification choices.
    let notify = (!server)
        .then(|| core.notifications(id))
        .flatten()
        .filter(|_| {
            thread || state.rooms.iter().any(|room| room.id == id && !room.direct) || category
        })
        .map(|settings| Notify {
            thread: if post {
                Some("post")
            } else if thread {
                Some("thread")
            } else {
                None
            },
            category,
            in_category: core.category_of(id).is_some(),
            settings,
        });
    let person = state
        .rooms
        .iter()
        .find(|room| room.id == id)
        .and_then(|room| room.person.as_deref());
    let noted = person.is_some_and(|user| state.noted.get(user) == Some(&true));
    let user = person.map(str::to_owned);
    // How each of a folder's Discord servers notifies, in the rail's order.
    let folder_known: Vec<(String, Option<yapfast_core::chat::ServerNotifications>)> = if folder {
        core.folder_notifications(id)
            .map(|(server, known)| (server.to_owned(), known))
            .collect()
    } else {
        Vec::new()
    };
    let direct = state.rooms.iter().find(|room| room.id == id && room.direct);
    let kind = match direct {
        _ if blank => Kind::Blank,
        _ if server && header => Kind::Header,
        _ if server => Kind::Server,
        _ if folder => Kind::Folder,
        _ if category => Kind::Category,
        _ if thread => Kind::Thread,
        Some(room) if room.person.is_some() => Kind::Dm,
        Some(_) => Kind::Group,
        None => Kind::Channel,
    };
    // What the window folds is its own.
    if category {
        choices.extend([MenuChoice::CollapseCategory, MenuChoice::CollapseCategories]);
    }
    if folder {
        choices.push(MenuChoice::FolderServers);
        if !crate::sidebar::tree::folders_shown(app).is_empty() {
            choices.push(MenuChoice::CloseFolders);
        }
    }
    if blank {
        choices.retain(|choice| crate::menu_order::offers(kind, *choice));
    }
    choices.sort_by_key(|choice| spot(kind, *choice));
    let mut group = None;
    let mut rows: Vec<MenuRow> = choices
        .into_iter()
        .filter(|choice| {
            developer || !matches!(choice, MenuChoice::CopyId | MenuChoice::CopyUserId)
        })
        .map(|choice| {
            let label: std::borrow::Cow<'static, str> = match choice {
                MenuChoice::MarkRead if folder => tr("Mark Folder As Read").into(),
                MenuChoice::Invite if server => tr("Invite to Server").into(),
                MenuChoice::CreateChannel if server => tr("Create Channel").into(),
                MenuChoice::CreateChannel if voice => tr("Create Voice Channel").into(),
                MenuChoice::EditChannel if category => tr("Edit Category").into(),
                MenuChoice::DeleteChannel if category => tr("Delete Category").into(),
                MenuChoice::DeleteChannel if post => tr("Delete Post").into(),
                MenuChoice::DeleteChannel if thread => tr("Delete Thread").into(),
                MenuChoice::EditThread if post => tr("Edit Post").into(),
                MenuChoice::CloseThread if post => tr("Close Post").into(),
                MenuChoice::ReopenThread if post => tr("Open Post").into(),
                MenuChoice::LockThread if post => tr("Lock Post").into(),
                MenuChoice::UnlockThread if post => tr("Unlock Post").into(),
                MenuChoice::JoinThread if post => tr("Follow Post").into(),
                MenuChoice::LeaveThread if post => tr("Unfollow Post").into(),
                MenuChoice::CopyId if thread => tr("Copy Thread ID").into(),
                MenuChoice::CopyId if category => tr("Copy Category ID").into(),
                MenuChoice::CopyId if header => tr("Copy Server ID").into(),
                MenuChoice::CopyId if server => tr("Copy Server Info").into(),
                MenuChoice::CopyId => tr("Copy Channel ID").into(),
                MenuChoice::Mute | MenuChoice::Unmute => {
                    match (direct, choice == MenuChoice::Mute) {
                        (Some(room), true) if person.is_some() => {
                            i18n::fill(tr("Mute {}"), &[&room.name]).into()
                        }
                        (Some(room), false) if person.is_some() => {
                            i18n::fill(tr("Unmute {}"), &[&room.name]).into()
                        }
                        (_, true) => tr("Mute Conversation").into(),
                        (_, false) => tr("Unmute Conversation").into(),
                    }
                }
                MenuChoice::Call if in_call => tr("Join Call").into(),
                MenuChoice::AddNote if noted => tr("Edit Note").into(),
                choice => label(choice).into(),
            };
            let (starts, _) = spot(kind, choice);
            let separated = group.replace(starts).is_some_and(|last| last != starts);
            let mut row = MenuRow {
                icon: Some(icon(choice)),
                danger: crate::person_menu::danger(choice),
                separated,
                disabled: choice == MenuChoice::MarkRead && !unread,
                ..MenuRow::plain(MenuAct::Place(choice), label)
            };
            match choice {
                MenuChoice::MuteServer => {
                    row.submenu =
                        mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
                    row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
                }
                MenuChoice::UnmuteServer => {
                    row.act = MenuAct::Notify(NotificationChange::Mute(Muting::Off));
                    row.subtitle = server_notifications
                        .and_then(|known| known.own.muted_until)
                        .map(|until| muted_until(until / 1000, twelve).into());
                }
                MenuChoice::ServerNotifications => {
                    if let Some(known) = server_notifications {
                        let own = known.own;
                        row.subtitle = Some(level_name(own.level.unwrap_or(own.inherited)).into());
                        row.submenu = server_levels(&known);
                    }
                }
                MenuChoice::HideMuted => {
                    let hidden = server_notifications.is_some_and(|known| known.hide_muted);
                    row.act = MenuAct::Notify(NotificationChange::HideMuted(!hidden));
                    row.check = Check::Box(hidden);
                }
                MenuChoice::ShowAllChannels => {
                    row.act = MenuAct::ShowAll;
                    row.check = Check::Box(
                        server_notifications.is_some_and(|known| known.show_all == Some(true)),
                    );
                }
                MenuChoice::ChannelMute => {
                    if let Some(notify) = &notify {
                        row = MenuRow {
                            separated,
                            ..notify.mute_row(twelve)
                        };
                    }
                }
                MenuChoice::ChannelNotifications => {
                    if let Some(notify) = &notify {
                        let settings = notify.settings;
                        row.subtitle =
                            Some(level_name(settings.level.unwrap_or(settings.inherited)).into());
                        row.submenu = notify.levels();
                        if let Some(on) = core.new_posts(id) {
                            if let Some(first) = row.submenu.first_mut() {
                                first.separated = true;
                            }
                            row.submenu.insert(
                                0,
                                MenuRow {
                                    check: Check::Box(on),
                                    ..MenuRow::plain(MenuAct::NewPosts, tr("New Posts Created"))
                                },
                            );
                        }
                    }
                }
                // A DM's, about its person.
                MenuChoice::Mute | MenuChoice::InviteToServer | MenuChoice::Apps => {
                    crate::person_menu::submenu(core, &mut row, choice, person, Some(id), None);
                }
                MenuChoice::Unmute => row.act = MenuAct::MuteDm(Muting::Off),
                // A folder's, for all its servers at once.
                MenuChoice::MuteFolder => {
                    row.submenu =
                        mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
                    row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
                }
                MenuChoice::UnmuteFolder => {
                    row.act = MenuAct::Notify(NotificationChange::Mute(Muting::Off));
                    row.subtitle = folder_muted_until(&folder_known)
                        .map(|until| muted_until(until / 1000, twelve).into());
                }
                MenuChoice::FolderNotifications => {
                    row.submenu = folder_levels(&folder_known);
                }
                MenuChoice::ThreadInvitable => row.check = Check::Box(core.thread_invitable(id)),
                MenuChoice::CollapseCategory => {
                    row.check = Check::Box(crate::sidebar::tree::category_folded(app, id));
                }
                MenuChoice::MoveChannel => row.submenu = channel_moves(core, id),
                MenuChoice::MoveServer => row.submenu = rail_moves(app, id),
                MenuChoice::FolderServers => {
                    let servers = folder_servers(app, id, &folder_known, twelve);
                    let count = servers.len();
                    row.subtitle = Some(if count == 1 {
                        "1 server".into()
                    } else {
                        format!("{count} servers").into()
                    });
                    row.act = MenuAct::Event;
                    row.submenu = servers;
                }
                // The menu under the server's name opens them without a list.
                MenuChoice::ServerSettings if !header => {
                    row.submenu = core
                        .settings_sections(id)
                        .into_iter()
                        .map(|section| {
                            let (label, icon) = crate::server_settings::section_look(section);
                            let label = match section {
                                SettingsSection::Community => tr("Community Settings"),
                                _ => label,
                            };
                            MenuRow::new(MenuAct::SettingsPage(section), label, icon)
                        })
                        .collect();
                    row.click = Some(MenuAct::Place(choice));
                }
                // The menu under the server's name copies its id at once.
                MenuChoice::CopyId if server && !header => row.submenu = server_info(core, id),
                _ => {}
            }
            row
        })
        .collect();
    if !blank
        && state.servers.iter().any(|server| {
            server.id == id && server.icon.as_ref().is_some_and(|icon| !icon.is_empty())
        })
    {
        rows.push(MenuRow {
            icon: Some(Icon::Image),
            separated: true,
            ..MenuRow::plain(MenuAct::ViewServerIcon, tr("View Server Icon"))
        });
    }

    // The rows plugins add to a place's menu, after its own.
    #[cfg(feature = "plugins")]
    if !rows.is_empty()
        && !blank
        && let Some(overrides) = app.plugin_ui.clone()
    {
        use yapfast_core::plugins::ui::{NetworkName, Subject, Target};
        let room = state.rooms.iter().find(|room| room.id == id);
        let granted = crate::plugins_ui::granted(app, id);
        let target = if folder {
            Target::Folder
        } else if category {
            Target::Category
        } else if server {
            if header {
                Target::ServerHeader
            } else {
                Target::Server
            }
        } else if room.is_some_and(|room| room.direct && room.person.is_some()) {
            Target::Dm
        } else if room.is_some_and(|room| room.direct) {
            Target::GroupDm
        } else if room.is_some_and(|room| room.parent.is_some()) {
            Target::Thread
        } else {
            Target::Channel
        };
        let subject = Subject {
            network: match room.map(|room| room.network) {
                Some(yapfast_core::network::Network::Discord) => NetworkName::Discord,
                _ => NetworkName::Matrix,
            },
            own: false,
            // One-to-one, as `when.dm` says: a group DM's menu is `group_dm`.
            dm: room.is_some_and(|room| room.direct && room.person.is_some()),
            has_attachment: false,
            has_embeds: false,
            voice: room.is_some_and(|room| room.voice),
            is_bot: false,
            roles: &[],
            granted: &granted,
        };
        crate::plugins_ui::edit_rows(&overrides, target, &subject, &mut rows);
        // A server as `servers.list` and `room_selected` name it, the bare
        // guild, rather than the rail's own `discord:<guild>`.
        let target_id = match target {
            Target::Server | Target::ServerHeader => yapfast_plugin_api::shapes::server(id),
            _ => id,
        };
        rows.extend(crate::plugins_ui::rows(
            &overrides, target, &subject, target_id,
        ));
    }
    // A server's menu, and a DM's, end with Plugins: the plugins that are on
    // fold open under it, each turned on or off there (any DM's turns it for
    // every DM).
    // It's there in a preview too, whose server menus have nothing else.
    #[cfg(feature = "plugins")]
    if !header
        && !blank
        && (server || state.rooms.iter().any(|room| room.id == id && room.direct))
        && let Some(place) = crate::menus::plugins_place(id)
    {
        let here = core.plugins_in_place(&place);
        if !here.is_empty() {
            let on = here.iter().filter(|(_, _, on)| *on).count();
            rows.push(MenuRow {
                icon: Some(Icon::Plugins),
                separated: !rows.is_empty(),
                subtitle: Some(
                    if server {
                        format!("{on} of {} on in this server", here.len())
                    } else {
                        format!("{on} of {} on in DMs", here.len())
                    }
                    .into(),
                ),
                check: Check::Fold(false),
                ..MenuRow::plain(
                    MenuAct::PluginsHere,
                    if server { "Plugins" } else { "Plugins in DMs" },
                )
                .key(place)
            });
        }
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        place: Some(id.to_owned()),
        header,
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    if let Some(user) = user {
        app.client.dispatch(Action::LookUpNote(user));
    }
    operation::focus(NOBODY)
}

/// The header's bell: the open channel's mute and levels, under the
/// button.
pub fn open_bell(app: &mut App, at: Point) -> Task<Message> {
    let Some(room) = app.client.app.state.selected.clone() else {
        return Task::none();
    };
    open_bell_for(app, room, at)
}

/// A channel's mute and levels at `at`, as the header's bell and the
/// inbox's Notification Settings open them.
pub fn open_bell_for(app: &mut App, room: String, at: Point) -> Task<Message> {
    let core = &app.client.app;
    let Some(settings) = core.notifications(&room) else {
        return Task::none();
    };
    let notify = Notify {
        thread: None,
        category: false,
        in_category: core.category_of(&room).is_some(),
        settings,
    };
    let mut rows = vec![notify.mute_row(app.layout.prefs.twelve_hour())];
    let mut levels = notify.levels();
    if let Some(first) = levels.first_mut() {
        first.separated = true;
    }
    rows.extend(levels);
    app.win.menu = Some(Menu {
        place: Some(room),
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    operation::focus(NOBODY)
}

/// What a row of an event's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventAct {
    Google,
    File,
    Yahoo,
    Outlook,
    Start,
    End,
    /// Changes the event, and every date of one that repeats; or the one
    /// date the menu is about.
    Edit,
    EditDate,
    Cancel,
    CancelDate,
    RestoreDate,
    /// Interested in that date, or in all of them, or no longer.
    AnswerDate,
    Answer,
}

/// What an event's menu is about.
struct EventMenu<'a> {
    server: &'a str,
    event: &'a yapfast_core::chat::ServerEvent,
    /// The date of a repeating event it's at, or the one that was pressed in
    /// the list of its dates (`listed`).
    date: Option<yapfast_core::chat::EventDate>,
    listed: bool,
    /// Its cover was pressed.
    cover: bool,
    /// This account is interested in it, or in that date, and what it
    /// answered about that date alone.
    interested: bool,
    answered: bool,
    developer: bool,
    now: i64,
}

impl EventMenu<'_> {
    /// The rows, in the order of Discord's (its module 924037): a calendar to
    /// add it to until it starts; starting, changing, ending, cancelling and
    /// restoring it for who may; its link; being interested in one of its
    /// dates; its cover's link; and its ids with Developer Mode on.
    fn rows(&self) -> Vec<MenuRow> {
        let Self { event, date, .. } = self;
        let row = |act, label, icon| {
            MenuRow::new(MenuAct::ServerEvent(act), label, icon).key(event.id.clone())
        };
        let danger = |row: MenuRow| MenuRow {
            danger: true,
            ..row
        };
        let under = |label, icon, submenu| MenuRow {
            submenu,
            ..MenuRow::new(MenuAct::OpenSide, label, icon)
        };
        let canceled = date.as_ref().is_some_and(|date| date.canceled);
        let over = |start: i64| start < self.now;
        let mut rows = vec![];
        if !event.active {
            rows.push(under(
                tr("Add to Calendar"),
                Icon::Calendar,
                vec![
                    row(EventAct::Google, tr("Add to Google Calendar"), Icon::Globe),
                    row(EventAct::File, tr("Download ICS file"), Icon::Download),
                    row(EventAct::Yahoo, tr("Add to Yahoo"), Icon::Globe),
                    row(EventAct::Outlook, tr("Add to Outlook"), Icon::Globe),
                ],
            ));
        }
        if event.manages {
            if !self.listed && !event.active {
                rows.push(row(EventAct::Start, tr("Start Event"), Icon::Play));
            }
            rows.push(match date {
                // One of the list of dates is changed on its own.
                Some(_) if self.listed => row(EventAct::EditDate, tr("Edit Event"), Icon::Pencil),
                Some(date) => under(
                    tr("Edit Event"),
                    Icon::Pencil,
                    vec![
                        MenuRow {
                            disabled: canceled || over(date.start),
                            ..row(EventAct::EditDate, tr("Edit this Event"), Icon::Pencil)
                        },
                        MenuRow {
                            disabled: over(event.start),
                            ..row(
                                EventAct::Edit,
                                tr("Edit all Events in this Series"),
                                Icon::Pencil,
                            )
                        },
                    ],
                ),
                None => row(EventAct::Edit, tr("Edit Event"), Icon::Pencil),
            });
            if !self.listed && event.active && event.room.is_some() {
                rows.push(danger(row(EventAct::End, tr("End Event"), Icon::X)));
            }
            match date {
                Some(date) if !event.active || !over(date.start) => {
                    rows.push(danger(under(
                        tr("Cancel Event"),
                        Icon::Trash,
                        vec![
                            danger(MenuRow {
                                disabled: canceled,
                                ..row(EventAct::CancelDate, tr("Cancel this Event"), Icon::Trash)
                            }),
                            danger(row(
                                EventAct::Cancel,
                                tr("Cancel all Events in this Series"),
                                Icon::Trash,
                            )),
                        ],
                    )));
                }
                None if !event.active => {
                    rows.push(danger(row(
                        EventAct::Cancel,
                        tr("Cancel Event"),
                        Icon::Trash,
                    )));
                }
                _ => {}
            }
            if canceled {
                rows.push(row(
                    EventAct::RestoreDate,
                    tr("Restore Event"),
                    Icon::Refresh,
                ));
            }
        }
        if let Some(guild) = yapfast_core::discord::parse_server(self.server) {
            let all = format!("https://discord.com/events/{guild}/{}", event.id);
            let link = |label, link: String| {
                MenuRow::new(MenuAct::CopyTextLink, label, Icon::Chain).key(link)
            };
            rows.push(match date {
                Some(date) => under(
                    tr("Copy Event Link"),
                    Icon::Chain,
                    vec![
                        link(
                            tr("Copy Link for Only this Event"),
                            format!("{all}/{}", date.id),
                        ),
                        link(tr("Copy Link for all Events"), all),
                    ],
                ),
                None => link(tr("Copy Event Link"), all),
            });
        }
        if self.listed && !canceled {
            rows.push(under(
                if self.interested {
                    tr("Mark as Not Interested")
                } else {
                    tr("Mark as Interested")
                },
                Icon::Bell,
                vec![
                    row(EventAct::AnswerDate, tr("Only this event"), Icon::Bell),
                    MenuRow {
                        disabled: self.answered,
                        ..row(
                            EventAct::Answer,
                            tr("All events in this series"),
                            Icon::Bell,
                        )
                    },
                ],
            ));
        }
        if self.developer {
            if let Some(cover) = event.cover.as_ref().filter(|_| self.cover) {
                rows.push(MenuRow {
                    separated: true,
                    ..MenuRow::new(MenuAct::CopyTextLink, tr("Copy Image Link"), Icon::Link)
                        .key(cover.clone())
                });
            }
            rows.push(MenuRow {
                separated: true,
                ..crate::menus::copy_id(tr("Copy Event ID"), &event.id)
            });
            if let Some(date) = date {
                rows.push(crate::menus::copy_id(tr("Copy Recurrence ID"), &date.id));
            }
        }
        rows
    }
}

/// The menu of an event in its server's events window, where it was pressed:
/// of the date it's at, or of one in the list of its dates.
pub fn open_event_menu(
    app: &mut App,
    server: &str,
    event: &str,
    date: Option<String>,
    listed: bool,
    cover: bool,
) -> Task<Message> {
    let core = &app.client.app;
    let Some(event) = core.server_event(server, event) else {
        return Task::none();
    };
    let state = app.client.state();
    let rows = EventMenu {
        server,
        event,
        date: date.as_deref().and_then(|date| event.date(date)),
        listed,
        cover,
        interested: state.interested(&event.id, date.as_deref()),
        answered: date.is_some() && state.event_answer(&event.id, date.as_deref()).is_some(),
        developer: app.layout.developer_mode,
        now: chrono::Utc::now().timestamp(),
    }
    .rows();
    let at = app.pressed.get();
    app.win.menu = Some(Menu {
        place: Some(server.to_owned()),
        item: date,
        ..Menu::new(at, rows)
    });
    operation::focus(NOBODY)
}

/// A row of an event's menu was chosen, for the event or one date of it.
pub fn event_act(
    app: &mut App,
    server: &str,
    id: &str,
    date: Option<String>,
    act: EventAct,
) -> Task<Message> {
    use yapfast_core::{
        calendar,
        chat::{EventChange, EventDateChange},
    };
    let core = &app.client.app;
    let Some(event) = core.server_event(server, id).cloned() else {
        return Task::none();
    };
    let place = core.event_place(server, &event);
    let (server, id) = (server.to_owned(), id.to_owned());
    let (change, date) = match (act, date) {
        (EventAct::Google, _) => {
            crate::browser::open(&calendar::google(&event, &place));
            return Task::none();
        }
        (EventAct::Yahoo, _) => {
            crate::browser::open(&calendar::yahoo(&event, &place));
            return Task::none();
        }
        (EventAct::Outlook, _) => {
            crate::browser::open(&calendar::outlook(&event, &place));
            return Task::none();
        }
        (EventAct::File, _) => {
            let file = calendar::file(&event, &place, chrono::Utc::now().timestamp());
            return Task::perform(save_event(file), Message::EventSaved);
        }
        (EventAct::Start, _) => (
            EventChange::Start {
                everyone: event.stage,
            },
            None,
        ),
        (EventAct::End, _) => (EventChange::End, None),
        (EventAct::Cancel, _) => (EventChange::Cancel, None),
        (EventAct::CancelDate, Some(date)) => (EventChange::Cancel, Some(date)),
        (act, date) => {
            app.client.dispatch(match (act, date) {
                (EventAct::Edit, _) => Action::EditEvent {
                    server,
                    event: Some(id),
                },
                (EventAct::EditDate, Some(date)) => Action::MoveEvent {
                    server,
                    event: id,
                    date,
                },
                (EventAct::RestoreDate, Some(date)) => Action::ChangeEventDate {
                    server,
                    event: id,
                    date,
                    change: EventDateChange::Restore,
                },
                (EventAct::AnswerDate, date @ Some(_)) => Action::AnswerEvent {
                    server,
                    event: id,
                    date,
                },
                (EventAct::Answer, _) => Action::AnswerEvent {
                    server,
                    event: id,
                    date: None,
                },
                _ => return Task::none(),
            });
            return app.sync();
        }
    };
    app.suppressing = Some(crate::dialogs::Asking::Event {
        server,
        event: event.id,
        name: event.name,
        repeats: event.rule.is_some(),
        stage: event.stage,
        change,
        date,
    });
    operation::focus(NOBODY)
}

/// Asks where to save an event's calendar file, and saves it there; why
/// not, when that failed.
async fn save_event(file: String) -> Option<String> {
    let chosen = rfd::AsyncFileDialog::new()
        .set_title(tr("Download ICS file"))
        .set_file_name("discord-event.ics")
        .save_file()
        .await?;
    std::fs::write(chosen.path(), file)
        .err()
        .map(|error| error.to_string())
}

/// A server's open threads and posts, where its menu was: each one's name
/// over its channel's, opening it.
fn open_threads_menu(app: &mut App, server: &str) -> Task<Message> {
    let rows = app
        .client
        .app
        .active_threads(server)
        .into_iter()
        .map(|(room, name, channel)| MenuRow {
            subtitle: Some(format!("#{channel}").into()),
            ..MenuRow::plain(MenuAct::OpenRoom, name).key(room)
        })
        .collect();
    let at = app.pressed.get();
    app.win.menu = Some(Menu::new(at, rows).width(crate::menus::FIELD_WIDTH));
    operation::focus(NOBODY)
}

/// A place's menu row was chosen.
pub fn choose_place(app: &mut App, place: String, choice: MenuChoice) -> Task<Message> {
    // The header's server's boosts, which its dialog shows.
    if choice == MenuChoice::ServerBoost {
        return crate::sidebar::update(app, crate::sidebar::Event::Boosts(true));
    }
    if choice == MenuChoice::ActiveThreads {
        return open_threads_menu(app, &place);
    }
    if choice == MenuChoice::AppDirectory {
        crate::browser::open("https://discord.com/application-directory");
        return Task::none();
    }
    // Discord keeps them on its own site too, behind a page that says so.
    if choice == MenuChoice::ServerInsights {
        if let Some(guild) = yapfast_core::discord::parse_server(&place) {
            crate::browser::open(&format!("https://discord.com/developers/servers/{guild}"));
        }
        return Task::none();
    }
    if choice == MenuChoice::SetVoiceStatus {
        return crate::person_menu::ask_voice_status(app, place);
    }
    if matches!(
        choice,
        MenuChoice::ExpandThread | MenuChoice::SearchThread | MenuChoice::ThreadPins
    ) {
        if app.client.state().selected.as_deref() != Some(&place) {
            if !app
                .client
                .state()
                .aside
                .as_ref()
                .is_some_and(|aside| aside.room == place)
            {
                return Task::none();
            }
            app.client.dispatch(Action::ExpandAside);
        }
        let followup = match choice {
            MenuChoice::SearchThread => crate::search::focus(app, true),
            MenuChoice::ThreadPins if !crate::header_popovers::pins_open(app.client.state()) => {
                crate::header_popovers::popover_event(app, crate::header_popovers::Event::Pins)
            }
            _ => Task::none(),
        };
        return Task::batch([app.sync(), followup]);
    }
    let action = match choice {
        MenuChoice::AddFavorite | MenuChoice::RemoveFavorite => Action::FavoriteChannel {
            room: place,
            favorite: choice == MenuChoice::AddFavorite,
        },
        MenuChoice::MarkRead => Action::MarkRead(place),
        MenuChoice::MarkUnread => Action::MarkRoomUnread(place),
        MenuChoice::JoinVoice => Action::RequestJoinVoice(place),
        MenuChoice::JoinQuietly => Action::JoinQuietly(place),
        MenuChoice::TransferVoice => Action::RequestJoinVoice(place),
        MenuChoice::OpenChat => Action::OpenChat(place),
        MenuChoice::ClearVoiceStatus => Action::ClearVoiceStatus(place),
        MenuChoice::Profile => Action::ShowDmProfile(place),
        MenuChoice::Call => Action::RequestJoinVoice(place),
        MenuChoice::Ring | MenuChoice::StopRinging | MenuChoice::WatchStream => {
            let state = app.client.state();
            let room = state.rooms.iter().find(|room| room.id == place);
            let Some(user) = room.and_then(|room| room.person.clone()) else {
                return Task::none();
            };
            if choice == MenuChoice::WatchStream {
                Action::WatchActivity(user)
            } else {
                Action::Ring {
                    user,
                    ring: choice == MenuChoice::Ring,
                }
            }
        }
        MenuChoice::Pin | MenuChoice::Unpin => Action::Pin {
            room: place,
            pinned: choice == MenuChoice::Pin,
        },
        MenuChoice::CloseDm => Action::CloseDm(place),
        MenuChoice::LeaveGroup => Action::AskLeaveGroup(place),
        MenuChoice::EditGroup => Action::OpenGroupEdit(place),
        MenuChoice::EditServerProfile => Action::EditServerProfile(place),
        MenuChoice::ServerPrivacy => Action::OpenServerPrivacy(place),
        MenuChoice::ServerTag => Action::AskServerTag(Some(place)),
        MenuChoice::SecurityActions | MenuChoice::EditSecurityActions => {
            Action::OpenSecurity(place)
        }
        MenuChoice::ServerSettings => Action::OpenServerSettings(place),
        MenuChoice::EditChannel | MenuChoice::EditThread => Action::OpenChannelSettings(place),
        MenuChoice::Invite => Action::OpenInvite(place),
        MenuChoice::PinChannel | MenuChoice::UnpinChannel => Action::PinChannel {
            room: place,
            pinned: choice == MenuChoice::PinChannel,
        },
        MenuChoice::RehideSpoilers => Action::RehideSpoilers(place),
        MenuChoice::AddToChannelList | MenuChoice::RemoveFromChannelList => Action::FollowChannel {
            room: place,
            follow: choice == MenuChoice::AddToChannelList,
        },
        // The channel's category goes, with every channel it lists.
        MenuChoice::UnfollowCategory => {
            let Some(category) = app.client.app.category_of(&place) else {
                return Task::none();
            };
            Action::FollowChannel {
                room: category,
                follow: false,
            }
        }
        MenuChoice::CreateChannel => Action::NewChannel {
            place,
            kind: ChannelKind::Text,
        },
        MenuChoice::CreateCategory => Action::NewChannel {
            place,
            kind: ChannelKind::Category,
        },
        MenuChoice::CreateEvent => Action::EditEvent {
            server: place,
            event: None,
        },
        MenuChoice::DuplicateChannel => Action::AskChannel(ChannelAsk::Duplicate(place)),
        MenuChoice::DeleteChannel => Action::AskChannel(ChannelAsk::Delete(place)),
        MenuChoice::EditThreadTags => Action::AskChannel(ChannelAsk::EditThreadTags(place)),
        MenuChoice::CloseThread
        | MenuChoice::ReopenThread
        | MenuChoice::LockThread
        | MenuChoice::UnlockThread
        | MenuChoice::ThreadInvitable
        | MenuChoice::PinPost
        | MenuChoice::UnpinPost => Action::ChangeThread {
            room: place,
            choice,
        },
        MenuChoice::LeaveServer => Action::AskLeaveServer(place),
        MenuChoice::FolderSettings => Action::OpenFolderSettings(place),
        MenuChoice::JoinThread | MenuChoice::LeaveThread => Action::JoinThread {
            room: place,
            join: choice == MenuChoice::JoinThread,
            location: "Context Menu",
        },
        MenuChoice::CopyLink => return iced::clipboard::write(network_link(&place)),
        MenuChoice::CopyId => return iced::clipboard::write(network_id(&place).to_owned()),
        MenuChoice::CopyUserId => {
            let rooms = &app.client.state().rooms;
            let person = rooms.iter().find(|room| room.id == place);
            return match person.and_then(|room| room.person.clone()) {
                Some(user) => iced::clipboard::write(user),
                None => Task::none(),
            };
        }
        MenuChoice::CollapseCategory => {
            return crate::sidebar::tree::fold_categories(app, &place, false);
        }
        MenuChoice::CollapseCategories => {
            return crate::sidebar::tree::fold_categories(app, &place, true);
        }
        MenuChoice::CloseFolders => return crate::menus::close_folders(app),
        // The rest of a DM's are about its person, as their own menu.
        choice => {
            let person = app
                .client
                .state()
                .rooms
                .iter()
                .find(|room| room.id == place)
                .and_then(|room| room.person.clone());
            return match person {
                Some(user) => crate::person_menu::choose_person(
                    app,
                    user,
                    crate::person_menu::CONTEXT_MENU,
                    choice,
                    None,
                ),
                None => Task::none(),
            };
        }
    };
    app.client.dispatch(action);
    crate::person_menu::keep_pins(app);
    app.sync()
}

/// What a submenu's row, or a row that carries what it's about, does:
/// `ticked` is a checkbox's new state.
pub fn sub_act(
    app: &mut App,
    menu: &Context,
    row: &MenuRow,
    ticked: Option<bool>,
) -> Task<Message> {
    let core = &app.client.app;
    let state = &core.state;
    let place = menu.place.clone().unwrap_or_default();
    // A conversation's menu is about it and its person; someone's
    // about them and their DM.
    let listed = state.rooms.iter().find(|room| room.id == place);
    let dm_with = |user: &str| {
        state
            .rooms
            .iter()
            .find(|room| room.direct && room.person.as_deref() == Some(user))
            .map(|room| room.id.clone())
    };
    let (room, user) = match (&menu.voice, listed) {
        (Some((_, user)), _) => (dm_with(user), Some(user.clone())),
        (None, Some(listed)) => (Some(place.clone()), listed.person.clone()),
        (None, None) => (dm_with(&place), Some(place.clone())),
    };
    // A member's choices act in the server of the channel they're in,
    // or of the settings listing them.
    let member_place = |user: &str| match &menu.voice {
        Some((room, _)) => Some(room.clone()),
        None => core
            .member_place(user)
            .map(str::to_owned)
            .or_else(|| state.selected.clone()),
    };
    let action = match row.act {
        // A switch says what it's turned to now.
        MenuAct::Notify(change) => Some(Action::ChangeNotifications {
            place,
            change: ticked.map_or(change, |on| change.turned(on)),
        }),
        // A folder's server's own, by the server in the row's key.
        MenuAct::NotifyServer(change) => Some(Action::ChangeNotifications {
            place: row.key.clone(),
            change: ticked.map_or(change, |on| change.turned(on)),
        }),
        MenuAct::SettingsPage(section) => Some(Action::OpenServerPage {
            server: place,
            section,
        }),
        // A DM's own menu, or its person's.
        MenuAct::MuteDm(muting) => room.map(|room| Action::MuteDm { room, muting }),
        MenuAct::NewPosts => Some(Action::FollowNewPosts {
            room: place,
            on: ticked.unwrap_or(true),
        }),
        MenuAct::ShowAll => Some(Action::ShowAllChannels {
            server: place,
            show: ticked.unwrap_or(true),
        }),
        MenuAct::Role => user.as_deref().and_then(|user| {
            Some(Action::ChangeMember {
                place: member_place(user)?,
                user: user.to_owned(),
                change: MemberChange::Role {
                    role: row.key.clone(),
                    add: ticked.unwrap_or(true),
                },
            })
        }),
        MenuAct::InviteTo => user.map(|user| Action::InviteToServer {
            user,
            server: row.key.clone(),
        }),
        // On a message, by its item; on someone, by their id.
        MenuAct::App => menu
            .item
            .clone()
            .or(user)
            .map(|target| Action::RunAppCommand {
                command: row.key.clone(),
                target: Some(target),
            }),
        MenuAct::MoveChannel(ref landing) => Some(Action::MoveChannel {
            room: place,
            landing: landing.clone(),
        }),
        MenuAct::MoveServer { ref target, before } => Some(Action::FileServer {
            server: place,
            target: target.clone(),
            before,
        }),
        // This account moves by joining there.
        MenuAct::MoveTo => user.as_deref().and_then(|user| {
            let place = member_place(user)?;
            let room = core.voice_place(&place, user)?;
            core.move_to(&room, user, &row.key)
        }),
        _ => None,
    };
    match action {
        Some(action) => {
            app.client.dispatch(action);
            app.sync()
        }
        None => Task::none(),
    }
}

/// A Discord channel's or category's notification choices, which its
/// menu and the header's bell build alike.
struct Notify {
    thread: Option<&'static str>,
    category: bool,
    /// A channel listed under a category, whose default is the category's.
    in_category: bool,
    settings: Notifications,
}

impl Notify {
    /// The mute row's text: whole, for a language that puts the kind
    /// elsewhere in it.
    fn mute_label(&self) -> &'static str {
        match (self.settings.muted, self.thread, self.category) {
            (false, Some("post"), _) => tr("Mute Post"),
            (false, Some(_), _) => tr("Mute Thread"),
            (false, None, false) => tr("Mute Channel"),
            (false, None, true) => tr("Mute Category"),
            (true, Some("post"), _) => tr("Unmute Post"),
            (true, Some(_), _) => tr("Unmute Thread"),
            (true, None, false) => tr("Unmute Channel"),
            (true, None, true) => tr("Unmute Category"),
        }
    }

    /// Mute for a time, in a submenu (a click on the row itself mutes
    /// until it's turned back on), or while muted, unmute, saying till
    /// when.
    fn mute_row(&self, twelve: bool) -> MenuRow {
        let muted = self.settings.muted;
        let label = self.mute_label();
        let mut row = MenuRow {
            icon: Some(if muted { Icon::Bell } else { Icon::BellOff }),
            subtitle: self
                .settings
                .muted_until
                .map(|until| muted_until(until / 1000, twelve).into()),
            ..MenuRow::plain(
                MenuAct::Notify(NotificationChange::Mute(Muting::Off)),
                label,
            )
        };
        if !muted {
            row.submenu = mute_times(|muting| MenuAct::Notify(NotificationChange::Mute(muting)));
            row.click = Some(MenuAct::Notify(NotificationChange::Mute(Muting::Always)));
        }
        row
    }

    /// The levels, the one chosen checked; following the category's or the
    /// server's says which that is.
    fn levels(&self) -> Vec<MenuRow> {
        [
            None,
            Some(NotifyLevel::All),
            Some(NotifyLevel::Mentions),
            Some(NotifyLevel::Nothing),
        ]
        .into_iter()
        .map(|level| {
            let label = match level {
                None if self.thread.is_some() => tr("Use Channel Default"),
                None if self.in_category => tr("Use Category Default"),
                None => tr("Use Server Default"),
                Some(level) => level_name(level),
            };
            MenuRow {
                subtitle: level
                    .is_none()
                    .then(|| level_name(self.settings.inherited).into()),
                check: if self.settings.level == level {
                    Check::Current
                } else {
                    Check::None
                },
                ..MenuRow::plain(MenuAct::Notify(NotificationChange::Level(level)), label)
            }
        })
        .collect()
    }
}

/// The levels a server's notification submenu offers, the one that
/// applies checked, then its switches.
fn server_levels(known: &yapfast_core::chat::ServerNotifications) -> Vec<MenuRow> {
    let current = known.own.level.unwrap_or(known.own.inherited);
    let mut rows: Vec<MenuRow> = [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .map(|level| MenuRow {
        check: if level == current {
            Check::Current
        } else {
            Check::None
        },
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::Level(Some(level))),
            level_name(level),
        )
    })
    .collect();
    rows.extend(server_switches(&[*known], MenuAct::Notify));
    rows
}

/// The switches under a server's notification levels, or under several
/// servers' at once: ticked where all of them have it on, and turning it
/// over for all of them.
fn server_switches(
    known: &[yapfast_core::chat::ServerNotifications],
    act: fn(NotificationChange) -> MenuAct,
) -> Vec<MenuRow> {
    use NotificationChange::{
        MobilePush, MuteEvents, SuppressEveryone, SuppressHighlights, SuppressRoles,
    };
    use yapfast_core::chat::ServerNotifications as Known;
    type Switch = (
        fn(&Known) -> bool,
        fn(bool) -> NotificationChange,
        &'static str,
    );
    let switches: [Switch; 5] = [
        (
            |known| known.suppress_everyone,
            SuppressEveryone,
            tr("Suppress @everyone and @here"),
        ),
        (
            |known| known.suppress_roles,
            SuppressRoles,
            tr("Suppress All Role @mentions"),
        ),
        (
            |known| known.suppress_highlights,
            SuppressHighlights,
            tr("Suppress Highlights"),
        ),
        (|known| known.mute_events, MuteEvents, tr("Mute New Events")),
        (
            |known| known.mobile_push,
            MobilePush,
            tr("Mobile Push Notifications"),
        ),
    ];
    switches
        .into_iter()
        .enumerate()
        .map(|(at, (is_on, change, label))| {
            let on = !known.is_empty() && known.iter().all(is_on);
            MenuRow {
                // The phone's stands apart, as in Discord's.
                separated: at == 0 || at == 4,
                check: Check::Box(on),
                ..MenuRow::plain(act(change(!on)), label)
            }
        })
        .collect()
}

/// A folder's notification levels and switches, for all its servers: a
/// level checked when they all have it, a switch ticked when they all have
/// it on, which turns it on for all of them, or off when it was.
fn folder_levels(
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
) -> Vec<MenuRow> {
    let known: Vec<_> = known.iter().filter_map(|(_, known)| *known).collect();
    let shared = |level: NotifyLevel| {
        !known.is_empty()
            && known
                .iter()
                .all(|known| known.own.level.unwrap_or(known.own.inherited) == level)
    };
    let mut rows: Vec<MenuRow> = [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .map(|level| MenuRow {
        check: if shared(level) {
            Check::Current
        } else {
            Check::None
        },
        ..MenuRow::plain(
            MenuAct::Notify(NotificationChange::Level(Some(level))),
            level_name(level),
        )
    })
    .collect();
    rows.extend(server_switches(&known, MenuAct::Notify));
    rows
}

/// When the last of a folder's timed mutes ends, if every server is muted
/// for a time; none while one is muted for good.
fn folder_muted_until(
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
) -> Option<u64> {
    known
        .iter()
        .map(|(_, known)| known.and_then(|known| known.own.muted_until))
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

/// A folder's servers, a list beside its menu, each saying how it notifies,
/// which a click opens.
fn folder_servers(
    app: &App,
    folder: &str,
    known: &[(String, Option<yapfast_core::chat::ServerNotifications>)],
    twelve: bool,
) -> Vec<MenuRow> {
    let state = app.client.state();
    state
        .folder_servers(folder)
        .map(|server| {
            let notifies = known
                .iter()
                .find(|(id, _)| *id == server.id)
                .and_then(|(_, known)| *known)
                .map(|known| {
                    let own = known.own;
                    if own.muted {
                        own.muted_until.map_or_else(
                            || tr("Muted").to_owned(),
                            |until| muted_until(until / 1000, twelve),
                        )
                    } else {
                        level_name(own.level.unwrap_or(own.inherited)).to_owned()
                    }
                });
            let own = known
                .iter()
                .find(|(id, _)| *id == server.id)
                .and_then(|(_, known)| *known);
            MenuRow {
                subtitle: notifies.map(Into::into),
                side: own
                    .map(|own| server_choices(&server.id, &own, twelve))
                    .unwrap_or_default(),
                ..MenuRow::plain(MenuAct::GoServer, server.name.clone()).key(server.id.clone())
            }
        })
        .collect()
}

/// A channel's or category's Move to... rows: the categories it may go into,
/// in a list of their own, then first and last beside those it's among.
fn channel_moves(core: &yapfast_core::application::Application, id: &str) -> Vec<MenuRow> {
    let Some(moves) = core.channel_moves(id) else {
        return Vec::new();
    };
    let to = |landing, able: bool, label: Cow<'static, str>| MenuRow {
        disabled: !able,
        ..MenuRow::plain(MenuAct::MoveChannel(landing), label)
    };
    let mut rows = Vec::new();
    if moves.categories.len() > 1 && moves.categories.iter().any(|(_, _, able)| *able) {
        let categories = moves
            .categories
            .into_iter()
            .enumerate()
            .map(|(at, (name, landing, able))| MenuRow {
                separated: at == 1,
                ..to(
                    landing,
                    able,
                    name.map_or(tr("No Category").into(), Into::into),
                )
            })
            .collect();
        rows.push(MenuRow {
            side: categories,
            ..MenuRow::plain(MenuAct::OpenSide, tr("Category"))
        });
    }
    let (first, last) = if moves.in_category {
        (tr("First in Category"), tr("Last in Category"))
    } else {
        (tr("First in List"), tr("Last in List"))
    };
    let mut separated = !rows.is_empty();
    for (place, label) in [(moves.first, first), (moves.last, last)] {
        if let Some((able, landing)) = place {
            rows.push(MenuRow {
                separated: std::mem::take(&mut separated),
                ..to(landing, able, label.into())
            });
        }
    }
    rows
}

/// A server's or folder's Move to... rows: the rail's folders, in a list of
/// their own, then first and last beside those it's among.
fn rail_moves(app: &App, id: &str) -> Vec<MenuRow> {
    let (mut folders, mut rows) = (Vec::new(), Vec::new());
    for step in app.client.app.rail_moves(id) {
        let label: Cow<'static, str> = match &step.to {
            RailPlace::NoFolder => tr("No Folder").into(),
            RailPlace::Folder(folder) => crate::rail::folder_name(app, folder).into(),
            RailPlace::First { in_folder: true } => tr("First in Folder").into(),
            RailPlace::First { .. } => tr("First in List").into(),
            RailPlace::Last { in_folder: true } => tr("Last in Folder").into(),
            RailPlace::Last { .. } => tr("Last in List").into(),
        };
        let row = MenuRow {
            disabled: !step.able,
            ..MenuRow::plain(
                MenuAct::MoveServer {
                    target: step.target,
                    before: step.before,
                },
                label,
            )
        };
        match step.to {
            RailPlace::NoFolder | RailPlace::Folder(_) => folders.push(row),
            RailPlace::First { .. } | RailPlace::Last { .. } => rows.push(row),
        }
    }
    if !folders.is_empty() {
        if let Some(first) = rows.first_mut() {
            first.separated = true;
        }
        rows.insert(
            0,
            MenuRow {
                side: folders,
                ..MenuRow::plain(MenuAct::OpenSide, tr("Folder"))
            },
        );
    }
    rows
}

/// What a server's Copy Server Info copies: its id, and the addresses of its
/// pictures.
fn server_info(core: &yapfast_core::application::Application, id: &str) -> Vec<MenuRow> {
    let server = core.state.servers.iter().find(|server| server.id == id);
    let picture = |address: Option<&String>, label| {
        let address = address.filter(|address| !address.is_empty())?;
        let address = address
            .rsplit_once("?size=")
            .map_or_else(|| address.clone(), |(base, _)| format!("{base}?size=1024"));
        Some(MenuRow::new(MenuAct::CopyTextLink, label, Icon::Link).key(address))
    };
    let mut rows = vec![MenuRow::new(
        MenuAct::Place(MenuChoice::CopyId),
        tr("Copy Server ID"),
        Icon::Id,
    )];
    if let Some(server) = server {
        rows.extend(picture(
            server.icon.as_ref(),
            tr("Copy Server Icon Image Link"),
        ));
        rows.extend(picture(
            server.banner.as_ref(),
            tr("Copy Server Banner Image Link"),
        ));
    }
    rows
}

/// A folder's server's own choices, which a right click on it in the
/// folder's Servers list opens beside it, as its own menu has them in one
/// list: mute for each time (or Unmute server while it's muted, saying
/// till when), its levels and its two switches. Each changes that server
/// alone, by its id in the rows' keys.
fn server_choices(
    server: &str,
    known: &yapfast_core::chat::ServerNotifications,
    twelve: bool,
) -> Vec<MenuRow> {
    let own = known.own;
    let mut rows: Vec<MenuRow> = if own.muted {
        vec![MenuRow {
            icon: Some(Icon::Bell),
            subtitle: own
                .muted_until
                .map(|until| muted_until(until / 1000, twelve).into()),
            ..MenuRow::plain(
                MenuAct::NotifyServer(NotificationChange::Mute(Muting::Off)),
                tr("Unmute Server"),
            )
        }]
    } else {
        mute_times(|muting| MenuAct::NotifyServer(NotificationChange::Mute(muting)))
    };
    let current = own.level.unwrap_or(own.inherited);
    for (at, level) in [
        NotifyLevel::All,
        NotifyLevel::Mentions,
        NotifyLevel::Nothing,
    ]
    .into_iter()
    .enumerate()
    {
        rows.push(MenuRow {
            separated: at == 0,
            check: if level == current {
                Check::Current
            } else {
                Check::None
            },
            ..MenuRow::plain(
                MenuAct::NotifyServer(NotificationChange::Level(Some(level))),
                level_name(level),
            )
        });
    }
    rows.extend(server_switches(&[*known], MenuAct::NotifyServer));
    rows.into_iter()
        .map(|row| row.key(server.to_owned()))
        .collect()
}

/// What a level is called, as Discord's client words it.
fn level_name(level: NotifyLevel) -> &'static str {
    match level {
        NotifyLevel::All => tr("All Messages"),
        NotifyLevel::Mentions => tr("Only @mentions"),
        NotifyLevel::Nothing => tr("Nothing"),
    }
}

/// How long a mute lasts, as its submenu offers: each time, as `act` makes
/// it.
pub fn mute_times(act: fn(Muting) -> MenuAct) -> Vec<MenuRow> {
    MUTE_TIMES
        .into_iter()
        .map(|muting| {
            let label: String = match muting {
                Muting::Minutes(15) => tr("For 15 Minutes").into(),
                Muting::Minutes(60) => tr("For 1 Hour").into(),
                Muting::Minutes(minutes) if minutes % 60 == 0 => {
                    i18n::fill(tr("For {} Hours"), &[&(minutes / 60)])
                }
                Muting::Minutes(minutes) => i18n::fill(tr("For {} Minutes"), &[&minutes]),
                Muting::Always | Muting::Off => tr("Until I turn it back on").into(),
            };
            MenuRow::plain(act(muting), label)
        })
        .collect()
}

/// When a mute ends, as its Unmute row says it.
fn muted_until(seconds: u64, twelve_hour: bool) -> String {
    i18n::fill(tr("Muted until {}"), &[&until(seconds, twelve_hour)])
}

/// When something ends, a Unix time: the time today, or the day too.
pub fn until(seconds: u64, twelve_hour: bool) -> String {
    use yapfast_core::clock;
    let now = clock::now_ms() / 1000;
    let time = clock::time_on(seconds, twelve_hour);
    let on = clock::day(seconds);
    if on == clock::day(now) {
        time
    } else {
        format!("{on}, {time}")
    }
}

/// A choice's icon, in every menu that offers it.
pub fn icon(choice: MenuChoice) -> Icon {
    use MenuChoice as C;
    match choice {
        C::AddFavorite | C::RemoveFavorite => Icon::Star,
        C::MarkRead => Icon::Check,
        C::MarkUnread => Icon::MessageCircle,
        C::JoinVoice | C::Call | C::Ring | C::JoinQuietly => Icon::Phone,
        C::WatchStream => Icon::Eye,
        C::StopRinging => Icon::PhoneOff,
        C::SpeakOnStage | C::InviteToSpeak => Icon::Mic,
        C::RequestToSpeak | C::CancelRequestToSpeak => Icon::Hand,
        C::LeaveStage | C::MoveToAudience => Icon::MicOff,
        C::TransferVoice => Icon::Phone,
        C::ActiveThreads => Icon::Thread,
        C::AppDirectory => Icon::Globe,
        C::Verify => Icon::UserCheck,
        C::Unverify => Icon::UserMinus,
        C::OpenChat => Icon::ForumPost,
        C::SetVoiceStatus => Icon::Pencil,
        C::ClearVoiceStatus => Icon::X,
        C::Profile => Icon::User,
        C::Message => Icon::Dm,
        C::AddFriend | C::AcceptFriend | C::InviteToServer | C::Invite => Icon::UserPlus,
        C::CancelFriendRequest | C::CloseDm => Icon::X,
        C::Pin | C::PinChannel => Icon::Pin,
        C::Unpin | C::UnpinChannel => Icon::PinOff,
        C::AddNote => Icon::StickyNote,
        C::AddNickname | C::EditNickname | C::AddLocalNickname | C::EditLocalNickname => {
            Icon::UserPen
        }
        C::LeaveGroup | C::LeaveServer | C::LeaveThread => Icon::LogOut,
        C::Apps => Icon::Slash,
        C::ServerSettings | C::FolderSettings => Icon::Settings,
        C::ServerBoost => Icon::Gem,
        C::ServerTag => Icon::Verified,
        C::Unfriend => Icon::UserMinus,
        C::Ignore
        | C::Unignore
        | C::HideMuted
        | C::RemoveFromChannelList
        | C::RehideSpoilers
        | C::UnfollowCategory => Icon::EyeOff,
        C::ShowAllChannels | C::AddToChannelList => Icon::Eye,
        C::Block | C::Unblock => Icon::Ban,
        C::Mute | C::ChannelMute | C::MuteServer | C::MuteFolder => Icon::BellOff,
        C::Unmute
        | C::ChannelNotifications
        | C::UnmuteServer
        | C::ServerNotifications
        | C::UnmuteFolder
        | C::FolderNotifications => Icon::Bell,
        C::CopyLink => Icon::Copy,
        C::CopyId | C::CopyUserId => Icon::Id,
        C::MoveChannel | C::MoveServer => Icon::Forward,
        C::CollapseCategory | C::CollapseCategories | C::CloseFolders => Icon::ChevronUp,
        C::FolderServers => Icon::Folder,
        C::Mention => Icon::AtSign,
        C::ServerNickname | C::EditChannel | C::EditServerProfile | C::EditGroup => Icon::Pencil,
        C::Roles | C::ServerPrivacy => Icon::Shield,
        C::Timeout | C::RemoveTimeout => Icon::Clock,
        C::Kick | C::RemoveFromGroup | C::RemoveFromThread => Icon::UserX,
        C::Ban => Icon::Gavel,
        C::TransferOwnership | C::TransferGroupOwnership => Icon::Crown,
        C::LocalMute | C::SelfMute | C::ServerMute => Icon::MicOff,
        C::StreamMute => Icon::VolumeOff,
        C::SoundboardMute => Icon::Soundboard,
        C::DisableVideo => Icon::VideoOff,
        C::VerificationCode => Icon::UserCheck,
        C::AskToStream => Icon::ScreenShare,
        C::SelfDeafen | C::ServerDeafen => Icon::HeadphoneOff,
        C::MoveTo => Icon::Forward,
        C::Disconnect => Icon::PhoneOff,
        C::CreateChannel => Icon::CirclePlus,
        C::CreateCategory => Icon::FolderPlus,
        C::CreateEvent => Icon::Calendar,
        C::ServerInsights => Icon::ChartBar,
        C::SecurityActions | C::EditSecurityActions => Icon::Lock,
        C::DuplicateChannel => Icon::CopyPlus,
        C::DeleteChannel => Icon::Trash,
        C::JoinThread | C::CloseThread | C::ReopenThread => Icon::Thread,
        C::LockThread | C::UnlockThread => Icon::Lock,
        C::ThreadInvitable => Icon::UserPlus,
        C::PinPost => Icon::Pin,
        C::UnpinPost => Icon::PinOff,
        C::EditThread | C::EditThreadTags => Icon::Pencil,
        C::ExpandThread => Icon::Maximize,
        C::SearchThread => Icon::Search,
        C::ThreadPins => Icon::Pin,
    }
}

/// What a menu row says for a choice.
pub fn label(choice: MenuChoice) -> &'static str {
    match choice {
        MenuChoice::MarkRead => tr("Mark As Read"),
        MenuChoice::MarkUnread => tr("Mark Unread"),
        MenuChoice::JoinVoice => tr("Join voice"),
        MenuChoice::OpenChat => tr("Open Chat"),
        MenuChoice::SetVoiceStatus => tr("Set Channel Status"),
        MenuChoice::ClearVoiceStatus => tr("Clear Channel Status"),
        MenuChoice::Profile => tr("Profile"),
        MenuChoice::Message => tr("Message"),
        MenuChoice::AddFriend => tr("Add Friend"),
        MenuChoice::AcceptFriend => tr("Accept Friend Request"),
        MenuChoice::CancelFriendRequest => tr("Cancel Friend Request"),
        MenuChoice::Pin => tr("Pin"),
        MenuChoice::Unpin => tr("Unpin"),
        MenuChoice::Call => tr("Start a Call"),
        MenuChoice::Ring => tr("Ring to Call"),
        MenuChoice::WatchStream => tr("Watch Stream"),
        MenuChoice::JoinQuietly => tr("Join Without Entrance Sound"),
        MenuChoice::StopRinging => tr("Stop Ringing"),
        MenuChoice::SpeakOnStage => tr("Speak on Stage"),
        MenuChoice::RequestToSpeak => tr("Request to Speak"),
        MenuChoice::CancelRequestToSpeak => tr("Cancel Request to Speak"),
        MenuChoice::LeaveStage => tr("Leave the Stage"),
        MenuChoice::InviteToSpeak => tr("Invite to Speak"),
        MenuChoice::MoveToAudience => tr("Move to Audience"),
        MenuChoice::TransferVoice => tr("Transfer Voice to This Device"),
        MenuChoice::ActiveThreads => tr("Active Threads"),
        MenuChoice::AppDirectory => tr("App Directory"),
        MenuChoice::Verify => tr("Verify Member"),
        MenuChoice::Unverify => tr("Unverify Member"),
        MenuChoice::AddNote => tr("Add Note"),
        MenuChoice::AddNickname => tr("Add Friend Nickname"),
        MenuChoice::EditNickname => tr("Change Friend Nickname"),
        MenuChoice::AddLocalNickname => tr("Add nickname"),
        MenuChoice::EditLocalNickname => tr("Change local nickname"),
        MenuChoice::CloseDm => tr("Close DM"),
        MenuChoice::LeaveGroup => tr("Leave Group"),
        MenuChoice::EditGroup => tr("Edit Group"),
        MenuChoice::InviteToServer => tr("Invite to Server"),
        MenuChoice::Apps => tr("Apps"),
        MenuChoice::Unfriend => tr("Remove Friend"),
        MenuChoice::Ignore => tr("Ignore"),
        MenuChoice::Unignore => tr("Unignore"),
        MenuChoice::Block => tr("Block"),
        MenuChoice::Unblock => tr("Unblock"),
        MenuChoice::Mute => tr("Mute"),
        MenuChoice::Unmute => tr("Unmute"),
        MenuChoice::CopyLink => tr("Copy Link"),
        MenuChoice::CopyId | MenuChoice::CopyUserId => tr("Copy User ID"),
        MenuChoice::MoveChannel | MenuChoice::MoveServer => tr("Move to..."),
        MenuChoice::CollapseCategory => tr("Collapse Category"),
        MenuChoice::CollapseCategories => tr("Collapse All Categories"),
        MenuChoice::CloseFolders => tr("Close All Folders"),
        MenuChoice::FolderServers => tr("Servers"),
        MenuChoice::Mention => tr("Mention"),
        MenuChoice::ServerNickname => tr("Change Nickname"),
        MenuChoice::Roles => tr("Roles"),
        MenuChoice::RemoveTimeout => tr("Remove timeout"),
        MenuChoice::Timeout => tr("Time out"),
        MenuChoice::Kick => tr("Kick"),
        MenuChoice::Ban => tr("Ban"),
        MenuChoice::TransferOwnership => tr("Transfer Ownership"),
        MenuChoice::RemoveFromGroup => tr("Remove From Group"),
        MenuChoice::RemoveFromThread => tr("Remove from Thread"),
        MenuChoice::TransferGroupOwnership => tr("Make Group Owner"),
        MenuChoice::LocalMute | MenuChoice::SelfMute => tr("Mute"),
        MenuChoice::StreamMute => tr("Mute Stream"),
        MenuChoice::SoundboardMute => tr("Mute Soundboard"),
        MenuChoice::DisableVideo => tr("Disable Video"),
        MenuChoice::VerificationCode => tr("View Verification Code"),
        MenuChoice::AskToStream => tr("Ask to Stream"),
        MenuChoice::SelfDeafen => tr("Deafen"),
        MenuChoice::MoveTo => tr("Move to"),
        MenuChoice::ServerMute => tr("Server Mute"),
        MenuChoice::ServerDeafen => tr("Server Deafen"),
        MenuChoice::Disconnect => tr("Disconnect"),
        MenuChoice::ChannelMute => tr("Mute"),
        MenuChoice::ChannelNotifications => tr("Notification Settings"),
        MenuChoice::MuteServer => tr("Mute Server"),
        MenuChoice::UnmuteServer => tr("Unmute Server"),
        MenuChoice::ServerNotifications | MenuChoice::FolderNotifications => {
            tr("Notification Settings")
        }
        MenuChoice::ServerPrivacy => tr("Privacy Settings"),
        MenuChoice::MuteFolder => tr("Mute folder"),
        MenuChoice::UnmuteFolder => tr("Unmute folder"),
        MenuChoice::FolderSettings => tr("Folder Settings"),
        MenuChoice::ShowAllChannels => tr("Show All Channels"),
        MenuChoice::HideMuted => tr("Hide Muted Channels"),
        MenuChoice::Invite => tr("Invite to Channel"),
        MenuChoice::AddFavorite => tr("Add to Favorites"),
        MenuChoice::RemoveFavorite => tr("Remove from Favorites"),
        MenuChoice::PinChannel => tr("Pin Channel to Top"),
        MenuChoice::UnpinChannel => tr("Unpin Channel"),
        MenuChoice::AddToChannelList => tr("Add to Channel List"),
        MenuChoice::RemoveFromChannelList => tr("Remove from Channel List"),
        MenuChoice::RehideSpoilers => tr("Re-hide Spoiler Channel"),
        MenuChoice::UnfollowCategory => tr("Unfollow Channel Category"),
        MenuChoice::CreateChannel => tr("Create Text Channel"),
        MenuChoice::CreateCategory => tr("Create Category"),
        MenuChoice::CreateEvent => tr("Create Event"),
        MenuChoice::ServerInsights => tr("Server Insights"),
        MenuChoice::SecurityActions => tr("Security Actions"),
        MenuChoice::EditSecurityActions => tr("Edit Security Actions"),
        MenuChoice::EditChannel => tr("Edit Channel"),
        MenuChoice::DuplicateChannel => tr("Duplicate Channel"),
        MenuChoice::DeleteChannel => tr("Delete Channel"),
        MenuChoice::LeaveServer => tr("Leave Server"),
        MenuChoice::JoinThread => tr("Join Thread"),
        MenuChoice::LeaveThread => tr("Leave Thread"),
        MenuChoice::EditThread => tr("Edit Thread"),
        MenuChoice::EditThreadTags => tr("Edit Tags"),
        MenuChoice::CloseThread => tr("Close Thread"),
        MenuChoice::ReopenThread => tr("Open Thread"),
        MenuChoice::LockThread => tr("Lock Thread"),
        MenuChoice::UnlockThread => tr("Unlock Thread"),
        MenuChoice::ThreadInvitable => tr("Anyone can invite"),
        MenuChoice::PinPost => tr("Pin Post"),
        MenuChoice::UnpinPost => tr("Unpin Post"),
        MenuChoice::ExpandThread => tr("Open in full view"),
        MenuChoice::SearchThread => tr("Search"),
        MenuChoice::ThreadPins => tr("Pins"),
        MenuChoice::EditServerProfile => tr("Edit Per-server Profile"),
        MenuChoice::ServerSettings => tr("Server Settings"),
        MenuChoice::ServerBoost => tr("Server Boost"),
        MenuChoice::ServerTag => tr("Server Tag"),
    }
}
