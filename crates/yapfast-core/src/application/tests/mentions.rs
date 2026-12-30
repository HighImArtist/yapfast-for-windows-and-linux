//! Mentions: who and what they name, and what a click on one shows.

use super::*;

#[test]
fn clicked_mentions_show_people_and_roles() {
    use crate::mention::{Mentioned, Target};
    let mut app = connected();
    app.apply(Event::Timeline {
        room: "dm".into(),
        messages: timeline(vec![ChatMessage {
            body: "@Riley ask @Mods".into(),
            mentions: vec![
                Mentioned {
                    text: "@Riley".into(),
                    target: Target::User("@riley:test".into()),
                    color: None,
                    at: vec![0],
                },
                Mentioned {
                    text: "@Mods".into(),
                    target: Target::Role("30".into()),
                    color: Some(0x3498db),
                    at: vec![11],
                },
            ],
            ..message("e:$bob", false)
        }]),
    });
    // Riley isn't listed, but the mention names them.
    app.dispatch(Action::ShowProfile {
        user: "@riley:test".into(),
        large: false,
    });
    let view = app.state.profile.as_ref().expect("a card");
    assert_eq!(view.profile.name, "Riley");
    assert_eq!(view.profile.handle, "@riley:test");
    app.dispatch(Action::CloseProfile);

    // A role shows by the name the message gives it; Matrix asks no backend.
    assert!(app.dispatch(Action::ShowRole("30".into())).is_empty());
    let role = app.state.role.clone().expect("a role card");
    assert_eq!((role.name.as_str(), role.members), ("Mods", None));
    app.apply(Event::RoleMembers {
        room: "dm".into(),
        role: "30".into(),
        name: "Mods".into(),
        color: Some(0x3498db),
        members: vec![member("@sam:test", "Sam")],
    });
    assert_eq!(
        app.state
            .role
            .as_ref()
            .unwrap()
            .members
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    // Someone on the role's list opens over it.
    app.dispatch(Action::ShowProfile {
        user: "@sam:test".into(),
        large: false,
    });
    assert_eq!(app.state.profile.as_ref().unwrap().profile.name, "Sam");
    assert!(app.state.role.is_some());
    app.dispatch(Action::CloseRole);
    assert!(app.state.role.is_none());
}

#[test]
fn matrix_mentions_link_to_the_person() {
    let mut app = connected();
    app.apply(Event::Members {
        room: "dm".into(),
        members: Ok(vec![member("@sam:test", "Sam")]),
    });
    // Matrix lists every member, so nothing is searched for.
    assert!(
        app.dispatch(Action::MentionQuery(Some(('@', "s".into()))))
            .is_empty()
    );
    let names: Vec<_> = app
        .state
        .mention_suggestions()
        .into_iter()
        .map(|candidate| candidate.name)
        .collect();
    assert_eq!(names, ["Sam"]);
    app.dispatch(Action::SetDraft("@Sam are you in?".into()));
    let Command::Send { body, .. } = send_command(app.dispatch(Action::Send)) else {
        unreachable!()
    };
    assert_eq!(body, "[Sam](https://matrix.to/#/@sam:test) are you in?");
    assert_eq!(app.state.mention_query, None);
    app.apply(Event::SendResult {
        room: "dm".into(),
        body,
        result: Ok(()),
    });
    assert_eq!(app.state.draft(), "", "the sent draft is cleared");
}

#[test]
#[cfg(feature = "discord")]
fn local_substrings_leave_room_for_server_prefixes() {
    let mut app = connected();
    let room = "discord:10:21".to_owned();
    app.state.selected = Some(room.clone());
    app.apply(Event::Members {
        room: room.clone(),
        members: Ok((0..MENTION_SUGGESTIONS)
            .map(|i| member(&i.to_string(), &format!("Rainbow{i}")))
            .collect()),
    });
    assert!(matches!(
        app.dispatch(Action::MentionQuery(Some(('@', "bo".into()))))
            .as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::SearchMembers { .. }
        ))]
    ));
    assert_eq!(app.state.mention_suggestions().len(), MENTION_SUGGESTIONS);
    app.apply(Event::MemberMatches {
        room,
        query: "bo".into(),
        members: vec![member("99", "Bob")],
        all: true,
    });
    assert_eq!(app.state.mention_suggestions()[0].name, "Bob");
    assert!(
        app.dispatch(Action::MentionQuery(Some(('@', "rain".into()))))
            .is_empty()
    );
}

