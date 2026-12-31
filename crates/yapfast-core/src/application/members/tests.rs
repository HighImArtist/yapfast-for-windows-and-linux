use super::{
    fixture::{member_server as server, member_server_owned, with_clubs, with_vanity},
    *,
};
use MenuChoice::*;

const SERVER: &str = "discord:10";
const GENERAL: &str = "discord:10:11";

fn staff() -> Application {
    server(&["30"])
}

#[test]
fn a_member_below_gets_every_choice_in_discords_order() {
    let app = staff();
    assert_eq!(
        app.person_choices("4"),
        [
            Profile,
            Mention,
            Message,
            Call,
            AddNote,
            AddNickname,
            ServerNickname,
            Unfriend,
            Ignore,
            Block,
            Roles,
            // Dave is in one of the server's voice channels.
            MoveTo,
            ServerMute,
            ServerDeafen,
            Disconnect,
            Timeout,
            Kick,
            Ban,
            CopyId
        ]
    );
}

#[test]
fn nobody_acts_on_those_above_them_or_the_owner() {
    let app = staff();
    let personal = [
        Profile, Mention, Message, Call, AddNote, AddFriend, Ignore, Block, Roles, CopyId,
    ];
    assert_eq!(app.person_choices("3"), personal, "Cara, a Lead");
    assert_eq!(app.person_choices("99"), personal, "Owen, the owner");
    // An equal: Staff can't act on Staff.
    let app = server(&["40"]);
    assert_eq!(
        app.person_choices("3"),
        [
            Profile, Mention, Message, Call, AddNote, AddFriend, Ignore, Block, CopyId
        ],
        "Leads may do nothing, to another Lead"
    );
}

#[test]
fn administrators_are_never_timed_out_and_a_timeout_can_end() {
    let app = staff();
    let gus = app.person_choices("6");
    assert!(gus.ends_with(&[Kick, Ban, CopyId]), "{gus:?}");
    let hal = app.person_choices("7");
    assert!(
        hal.ends_with(&[RemoveTimeout, Kick, Ban, CopyId]),
        "{hal:?}"
    );
}

#[test]
fn ones_own_entry_has_no_friend_or_moderation_choices() {
    // Her own nickname is in her per-server profile, as Discord's menu
    // has it, whether or not she may change it.
    assert_eq!(
        staff().person_choices("1"),
        [
            Profile,
            EditServerProfile,
            Roles,
            // In one of its voice channels, on another client.
            MoveTo,
            ServerMute,
            ServerDeafen,
            CopyId
        ]
    );
    // Without Manage Roles.
    assert_eq!(
        server(&["20"]).person_choices("1"),
        [Profile, EditServerProfile, MoveTo, CopyId]
    );
}

#[test]
fn without_permissions_only_personal_choices_show() {
    let app = server(&["20"]);
    assert_eq!(
        app.person_choices("4"),
        [
            Profile,
            Mention,
            Message,
            Call,
            AddNote,
            AddNickname,
            Unfriend,
            Ignore,
            Block,
            CopyId
        ]
    );
    // Outside a server's channel, someone's menu is the usual one.
    let mut app = staff();
    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    assert!(!app.person_choices("4").contains(&Kick));
}

#[test]
fn the_roles_submenu_ticks_held_roles_and_greys_those_out_of_reach() {
    let app = staff();
    let roles: Vec<_> = app
        .role_choices(GENERAL, "4")
        .into_iter()
        .map(|choice| (choice.role.name, choice.held, choice.grantable))
        .collect();
    let row = |name: &str, held, grantable| (name.to_owned(), held, grantable);
    assert_eq!(
        roles,
        [
            row("Leads", false, false),
            row("Staff", false, false),
            row("Crew", true, true),
            row("Bot", false, false),
            row("Wardens", false, true),
        ],
        "highest first: above or at her own, or managed, she can't"
    );
    assert!(
        Arc::ptr_eq(
            &app.member_roles(GENERAL, "4"),
            &app.member_roles(SERVER, "4")
        ),
        "shared with the names, not copied"
    );
}

