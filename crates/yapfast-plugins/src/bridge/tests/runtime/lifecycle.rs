use super::*;

#[test]
fn a_bridge_with_nothing_installed_costs_nothing() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = woken.clone();
    let mut bridge = bridge(
        directory.path(),
        Arc::new(move |_| {
            counted.fetch_add(1, Ordering::Relaxed);
        }),
    );
    assert!(!bridge.enabled());
    assert_eq!(bridge.off(), None);
    assert!(bridge.statuses().is_empty());
    assert_eq!(
        woken.load(Ordering::Relaxed),
        0,
        "opening the bridge tells the page nothing"
    );
    // An event nobody subscribed to is dropped without touching a plugin.
    bridge.observe(event(EventKind::MessageCreate, "hi"));
    let draft = Draft {
        room: "room-1".to_owned(),
        body: "hello".to_owned(),
        reply_to: None,
        attachments: Vec::new(),
        reply_ping: None,
        ..Default::default()
    };
    match bridge.pre_send(draft.clone()) {
        PreSend::Send(sent) => assert_eq!(sent, draft),
        PreSend::Held { .. } => panic!("nothing intercepts sends"),
    }
    bridge.start();
    assert!(bridge.off().is_none(), "no plugin asked for the helper");
    bridge.shutdown();
}

#[test]
fn timers_are_capped_and_short_ones_are_lengthened() {
    let mut session = session_stub().0;
    let plugin = id("com.example.timer");
    let answer = session.set_timer(
        &plugin,
        TimerRequest {
            interval_ms: 1,
            tag: "tick".to_owned(),
        },
        true,
    );
    let HostReturn::Ok(value) = answer else {
        panic!("a timer is registered");
    };
    assert_eq!(
        value,
        serde_json::json!({
            "tag":"tick", "interval_ms":limits::MIN_TIMER_INTERVAL_MS, "repeating":true
        })
    );
    for index in 0..(limits::MAX_TIMERS - 1) {
        session.set_timer(
            &plugin,
            TimerRequest {
                interval_ms: 1_000,
                tag: format!("t{index}"),
            },
            false,
        );
    }
    let refused = session.set_timer(
        &plugin,
        TimerRequest {
            interval_ms: 1_000,
            tag: "one-too-many".to_owned(),
        },
        false,
    );
    assert!(matches!(refused, HostReturn::Denied { .. }));
}

#[test]
fn activation_and_command_replies_each_clear_their_own_deadline() {
    let (_directory, plugin, shared, _notices) = setup(HOOK_MANIFEST);
    let (mut session, written, _inbound) = session_stub();

    let invocation = CommandInvocation {
        name: "ping".to_owned(),
        options: serde_json::Map::new(),
        room: None,
    };
    runtime().block_on(session.on_command(
        &shared,
        Request::Command {
            plugin: plugin.clone(),
            invocation,
        },
    ));
    let activate = next_frame(&written);
    let command = next_frame(&written);
    assert!(matches!(
        message(&activate),
        ToHelper::Activate { load: Some(_), .. }
    ));
    assert!(matches!(message(&command), ToHelper::Command { .. }));
    assert_eq!(session.pending.len(), 2);

    let reply = |id, report: FromHelper| {
        Frame::new(FrameKind::Reply, id, serde_json::to_vec(&report).unwrap())
    };
    let activated = reply(
        activate.id,
        FromHelper::Activated {
            plugin: plugin.clone(),
            state: None,
            memory_pages: 256,
        },
    );
    assert!(session.on_frame(&shared, activated).is_none());
    assert!(session.active.contains(&plugin));
    assert_eq!(session.pending.len(), 1);
    assert!(session.pending.contains_key(&command.id));

    let done = reply(
        command.id,
        FromHelper::CommandDone {
            plugin,
            outcome: CommandOutcome::Notice {
                text: "pong".into(),
            },
        },
    );
    assert!(session.on_frame(&shared, done).is_none());
    assert!(
        session.pending.is_empty(),
        "a completed request must not time out"
    );
}