#[test]
#[cfg(feature = "discord")]
fn every_role_that_fits_is_suggested_and_those_it_starts_come_early() {
    let mut app = connected();
    let room = "discord:10:21".to_owned();
    app.state.selected = Some(room.clone());
    let people = (0..12).map(|n| member(&format!("{n}"), &format!("Test person {n}")));
    app.apply(Event::Members {
        room: room.clone(),
        members: Ok(people.collect()),
    });
    let role = |name: &str| MentionGroup {
        name: name.into(),
        mention: format!("<@&{name}>"),
        color: None,
        channel: false,
        voice: false,
    };
    let mut groups: Vec<_> = (0..200).map(|n| role(&format!("Team {n}"))).collect();
    groups.extend(["Beta test", "🧪 Testers", "「Test」Crew", "C# devs"].map(role));
    app.apply(Event::MentionGroups { room, groups });
    let mut found = |query: &str| -> Vec<String> {
        app.dispatch(Action::MentionQuery(Some(('@', query.into()))));
        let found = app.state.mention_suggestions();
        found.into_iter().map(|found| found.name).collect()
    };
    let test = found("test");
    assert!(test[..3].iter().all(|name| name.starts_with("Test person")));
    let mut opening = test[3..5].to_vec();
    opening.sort();
    assert_eq!(opening, ["「Test」Crew", "🧪 Testers"], "past a symbol");
    assert_eq!(test.last().map(String::as_str), Some("Beta test"));
    assert_eq!(test.len(), 8 + 3, "people stay a few");
    // All of them, however many, and with nothing typed too.
    assert_eq!(found("team").len(), 200);
    assert_eq!(found("").len(), 8 + 204);
    // Names with a space, a sigil or an emoji.
    assert_eq!(found("beta te"), ["Beta test"]);
    assert_eq!(found("c# d"), ["C# devs"]);
    assert_eq!(found("🧪"), ["🧪 Testers"]);
}