#[test]
fn the_owner_and_those_with_manage_roles_give_the_roles_below_their_own() {
    use yapfast_discord::ready::permission::{ADMINISTRATOR, MANAGE_ROLES, SEND_MESSAGES};
    let given = |roles: &[&str], owner: &str, staff: u64| -> Vec<String> {
        member_server_owned(roles, owner, staff)
            .role_choices(GENERAL, "4")
            .into_iter()
            .filter(|choice| choice.grantable)
            .map(|choice| choice.role.name)
            .collect()
    };
    // Never Bot, which Discord manages.
    let below = ["Crew", "Wardens"];
    assert_eq!(given(&[], "1", 0), ["Leads", "Staff", "Crew", "Wardens"]);
    assert_eq!(given(&["30"], "99", ADMINISTRATOR), below);
    assert_eq!(given(&["30"], "99", MANAGE_ROLES), below);
    assert!(given(&["30"], "99", SEND_MESSAGES).is_empty());
    // An administrator whose own role is the lowest.
    assert!(given(&["60"], "99", 0).is_empty());
}

#[test]
fn a_role_shows_as_given_until_discord_refuses_it() {
    let mut app = staff();
    let give = |app: &mut Application| {
        app.dispatch(Action::ChangeMember {
            place: GENERAL.into(),
            user: "4".into(),
            change: MemberChange::Role {
                role: "60".into(),
                add: true,
            },
        })
    };
    let held = |app: &Application| {
        let mut roles = app.role_choices(GENERAL, "4").into_iter();
        roles.find(|choice| choice.role.id == "60").unwrap().held
    };
    assert_eq!(give(&mut app).len(), 1);
    assert!(held(&app), "at once");
    assert!(give(&mut app).is_empty(), "one change at a time");
    app.apply(Event::RoleChanged {
        server: SERVER.into(),
        user: "4".into(),
        role: "60".into(),
        result: Err("Missing Permissions".into()),
    });
    assert!(!held(&app), "it goes back");
    assert_eq!(app.state.notice.as_deref(), Some("Missing Permissions"));
    assert_eq!(give(&mut app).len(), 1, "and may be tried again");
}

#[test]
fn roles_and_the_end_of_a_timeout_change_straight_from_the_menu() {
    let mut app = staff();
    let mut change = |user: &str, change| {
        app.dispatch(Action::ChangeMember {
            place: GENERAL.into(),
            user: user.into(),
            change,
        })
    };
    let crew = MemberChange::Role {
        role: "20".into(),
        add: false,
    };
    assert!(matches!(
        change("4", crew.clone()).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Member { server, user, change }))]
            if server == SERVER && user == "4" && *change == crew
    ));
    let leads = MemberChange::Role {
        role: "40".into(),
        add: true,
    };
    assert!(change("4", leads).is_empty(), "above her");
    let end = MemberChange::Timeout {
        until_ms: None,
        reason: String::new(),
    };
    assert_eq!(change("7", end.clone()).len(), 1);
    assert!(change("4", end).is_empty(), "Dave isn't timed out");
    assert!(
        change(
            "4",
            MemberChange::Kick {
                reason: String::new()
            }
        )
        .is_empty(),
        "a kick asks first"
    );
}

#[test]
fn moderation_asks_first_with_a_reason() {
    let mut app = staff();
    let mut ask = |user: &str, ask| {
        app.dispatch(Action::AskMember {
            place: GENERAL.into(),
            user: user.into(),
            ask,
        });
        app.state.person_dialog.clone()
    };
    assert!(ask("3", PersonAsk::Kick).is_none(), "Cara is above her");
    assert!(ask("99", PersonAsk::Ban).is_none(), "the owner");
    assert!(ask("6", PersonAsk::Timeout).is_none(), "an administrator");
    assert!(ask("7", PersonAsk::Timeout).is_none(), "timed out already");
    let dialog = ask("4", PersonAsk::Kick).unwrap();
    assert_eq!(
        (dialog.name.as_str(), dialog.server.as_deref()),
        ("Dave", Some(SERVER))
    );
    let sent = |effects: Vec<Effect>| match effects.as_slice() {
        [Effect::Backend(Command::Discord(DiscordCommand::Member { change, .. }))] => {
            change.clone()
        }
        other => panic!("{:?}", other.len()),
    };
    assert_eq!(
        sent(app.dispatch(Action::AnswerPerson(" spam ".into()))),
        MemberChange::Kick {
            reason: "spam".into()
        }
    );
    assert!(app.state.person_dialog.as_ref().unwrap().saving);
    app.apply(Event::PersonSaved(Ok(())));
    assert!(app.state.person_dialog.is_none());

    app.dispatch(Action::AskMember {
        place: GENERAL.into(),
        user: "4".into(),
        ask: PersonAsk::Ban,
    });
    app.dispatch(Action::ChoosePersonOption(6));
    assert_eq!(
        sent(app.dispatch(Action::AnswerPerson(String::new()))),
        MemberChange::Ban {
            delete_seconds: 7 * 24 * 3600,
            reason: String::new()
        }
    );
    app.apply(Event::PersonSaved(Err("Could not ban them: 403".into())));
    let dialog = app.state.person_dialog.as_ref().unwrap();
    assert!(
        !dialog.saving && dialog.error.is_some(),
        "it stays, saying why"
    );

    app.dispatch(Action::AskMember {
        place: GENERAL.into(),
        user: "4".into(),
        ask: PersonAsk::Timeout,
    });
    app.dispatch(Action::ChoosePersonOption(3));
    let before = crate::clock::now_ms();
    let MemberChange::Timeout {
        until_ms: Some(until),
        reason,
    } = sent(app.dispatch(Action::AnswerPerson("calm down".into())))
    else {
        panic!("a timeout");
    };
    assert_eq!(reason, "calm down");
    assert!(
        (before + 3_600_000..before + 3_610_000).contains(&until),
        "an hour"
    );
}