#[test]
fn a_restarted_helper_only_receives_its_own_answers() {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(&[]));
    shared.gesture(&plugin);
    let (mut session, written, _inbound) = session_stub();
    session.call_base = Session::CALL_RANGE;
    let request = HostCall::new(
        call::method::DISCORD_OPEN_ROOM,
        RoomGet {
            room: "room-1".into(),
        },
    )
    .unwrap();
    runtime().block_on(async { session.on_call(&shared, 7, plugin.clone(), request) });
    let Notice::Call { call: current, .. } = notices.recv_timeout(Duration::from_secs(2)).unwrap()
    else {
        panic!("expected application call")
    };
    assert_ne!(current, 7);
    for call in [7, current] {
        runtime().block_on(session.on_command(
            &shared,
            Request::CallAnswer {
                plugin: plugin.clone(),
                call,
                answer: HostReturn::Unsupported,
            },
        ));
        if call == 7 {
            assert!(written.try_recv().is_err());
        }
    }
    assert_eq!(returned(&next_frame(&written)).0, 7);
}

#[test]
fn a_plugin_that_missed_a_deadline_is_started_again_but_not_for_ever() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST);
    let shared = shared(directory.path(), Arc::new(|_| {}));
    let (mut session, written, _frames) = session_stub();
    let slow = || yapfast_plugin_api::message::Fault {
        kind: yapfast_plugin_api::message::FaultKind::Deadline,
        reason: "a hook ran past its deadline".to_owned(),
    };
    for _ in 0..3 {
        session.on_fault(&shared, plugin.clone(), slow());
        assert!(matches!(
            message(&next_frame(&written)),
            ToHelper::Activate { .. }
        ));
        // It came up, and ran past its deadline later.
        session.pending.clear();
    }
    session.on_fault(&shared, plugin.clone(), slow());
    assert!(
        written.try_recv().is_err(),
        "a fourth fault leaves it down with its status showing"
    );
    // It was only slow, as anything is on a busy computer: what would wake it
    // may after a while.
    assert_eq!(session.activate(&shared, &plugin), Started::Refused);
    let down = shared
        .registry()
        .entry(&plugin)
        .and_then(|entry| entry.down);
    assert!(matches!(down, Some(Down::Until(end)) if end > Instant::now()));
    shared
        .registry_mut()
        .keep_down(&plugin, Down::Until(Instant::now()));
    assert!(matches!(
        session.activate(&shared, &plugin),
        Started::Asked(_)
    ));
}

/// The rows of a server's members each wake a plugin that marks them. One that
/// throws every time went down and up again for each row, with a line in the
/// log for each, and half a minute later another for every start whose failure
/// had been its answer.
#[test]
fn a_plugin_that_throws_every_time_stays_down_until_it_is_turned_on() {
    use yapfast_plugin_api::message::FaultKind;
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST);
    let shared = shared(directory.path(), Arc::new(|_| {}));
    let (mut session, written, _frames) = session_stub();
    // The helper throws the instance away, says so, and answers the start.
    let fails = |session: &mut Session, id: u64, kinds: &[FaultKind]| {
        for (at, kind) in kinds.iter().enumerate() {
            let fault = yapfast_plugin_api::message::Fault {
                kind: kind.clone(),
                reason: "it threw".to_owned(),
            };
            let plugin = plugin.clone();
            let (frame, id) = if at == 0 {
                (FrameKind::Report, 0)
            } else {
                (FrameKind::Reply, id)
            };
            let frame = Frame {
                kind: frame,
                id,
                payload: serde_json::to_vec(&FromHelper::Fault { plugin, fault }).expect("a fault"),
            };
            assert!(session.on_frame(&shared, frame).is_none());
        }
    };
    let mut starts = 0;
    for _ in 0..100 {
        let Started::Asked(id) = session.activate(&shared, &plugin) else {
            continue;
        };
        // Every row that comes while it starts waits for that start.
        assert_eq!(session.activate(&shared, &plugin), Started::Asked(id));
        starts += written
            .try_iter()
            .filter(|frame| matches!(message(frame), ToHelper::Activate { .. }))
            .count();
        fails(
            &mut session,
            id,
            &[FaultKind::Trap, FaultKind::ActivateFailed],
        );
    }
    assert_eq!(starts, 1 + RESTARTS);
    assert!(session.pending.is_empty(), "each start was answered");
    let status = |shared: &Shared| {
        shared
            .registry()
            .entry(&plugin)
            .map(|entry| entry.status.clone())
    };
    assert!(matches!(
        status(&shared),
        Some(PluginStatus::Suspended { reason }) if reason == "it threw"
    ));
    // Restart turns it off and on, which gives it its tries again.
    let store = shared.store();
    for on in [false, true] {
        shared
            .registry_mut()
            .set_enabled(&plugin, on, &store)
            .expect("it turns off and on");
    }
    drop(store);
    session.deactivate(&plugin);
    assert!(session.recent_restarts(&plugin).is_empty());
    assert!(matches!(
        session.activate(&shared, &plugin),
        Started::Asked(_)
    ));
}