#[test]
#[cfg(feature = "discord")]
fn discord_mentions_search_the_server_and_name_roles() {
    use yapfast_discord::{
        ready::{Channel, Emoji, Server},
        service::{Account, Snapshot, Status},
    };
    let mut app = connected();
    let emoji = |id: &str, name: &str, animated| Emoji {
        id: id.into(),
        name: name.into(),
        animated,
        available: true,
    };
    app.apply(discord_event(Snapshot {
        status: Status::Online,
        user_id: Some("1".into()),
        // Nitro, for the animated emoji.
        account: Some(Account {
            username: String::new(),
            name: "Alice".into(),
            avatar: String::new(),
            decoration: None,
            nameplate: None,
            premium_type: 2,
            mfa_enabled: false,
            has_email: true,
            nsfw_allowed: false,
            nsfw_commands_in_dms: false,
            searches_all_dms: false,
        }),
        servers: vec![MarkedServer::from(Server {
            id: "10".into(),
            name: "Test".into(),
            text_channels: vec![Channel {
                id: "21".into(),
                name: "general".into(),
                ..Default::default()
            }],
            emojis: vec![emoji("5", "talk", false), emoji("6", "party", true)].into(),
            ..Default::default()
        })],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    let room = "discord:10:21".to_owned();
    app.apply(Event::Timeline {
        room: room.clone(),
        messages: timeline(vec![]),
    });
    app.apply(Event::Members {
        room: room.clone(),
        members: Ok(vec![
            ChatMember {
                bot: false,
                username: Some("bob".into()),
                ..member("2", "Bob")
            },
            member("1", "Alice"),
        ]),
    });
    app.apply(Event::MentionGroups {
        room: room.clone(),
        groups: vec![
            MentionGroup {
                name: "Mods".into(),
                mention: "<@&30>".into(),
                color: Some(0x3498db),
                channel: false,
                voice: false,
            },
            MentionGroup {
                name: "general".into(),
                mention: "<#11>".into(),
                color: None,
                channel: true,
                voice: false,
            },
        ],
    });
    // People with their usernames, this account too, then roles; not
    // channels, which `#` mentions.
    app.dispatch(Action::MentionQuery(Some(('@', String::new()))));
    let suggested: Vec<_> = app
        .state
        .mention_suggestions()
        .into_iter()
        .map(|candidate| (candidate.name, candidate.username, candidate.group))
        .collect();
    assert_eq!(
        suggested,
        [
            ("Bob".into(), Some("bob".into()), false),
            ("Alice".into(), None, false),
            ("Mods".into(), None, true)
        ]
    );
    // Few listed members match, so the server is searched, once per name.
    assert!(matches!(
        app.dispatch(Action::MentionQuery(Some(('@', "Bo".into())))).as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::SearchMembers { query, .. }))] if query == "Bo"
    ));
    assert!(
        app.dispatch(Action::MentionQuery(Some(('@', "bo".into()))))
            .is_empty()
    );
    app.apply(Event::MemberMatches {
        room: room.clone(),
        query: "bo".into(),
        members: vec![member("2", "Bob"), member("9", "Bobby")],
        all: true,
    });
    let names: Vec<_> = app
        .state
        .mention_suggestions()
        .into_iter()
        .map(|candidate| candidate.name)
        .collect();
    assert_eq!(names, ["Bob", "Bobby"]);
    // `#` suggests the server's channels alone, without a search.
    assert!(
        app.dispatch(Action::MentionQuery(Some(('#', "ge".into()))))
            .is_empty()
    );
    let channels: Vec<_> = app
        .state
        .mention_suggestions()
        .into_iter()
        .map(|candidate| (candidate.name, candidate.channel))
        .collect();
    assert_eq!(channels, [("general".into(), true)]);
    // Custom emoji from the picker go out in Discord's form.
    app.dispatch(Action::SetDraft(
        "@Bobby and @mods, look in #general :talk: :party:".into(),
    ));
    let Command::Send { body, options, .. } = send_command(app.dispatch(Action::Send)) else {
        unreachable!()
    };
    assert_eq!(options.split_delay, None);
    assert_eq!(body, "<@9> and <@&30>, look in <#11> <:talk:5> <a:party:6>");
    app.apply(Event::SendResult {
        room,
        body,
        result: Ok(()),
    });
    // `@silent` sends a message that notifies nobody, and links lose their
    // tracking.
    app.dispatch(Action::StripTracking(true));
    app.dispatch(Action::SplitLongMessages(true));
    app.dispatch(Action::SetDraft(
        "@silent see https://a.example/p?utm_source=x&id=2".into(),
    ));
    let Command::Send { body, options, .. } = send_command(app.dispatch(Action::Send)) else {
        unreachable!()
    };
    assert_eq!(body, "see https://a.example/p?id=2");
    assert!(options.silent && !options.quiet_reply);
    assert_eq!(options.split_delay, Some(std::time::Duration::ZERO));
    // Another conversation starts afresh.
    app.dispatch(Action::Navigate(Navigation::DirectMessages));
    app.dispatch(Action::SelectRoom("dm".into()));
    assert!(app.state.mention_groups.is_empty() && app.state.found_members.is_empty());
}

#[cfg(feature = "discord")]
const GENERAL: &str = "discord:10:21";