#[test]
fn nicknames_change_for_oneself_and_those_below() {
    let mut app = staff();
    app.dispatch(Action::AskMember {
        place: SERVER.into(),
        user: "1".into(),
        ask: PersonAsk::ServerNickname,
    });
    let dialog = app.state.person_dialog.clone().unwrap();
    assert_eq!(dialog.text.as_deref(), Some("Al"), "her nickname as it is");
    assert!(matches!(
        app.dispatch(Action::AnswerPerson("Alice".into())).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Member { user, change: MemberChange::Nickname(nick), .. }))]
            if user == "1" && nick == "Alice"
    ));
    app.dispatch(Action::ClosePersonDialog);
    app.dispatch(Action::AskMember {
        place: SERVER.into(),
        user: "3".into(),
        ask: PersonAsk::ServerNickname,
    });
    assert!(app.state.person_dialog.is_none(), "not a Lead's");
    app.dispatch(Action::AskMember {
        place: SERVER.into(),
        user: "4".into(),
        ask: PersonAsk::ServerNickname,
    });
    assert_eq!(
        app.state.person_dialog.as_ref().unwrap().text.as_deref(),
        Some(""),
        "Dave has none"
    );
}

#[test]
fn a_members_note_and_dm_need_no_dm_first() {
    let mut app = staff();
    assert!(matches!(
        app.dispatch(Action::AskPerson { user: "3".into(), ask: PersonAsk::Note, location: "ContextMenu" }).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Note { user }))] if user == "3"
    ));
    assert_eq!(app.state.person_dialog.as_ref().unwrap().name, "Cara");
    app.dispatch(Action::ClosePersonDialog);
    app.dispatch(Action::AskPerson {
        user: "3".into(),
        ask: PersonAsk::Nickname,
        location: "ContextMenu",
    });
    assert!(app.state.person_dialog.is_none(), "Cara isn't a friend");
    assert!(matches!(
        app.dispatch(Action::MessagePerson("3".into())).as_slice(),
        [Effect::Backend(Command::StartDm { id, discord: true })] if id == "3"
    ));
}

#[test]
fn mentioning_a_member_puts_their_name_in_the_draft() {
    let mut app = staff();
    app.dispatch(Action::SetDraft("thanks".into()));
    app.dispatch(Action::MentionPerson("3".into()));
    assert_eq!(app.state.draft(), "thanks @Cara ");
    app.dispatch(Action::MentionPerson("1".into()));
    assert_eq!(app.state.draft(), "thanks @Cara ", "not oneself");
}

#[test]
fn calling_someone_starts_the_dm_and_then_its_call() {
    let mut app = staff();
    assert!(matches!(
        app.dispatch(Action::CallPerson("4".into())).as_slice(),
        [Effect::Backend(Command::StartDm { id, discord: true })] if id == "4"
    ));
    assert!(app.pending_call);
    app.apply(Event::DmStarted(Err("no".into())));
    assert!(!app.pending_call, "nothing to call once it failed");
    assert!(
        matches!(
            app.dispatch(Action::CallPerson("3".into())).as_slice(),
            [Effect::Backend(Command::StartDm { id, discord: true })] if id == "3"
        ),
        "Cara isn't a friend, and can be called all the same"
    );
    app.apply(Event::DmStarted(Err("no".into())));
    assert!(
        app.dispatch(Action::CallPerson("1".into())).is_empty(),
        "not oneself"
    );
    app.state.discord_blocked.push(chat::Blocked {
        id: "3".into(),
        name: "Cara".into(),
        username: None,
        avatar: None,
    });
    assert!(
        app.dispatch(Action::CallPerson("3".into())).is_empty(),
        "not someone blocked"
    );
}