/// The start a fault answers is done: its deadline used to fault the plugin
/// once more half a minute later, and take away what it drew, up or not.
#[test]
fn a_fault_answers_the_start_it_was_for() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST);
    let shared = shared(directory.path(), Arc::new(|_| {}));
    let (mut session, _written, _frames) = session_stub();
    let Started::Asked(id) = session.activate(&shared, &plugin) else {
        panic!("it starts");
    };
    let refused = FromHelper::Fault {
        plugin: plugin.clone(),
        fault: yapfast_plugin_api::message::Fault {
            kind: yapfast_plugin_api::message::FaultKind::ActivateFailed,
            reason: "the helper's memory is taken".to_owned(),
        },
    };
    let frame = Frame {
        kind: FrameKind::Reply,
        id,
        payload: serde_json::to_vec(&refused).expect("a fault"),
    };
    assert!(session.on_frame(&shared, frame).is_none());
    assert!(session.pending.is_empty());
    assert!(
        matches!(session.activate(&shared, &plugin), Started::Asked(next) if next != id),
        "the next trigger tries again"
    );
}

#[test]
fn a_plugin_the_helper_suspended_is_not_started_again() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST);
    let shared = shared(directory.path(), Arc::new(|_| {}));
    let (mut session, written, _frames) = session_stub();
    shared.registry_mut().set_status(
        &plugin,
        PluginStatus::Suspended {
            reason: "it threw".to_owned(),
        },
    );
    session.on_fault(
        &shared,
        plugin.clone(),
        yapfast_plugin_api::message::Fault {
            kind: yapfast_plugin_api::message::FaultKind::Trap,
            reason: "it threw".to_owned(),
        },
    );
    assert!(written.try_recv().is_err());
    assert!(matches!(
        shared.registry().entry(&plugin).map(|entry| &entry.status),
        Some(PluginStatus::Suspended { .. })
    ));
}

#[test]
fn a_run_of_redecorate_calls_reaches_the_application_twice() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST);
    let (told, notices) = std::sync::mpsc::channel();
    let shared = shared(
        directory.path(),
        Arc::new(move |notice| {
            let _ = told.send(notice);
        }),
    );
    let (mut session, _written, _frames) = session_stub();
    for _ in 0..64 {
        session.redraw(&shared, &plugin, true);
    }
    assert_eq!(notices.try_iter().count(), 1);
    assert!(session.next_deadline(&shared).is_some());
    std::thread::sleep(REDECORATE_GAP);
    session.on_tick(&shared);
    session.on_tick(&shared);
    assert_eq!(notices.try_iter().count(), 1);
}