/// Someone typing `@word` in a big server's channel, and the name Discord is
/// asked for then, if it is.
#[cfg(feature = "discord")]
fn asked(app: &mut Application, word: &str) -> Option<String> {
    match app
        .dispatch(Action::MentionQuery(Some(('@', word.into()))))
        .as_slice()
    {
        [] => None,
        [Effect::Backend(Command::Discord(DiscordCommand::SearchMembers { query, .. }))] => {
            Some(query.clone())
        }
        _ => panic!("more than a search"),
    }
}

#[cfg(feature = "discord")]
fn found(app: &mut Application, query: &str, members: Vec<ChatMember>, all: bool) {
    app.apply(Event::MemberMatches {
        room: GENERAL.into(),
        query: query.into(),
        members,
        all,
    });
}

#[test]
#[cfg(feature = "discord")]
fn a_search_without_an_answer_is_asked_again() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    assert_eq!(asked(&mut app, "g").as_deref(), Some("g"));
    assert!(app.state.finding_members);
    assert_eq!(asked(&mut app, "g"), None, "it's on its way");
    // Typed over before it went, so it never got an answer.
    assert_eq!(asked(&mut app, "gr").as_deref(), Some("gr"));
    assert_eq!(asked(&mut app, "g").as_deref(), Some("g"));
    app.apply(Event::MemberMatchesFailed {
        room: GENERAL.into(),
        query: "g".into(),
    });
    assert!(!app.state.finding_members);
    assert_eq!(asked(&mut app, "g").as_deref(), Some("g"), "Discord failed");
    // Ten at most come at once, so a longer name may find others.
    found(&mut app, "g", vec![member("5", "Gerda")], false);
    assert!(!app.state.finding_members);
    assert_eq!(asked(&mut app, "g"), None);
    assert_eq!(asked(&mut app, "gr").as_deref(), Some("gr"));
    // Everyone of a name came, so a longer one finds nobody else.
    found(&mut app, "gr", vec![member("6", "Gravity")], true);
    assert_eq!(asked(&mut app, "gra"), None);
    assert!(!app.state.finding_members);
    assert_eq!(app.state.mention_suggestions()[0].name, "Gravity");
}

#[test]
#[cfg(feature = "discord")]
fn a_name_with_spaces_can_be_typed_to_its_end() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    assert!(!app.mention_goes_on("Gravity - "), "nobody is called so");
    asked(&mut app, "gravity");
    let gravity = member("5", "Gravity - Reprisal Pink");
    found(&mut app, "gravity", vec![gravity], true);
    assert!(app.mention_goes_on("gravity "));
    assert!(app.mention_goes_on("Gravity - Reprisal P"));
    assert!(!app.mention_goes_on("Gravity is down"));
    // Ten Bobs came, and there may be more: one search more tells.
    asked(&mut app, "bob");
    found(&mut app, "bob", vec![member("6", "Bob")], false);
    assert!(!app.mention_goes_on("bob "));
    assert!(app.mention_goes_on("bob h"));
    assert_eq!(asked(&mut app, "bob h").as_deref(), Some("bob h"));
    found(&mut app, "bob h", vec![], true);
    assert!(!app.mention_goes_on("bob he"));
    // Chosen, it's done, though others' names go on from it.
    found(
        &mut app,
        "ann",
        vec![member("7", "Ann"), member("8", "Ann Lee")],
        true,
    );
    assert!(app.mention_goes_on("Ann "));
    pick(&mut app, "ann", "<@7>");
    assert!(!app.mention_goes_on("Ann "));
}