#[test]
fn a_call_from_a_menu_asks_first_unless_told_not_to() {
    let mut app = staff();
    let ask = || Action::AskPerson {
        user: "4".into(),
        ask: PersonAsk::Call,
        location: "ContextMenu",
    };
    assert!(app.dispatch(ask()).is_empty(), "nothing goes yet");
    assert!(!app.pending_call);
    assert!(app.state.person_dialog.is_some());
    assert!(matches!(
        app.dispatch(Action::AnswerPerson(String::new())).as_slice(),
        [Effect::Backend(Command::StartDm { id, discord: true })] if id == "4"
    ));
    assert!(app.state.person_dialog.is_none());
    app.apply(Event::DmStarted(Err("no".into())));
    app.dispatch(Action::SkipCallPrompt(true));
    assert!(matches!(
        app.dispatch(ask()).as_slice(),
        [Effect::Backend(Command::StartDm { id, discord: true })] if id == "4"
    ));
    assert!(app.state.person_dialog.is_none());
}

fn names(servers: Vec<&ChatServer>) -> Vec<&str> {
    servers
        .into_iter()
        .map(|server| server.name.as_str())
        .collect()
}

#[test]
fn invite_to_server_lists_where_one_may_invite_but_the_server_theyre_shown_in() {
    let mut app = staff();
    assert!(
        !app.person_choices("4").contains(&InviteToServer),
        "nowhere to invite to"
    );
    with_clubs(&mut app);
    // Discord's client lists every other server, as it doesn't know whom
    // they share with this account.
    assert_eq!(names(app.invite_servers("3")), ["Club"]);
    assert_eq!(
        app.person_choices("4"),
        [
            Profile,
            Mention,
            Message,
            Call,
            AddNote,
            AddNickname,
            ServerNickname,
            InviteToServer,
            Unfriend,
            Ignore,
            Block,
            Roles,
            ServerMute,
            ServerDeafen,
            Disconnect,
            Timeout,
            Kick,
            Ban,
            CopyId
        ],
        "after Change nickname, before Remove friend, as in Discord's"
    );
    assert!(app.invite_servers("1").is_empty(), "not oneself");
    assert!(app.invite_servers("8").is_empty(), "not a bot");
    // Discord refuses friend requests to bots, so none is offered or sent.
    assert_eq!(app.state.relation("8"), Relation::Bot);
    assert!(!app.person_choices("8").contains(&AddFriend));
    assert!(!app.person_choices("8").contains(&Call), "nor a call");
    assert!(app.dispatch(Action::Befriend("8".into())).is_empty());
    assert!(!app.person_choices("1").contains(&InviteToServer));
    // Away from the server, its own members may be invited to it too.
    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    assert_eq!(names(app.invite_servers("4")), ["Test", "Club"]);
    assert_eq!(
        app.person_choices("4"),
        [Profile, Message, InviteToServer, Block, CopyId],
        "a friend's"
    );
}

#[test]
fn inviting_someone_sends_them_a_link_to_the_first_channel_by_position() {
    let mut app = staff();
    with_clubs(&mut app);
    let invite = |app: &mut Application, server: &str| {
        app.dispatch(Action::InviteToServer {
            user: "3".into(),
            server: server.into(),
        })
    };
    assert!(matches!(
        invite(&mut app, "discord:50").as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::SendInvite { user, room }))]
            if user == "3" && room == "discord:50:54"
    ));
    assert!(
        invite(&mut app, "discord:60").is_empty(),
        "the server doesn't let her"
    );
    assert!(
        invite(&mut app, SERVER).is_empty(),
        "Cara is shown as its member"
    );
    app.apply(Event::InviteSent {
        user: "3".into(),
        room: "discord:50:54".into(),
        result: Err("Couldn't send the invite: no".into()),
    });
    assert_eq!(
        app.state.notice.as_deref(),
        Some("Couldn't send the invite: no")
    );
}