/// Typing goes on past a space faster than Discord answers.
#[test]
#[cfg(feature = "discord")]
fn a_name_typed_past_its_space_waits_for_the_answer() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    asked(&mut app, "sam");
    assert!(app.mention_goes_on("Sam "));
    assert_eq!(asked(&mut app, "Sam "), None, "it's on its way");
    assert!(app.mention_goes_on("Sam r"));
    assert_eq!(asked(&mut app, "Sam r").as_deref(), Some("Sam r"));
    assert!(app.state.finding_members);
    // The first answer shows them already.
    found(&mut app, "sam", vec![member("5", "Sam Rivers")], true);
    assert_eq!(app.state.mention_suggestions()[0].name, "Sam Rivers");
    // Nobody is called so: the words are only words.
    asked(&mut app, "hal");
    assert!(app.mention_goes_on("hal is"));
    asked(&mut app, "hal is");
    found(&mut app, "hal", vec![], true);
    found(&mut app, "hal is", vec![], true);
    assert!(!app.state.finding_members);
    assert!(app.state.mention_suggestions().is_empty());
    assert!(!app.mention_goes_on("hal is here"));
}

/// Chooses the suggestion for `word` that mentions `whom`; what the composer
/// then writes for it.
#[cfg(feature = "discord")]
fn pick(app: &mut Application, word: &str, whom: &str) -> String {
    app.dispatch(Action::MentionQuery(Some(('@', word.into()))));
    let candidate = app
        .state
        .mention_suggestions()
        .into_iter()
        .find(|candidate| candidate.mention == whom)
        .unwrap();
    let written = app.state.mention_text(&candidate);
    app.dispatch(Action::PickMention {
        room: app.state.selected.clone().unwrap(),
        candidate,
    });
    app.dispatch(Action::MentionQuery(None));
    written
}

#[test]
#[cfg(feature = "discord")]
fn someone_chosen_stays_mentioned_in_another_channel_and_back() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    asked(&mut app, "grav");
    let gravity = member("5", "Gravity - Reprisal Pink");
    found(&mut app, "grav", vec![gravity], true);
    assert_eq!(pick(&mut app, "grav", "<@5>"), "Gravity - Reprisal Pink");
    let text = "@Gravity - Reprisal Pink come here";
    let body = |app: &Application, room: &str| app.outgoing_body(room, text, vec![]);
    assert_eq!(body(&app, GENERAL), "<@5> come here");
    // Another channel lets go of whom the search found.
    app.dispatch(Action::SelectRoom("dm".into()));
    app.state.found_members.clear();
    assert_eq!(body(&app, GENERAL), "<@5> come here");
    assert_eq!(body(&app, "discord:10:22"), "<@5> come here", "same server");
    assert_eq!(body(&app, "discord:11:22"), text, "another server");
}

#[test]
#[cfg(feature = "discord")]
fn of_two_people_with_one_name_the_chosen_one_is_mentioned() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    let sam = |id: &str, username: &str| ChatMember {
        username: Some(username.into()),
        ..member(id, "Sam")
    };
    asked(&mut app, "sam");
    found(
        &mut app,
        "sam",
        vec![sam("5", "sam.one"), sam("6", "sam_two")],
        true,
    );
    let second = pick(&mut app, "sam", "<@6>");
    let first = pick(&mut app, "sam", "<@5>");
    assert_eq!((second.as_str(), first.as_str()), ("sam_two", "sam.one"));
    assert_eq!(
        app.outgoing_body(GENERAL, "@sam_two and @sam.one", vec![]),
        "<@6> and <@5>"
    );
}

#[test]
#[cfg(feature = "discord")]
fn a_name_that_went_to_someone_else_means_them() {
    let mut app = connected();
    app.state.selected = Some(GENERAL.into());
    asked(&mut app, "sam");
    found(&mut app, "sam", vec![member("5", "Sam")], true);
    assert_eq!(pick(&mut app, "sam", "<@5>"), "Sam");
    let body = |app: &Application| app.outgoing_body(GENERAL, "@Sam", vec![]);
    // The one chosen is called otherwise now, and nobody else is Sam.
    app.state.found_members = vec![member("5", "Riley")];
    assert_eq!(body(&app), "<@5>");
    app.state.found_members.push(member("6", "Sam"));
    assert_eq!(body(&app), "<@6>");
    // Two are called Sam: the one chosen.
    app.state.found_members[0].name = "Sam".into();
    app.state.found_members.reverse();
    assert_eq!(body(&app), "<@5>");
}