#[test]
fn invite_to_server_uses_the_vanity_link_only_with_channel_permission_alone() {
    let mut app = staff();
    with_clubs(&mut app);
    with_vanity(&mut app);
    assert_eq!(
        names(app.invite_servers("3")),
        ["Club", "Vanity", "Premier"]
    );
    let invite = |app: &mut Application, server: &str| {
        app.dispatch(Action::InviteToServer {
            user: "3".into(),
            server: server.into(),
        })
    };
    assert!(matches!(
        invite(&mut app, "discord:70").as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::SendInviteLink { user, server, code }))]
            if user == "3" && server == "discord:70" && code == "vanity"
    ));
    assert!(
        matches!(
            invite(&mut app, "discord:80").as_slice(),
            [Effect::Backend(Command::Discord(DiscordCommand::SendInvite { user, room }))]
                if user == "3" && room == "discord:80:81"
        ),
        "server permission keeps the single-use invite even with a vanity code"
    );
    assert!(
        invite(&mut app, "discord:90").is_empty(),
        "a vanity link still requires an eligible channel"
    );
    assert!(
        matches!(
            invite(&mut app, "discord:50").as_slice(),
            [Effect::Backend(Command::Discord(DiscordCommand::SendInvite { user, room }))]
                if user == "3" && room == "discord:50:54"
        ),
        "a server without a vanity URL still makes an invite"
    );
    assert!(
        invite(&mut app, "discord:60").is_empty(),
        "without the permission or a vanity URL"
    );
    assert!(
        app.invite_servers("1").is_empty(),
        "not to oneself, vanity or not"
    );
    app.apply(Event::InviteSent {
        user: "3".into(),
        room: "discord:70".into(),
        result: Err("Couldn't send the invite: no".into()),
    });
    assert_eq!(
        app.state.notice.as_deref(),
        Some("Couldn't send the invite: no")
    );
}

const LOUNGE: &str = "discord:10:12";

#[test]
fn the_compact_voice_menu_keeps_call_controls_and_permitted_moderation() {
    let app = staff();
    assert_eq!(
        app.voice_person_choices(LOUNGE, "4"),
        [
            Profile,
            Message,
            LocalMute,
            SoundboardMute,
            DisableVideo,
            Ignore,
            Block,
            MoveTo,
            ServerMute,
            ServerDeafen,
            Disconnect,
            Timeout,
            Kick,
            Ban,
            CopyId
        ]
    );
    // A right click in the call has all of the member menu, and its mutes.
    let whole = app.call_person_choices(LOUNGE, "4");
    let elsewhere = app.person_choices("4");
    assert!(elsewhere.iter().all(|choice| whole.contains(choice)));
    assert_eq!(whole.len(), elsewhere.len() + 3, "{whole:?}");
    // Her own, in the call on another client: no mute of her own here,
    // and no moderation, which the member menu has.
    assert_eq!(
        app.voice_person_choices(LOUNGE, "1"),
        [Profile, MoveTo, CopyId]
    );
    // Without the voice permissions, and for someone not in the call.
    let crew = server(&["20"]);
    let dave = crew.voice_person_choices(LOUNGE, "4");
    assert!(!dave.contains(&ServerMute) && !dave.contains(&Disconnect) && !dave.contains(&MoveTo));
    assert!(dave.contains(&LocalMute));
    assert!(!app.voice_person_choices(LOUNGE, "3").contains(&LocalMute));
    // Elsewhere than a server's channel, only the volume.
    assert!(
        app.voice_person_choices("!room:test", "@bob:test")
            .is_empty()
    );
}

#[test]
fn move_to_lists_the_other_voice_channels_one_may_move_them_to() {
    let app = staff();
    let names = |targets: Vec<(String, String)>| {
        targets
            .into_iter()
            .map(|(_, name)| name)
            .collect::<Vec<_>>()
    };
    // Vault is closed to Dave and to her alike, but Cara, a Lead, may join it.
    assert_eq!(names(app.move_targets(LOUNGE, "4")), ["Den"]);
    assert_eq!(names(app.move_targets(LOUNGE, "1")), ["Den"]);
    assert!(
        app.move_targets(LOUNGE, "3").is_empty(),
        "Cara isn't in voice"
    );
    assert!(
        server(&["20"]).move_targets(LOUNGE, "4").is_empty(),
        "no Move Members"
    );
}

#[test]
fn move_to_moves_someone_else_and_joins_for_this_account() {
    const DEN: &str = "discord:10:13";
    let mut app = staff();
    let moved = |action: Option<Action>, who: &str| {
        matches!(action, Some(Action::ChangeMember {
            place,
            user,
            change: MemberChange::Move(Some(to)),
        }) if place == LOUNGE && user == who && to == DEN)
    };
    let joined =
        |action: Option<Action>| matches!(action, Some(Action::RequestJoinVoice(to)) if to == DEN);
    // Dave is moved there; Alice, on another client, joins it from here.
    assert!(moved(app.move_to(LOUNGE, "4", DEN), "4"));
    assert!(joined(app.move_to(LOUNGE, "1", DEN)));
    // Only onto a channel Move to offers: not the one they're in, one
    // closed to them or a text channel, and not for someone who isn't in
    // voice.
    for to in [LOUNGE, "discord:10:14", GENERAL] {
        assert!(app.move_to(LOUNGE, "4", to).is_none(), "{to}");
    }
    assert!(
        app.move_to(LOUNGE, "3", DEN).is_none(),
        "Cara isn't in voice"
    );
    // Without Move Members, only herself.
    let crew = server(&["20"]);
    assert!(crew.move_to(LOUNGE, "4", DEN).is_none());
    assert!(joined(crew.move_to(LOUNGE, "1", DEN)));
    // Moving Dave sends what Move to sends.
    let action = app.move_to(LOUNGE, "4", DEN).unwrap();
    let sent = app.dispatch(action);
    assert!(matches!(
        sent.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::Member {
            server,
            user,
            change: MemberChange::Move(Some(to)),
        }))] if server == SERVER && user == "4" && to == DEN
    ));
}

#[test]
fn server_mute_deafen_move_and_disconnect_change_straight_from_the_menu() {
    let mut app = staff();
    let mut change = |user: &str, change: MemberChange| {
        let sent = app.dispatch(Action::ChangeMember {
            place: LOUNGE.into(),
            user: user.into(),
            change: change.clone(),
        });
        matches!(
            sent.as_slice(),
            [Effect::Backend(Command::Discord(DiscordCommand::Member { server, user: to, change: sent }))]
                if server == SERVER && to == user && *sent == change
        )
    };
    assert!(change("4", MemberChange::ServerMute(false)));
    assert!(change("4", MemberChange::ServerDeafen(true)));
    assert!(change(
        "4",
        MemberChange::Move(Some("discord:10:13".into()))
    ));
    assert!(change("4", MemberChange::Move(None)));
    assert!(
        !change("4", MemberChange::Move(Some("discord:10:14".into()))),
        "closed to him"
    );
    assert!(
        !change("1", MemberChange::Move(None)),
        "she leaves by herself"
    );
    assert!(
        !change("3", MemberChange::ServerMute(true)),
        "Cara isn't in voice"
    );
}

/// `app` after `change` to what Discord says of the server and the calls.
fn told(
    mut app: Application,
    change: impl FnOnce(&mut yapfast_discord::service::Snapshot),
) -> Application {
    let mut snapshot = (**app.discord.as_ref().unwrap()).clone();
    change(&mut snapshot);
    app.apply(Event::Discord(Arc::new(snapshot)));
    app
}

#[test]
fn a_stage_brings_people_up_to_speak_and_back_to_the_audience() {
    const LOUNGE: &str = "discord:10:12";
    let staged = |app: Application, dave: bool, alice: bool, invite: Option<&str>| {
        told(app, |snapshot| {
            let server = Arc::make_mut(&mut snapshot.servers[0].server);
            let lounge = server.voice_channels.iter_mut();
            lounge
                .filter(|channel| channel.id == "12")
                .for_each(|channel| channel.stage = true);
            let people = snapshot.voice.get_mut("12").unwrap();
            for person in people {
                person.speaking_blocked = match person.user_id.as_str() {
                    "4" => !dave,
                    _ => !alice,
                };
            }
            snapshot.stage_invite = invite.map(str::to_owned);
        })
    };
    let stage = |app: &Application, user: &str| -> Vec<MenuChoice> {
        let rows = [
            SpeakOnStage,
            RequestToSpeak,
            CancelRequestToSpeak,
            LeaveStage,
            InviteToSpeak,
            MoveToAudience,
        ];
        app.person_choices(user)
            .into_iter()
            .filter(|choice| rows.contains(choice))
            .collect()
    };
    // Nothing of it in a voice channel.
    assert!(stage(&staff(), "4").is_empty());
    let mut app = staged(staff(), false, true, None);
    assert_eq!(stage(&app, "4"), [InviteToSpeak]);
    assert_eq!(stage(&app, "1"), [LeaveStage]);
    // Nobody hears the audience, so there's nothing to mute.
    assert!(!app.person_choices("4").contains(&MenuChoice::ServerMute));
    let speak = |own, speak| MemberChange::Speak {
        room: LOUNGE.into(),
        own,
        speak,
    };
    let mut change = |user: &str, change| {
        app.dispatch(Action::ChangeMember {
            place: LOUNGE.into(),
            user: user.into(),
            change,
        })
        .len()
    };
    assert_eq!(change("4", speak(false, true)), 1);
    assert_eq!(change("4", speak(false, false)), 0, "in it already");
    assert_eq!(change("4", speak(true, true)), 0, "not this account");
    assert_eq!(change("1", speak(true, false)), 1);
    let app = staged(staff(), true, false, None);
    assert_eq!(stage(&app, "4"), [MoveToAudience]);
    assert_eq!(stage(&app, "1"), [SpeakOnStage], "a moderator");
    assert!(app.person_choices("4").contains(&MenuChoice::ServerMute));
    // Without Mute Members, only once invited, and only for oneself.
    let app = staged(server(&[]), false, false, None);
    assert!(stage(&app, "4").is_empty() && stage(&app, "1").is_empty());
    let app = staged(server(&[]), false, false, Some("12"));
    assert_eq!(stage(&app, "1"), [SpeakOnStage]);
    // With Request to Speak it asks, and takes that back.
    let listener = |request: Option<&str>| {
        let app = staged(
            member_server_owned(
                &["30"],
                "99",
                yapfast_discord::ready::permission::REQUEST_TO_SPEAK,
            ),
            false,
            false,
            None,
        );
        told(app, |snapshot| {
            snapshot.stage_request = request.map(str::to_owned);
        })
    };
    let mut ask = |app: &mut Application, ask| {
        app.dispatch(Action::ChangeMember {
            place: LOUNGE.into(),
            user: "1".into(),
            change: MemberChange::AskToSpeak {
                room: LOUNGE.into(),
                ask,
            },
        })
        .len()
    };
    let mut app = listener(None);
    assert_eq!(stage(&app, "1"), [RequestToSpeak]);
    assert!(stage(&app, "4").is_empty());
    assert_eq!(ask(&mut app, false), 0, "nothing to take back");
    assert_eq!(ask(&mut app, true), 1);
    let mut app = listener(Some("12"));
    assert_eq!(stage(&app, "1"), [CancelRequestToSpeak]);
    assert_eq!(ask(&mut app, true), 0, "asked already");
    assert_eq!(ask(&mut app, false), 1);
}

#[test]
fn a_member_is_let_past_verification_where_onboarding_was_ever_on() {
    let verify = |app: &Application, user: &str| -> Vec<MenuChoice> {
        app.person_choices(user)
            .into_iter()
            .filter(|choice| [Verify, Unverify].contains(choice))
            .collect()
    };
    let onboarding = |app| {
        told(app, |snapshot| {
            Arc::make_mut(&mut snapshot.servers[0].server).onboarding_ever = true;
        })
    };
    assert!(verify(&staff(), "4").is_empty());
    let mut app = onboarding(staff());
    assert_eq!(verify(&app, "4"), [Verify]);
    assert!(verify(&app, "1").is_empty(), "not oneself");
    assert!(verify(&app, "3").is_empty(), "above her");
    let mut change = |verified| {
        app.dispatch(Action::ChangeMember {
            place: GENERAL.into(),
            user: "4".into(),
            change: MemberChange::Verified(verified),
        })
        .len()
    };
    assert_eq!((change(true), change(false)), (1, 0));
    let app = told(app, |snapshot| {
        let mut names = yapfast_discord::message::Names::default();
        names.learn_member("10", &serde_json::json!({"user": {"id": "4"}, "flags": 6}));
        let names = Arc::new(std::sync::RwLock::new(names));
        snapshot.names = yapfast_discord::service::SharedNames::new(names);
    });
    assert_eq!(verify(&app, "4"), [Unverify]);
    assert!(verify(&onboarding(server(&[])), "4").is_empty());
}
