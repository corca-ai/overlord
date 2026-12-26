use super::*;
use crate::push_transition::transition_notification;

fn snap(state: &str, pending: u64, bell: u64, preview: &str) -> PaneSnapshot {
    PaneSnapshot {
        agent: "claude".into(),
        cwd: "/tmp/overlord".into(),
        state: state.into(),
        pending,
        bell,
        is_shell: false,
        proj: "overlord".into(),
        preview: preview.into(),
        state_at: None,
        session: None,
        turn_at: None,
        unseen: true,
    }
}

fn shell_snap(bell: u64) -> PaneSnapshot {
    PaneSnapshot {
        agent: "shell".into(),
        cwd: "/tmp/overlord".into(),
        state: "running".into(),
        pending: 0,
        bell,
        is_shell: true,
        proj: "overlord".into(),
        preview: String::new(),
        state_at: None,
        session: None,
        turn_at: None,
        unseen: true,
    }
}

#[test]
fn active_state_and_transition_notifications() {
    assert!(is_active_state("working"));
    assert!(!is_active_state("idle"));
    assert!(!is_active_state("needs_you"));

    assert_eq!(
        transition_notification("mac", &snap("working", 0, 0, ""), &snap("needs_you", 0, 0, "")),
        Some((
            "needs_you",
            "mac · overlord needs you".into(),
            "Waiting for your response".into()
        ))
    );
    assert_eq!(
        transition_notification("mac", &snap("working", 0, 0, ""), &snap("working", 1, 0, "Approve?")),
        Some(("needs_you", "mac · overlord needs you".into(), "Approve?".into()))
    );
    assert_eq!(
        transition_notification("mac", &snap("working", 0, 0, ""), &snap("idle", 0, 0, "")),
        Some(("idle", "mac · overlord finished".into(), "Task completed".into()))
    );
    assert_eq!(
        transition_notification("mac", &snap("idle", 0, 0, ""), &snap("idle", 0, 0, "")),
        None
    );
    assert_eq!(
        transition_notification("mac", &snap("needs_you", 1, 0, ""), &snap("needs_you", 1, 0, "")),
        None
    );
}

#[test]
fn error_transition_notifies() {
    assert_eq!(
        transition_notification("mac", &snap("working", 0, 0, ""), &snap("error", 0, 0, "API 500")),
        Some(("error", "mac · overlord error".into(), "API 500".into()))
    );
    assert_eq!(
        transition_notification("mac", &snap("error", 0, 0, "API 500"), &snap("error", 0, 0, "API 500")),
        None
    );
}

#[test]
fn dedup_prevents_double_push_when_bell_precedes_idle() {
    let mut dedup = PushDedup::default();
    let t0 = Instant::now();
    let work0 = snap("working", 0, 0, "");
    let work_belled = snap("working", 0, 1, "");
    let idle_belled = snap("idle", 0, 1, "All done");

    // Bell arrives first while log still shows working -> 1 push.
    assert!(dedup.check("mac|%1", &work0, &work_belled, t0).is_some());
    // Log catches up 4s later (working -> idle) -> suppressed (no duplicate!).
    assert!(
        dedup
            .check("mac|%1", &work_belled, &idle_belled, t0 + Duration::from_secs(4))
            .is_none()
    );
}

#[test]
fn dedup_prevents_double_push_when_idle_precedes_bell() {
    let mut dedup = PushDedup::default();
    let t0 = Instant::now();
    let work0 = snap("working", 0, 0, "");
    let idle0 = snap("idle", 0, 0, "All done");
    let idle1 = snap("idle", 0, 1, "All done");

    // Log transitions working -> idle first -> 1 push.
    assert!(dedup.check("mac|%1", &work0, &idle0, t0).is_some());
    // Bell arrives 4s later -> suppressed (no duplicate!).
    assert!(
        dedup
            .check("mac|%1", &idle0, &idle1, t0 + Duration::from_secs(4))
            .is_none()
    );
}

#[test]
fn dedup_prevents_double_push_for_needs_you_and_bell_and_resets_next_turn() {
    let mut dedup = PushDedup::default();
    let t0 = Instant::now();
    let work0 = snap("working", 0, 0, "");
    let need0 = snap("needs_you", 1, 0, "Approve?");
    let need1 = snap("needs_you", 1, 1, "Approve?");
    let work1 = snap("working", 0, 1, "");
    let idle2 = snap("idle", 0, 2, "Done turn 2");

    // Turn 1: needs_you pushes once; trailing bell is suppressed.
    assert!(dedup.check("mac|%1", &work0, &need0, t0).is_some());
    assert!(
        dedup
            .check("mac|%1", &need0, &need1, t0 + Duration::from_secs(2))
            .is_none()
    );
    // User approves -> pane resumes working (even if client was active, reset_if_resumed clears dedup).
    dedup.reset_if_resumed("mac|%1", &need1, &work1);
    // Turn 2 finishes 5s later with both idle + bell in same poll -> exactly 1 push.
    assert_eq!(
        dedup.check("mac|%1", &work1, &idle2, t0 + Duration::from_secs(7)),
        Some(("idle", "mac · overlord finished".into(), "Done turn 2".into()))
    );
}

#[test]
fn shell_bell_pushes_once_with_cooldown() {
    let mut dedup = PushDedup::default();
    let t0 = Instant::now();
    let b0 = shell_snap(0);
    let b1 = shell_snap(1);
    let b2 = shell_snap(2);
    let b3 = shell_snap(3);

    assert_eq!(
        dedup.check("mac|%9", &b0, &b1, t0),
        Some(("bell", "mac · overlord finished".into(), "Terminal bell".into()))
    );
    // Rapid second bell within 30s cooldown is suppressed.
    assert!(dedup.check("mac|%9", &b1, &b2, t0 + Duration::from_secs(5)).is_none());
    // Later bell after cooldown notifies again.
    assert!(dedup.check("mac|%9", &b2, &b3, t0 + Duration::from_secs(35)).is_some());
}

#[test]
fn dedup_allows_needs_you_after_bell_and_fast_turns_after_cooldown() {
    let mut dedup = PushDedup::default();
    let t0 = Instant::now();
    let work0 = snap("working", 0, 0, "");
    let work_bell = snap("working", 0, 1, "");
    let need = snap("needs_you", 1, 1, "Approve?");
    let idle1 = snap("idle", 0, 1, "Turn 1");
    let idle2 = snap("idle", 0, 2, "Fast turn 2");

    // Mid-turn bell pushes once, but never suppresses a real needs_you transition.
    assert!(dedup.check("mac|%1", &work0, &work_bell, t0).is_some());
    assert_eq!(
        dedup.check("mac|%1", &work_bell, &need, t0 + Duration::from_secs(2)),
        Some(("needs_you", "mac · overlord needs you".into(), "Approve?".into()))
    );
    // Fast turn (<12s) completing with a bell after cooldown notifies cleanly.
    assert!(
        dedup
            .check("mac|%1", &need, &idle1, t0 + Duration::from_secs(5))
            .is_none()
    );
    assert!(
        dedup
            .check("mac|%1", &idle1, &idle2, t0 + Duration::from_secs(60))
            .is_some()
    );
    // Switching shell -> agent with inherited bell must not trigger a phantom bell push.
    assert!(transition_notification("mac", &shell_snap(0), &snap("running", 0, 1, "")).is_none());
}

#[test]
fn silent_task_completion_is_seen_after_long_idle() {
    let mut previous = snap("idle", 0, 0, "");
    let mut seconds = 0;
    let mut notifications = Vec::new();
    while seconds < 168 {
        seconds += poll_delay(is_active_state(&previous.state)).as_secs();
        let state = if (121..151).contains(&seconds) {
            "working"
        } else {
            "idle"
        };
        let current = snap(state, 0, 0, "");
        if let Some(event) = transition_notification("mac", &previous, &current) {
            notifications.push((seconds, event.0));
        }
        previous = current;
    }
    assert_eq!(notifications, vec![(152, "idle")]);
    assert_eq!(poll_delay(false), Duration::from_secs(12));
    assert_eq!(poll_delay(true), Duration::from_secs(4));
}

/// Somebody was at a dashboard until `LEFT`; times are in ms.
const LEFT: u64 = 1_000_000;

fn item(state: &str, state_at: u64, unseen: bool) -> Value {
    json!({"pane": "%1", "agent": "claude", "state": state, "state_at": state_at, "cwd": "/tmp/overlord", "unseen": unseen})
}

/// A look at a host, `after` ms since the dashboard was left, and what it sends.
fn look(watcher: &mut WatcherState, after: u64, look: Look, item: Value) -> Vec<String> {
    let now = LEFT + after;
    let presence = (now, watcher.presence.active, watcher.presence.there);
    let [active, there] = [presence.1, presence.2].map(|ms| if ms == 0 { LEFT } else { ms });
    watcher.presence = Presence { now, active, there };
    let mut next = HashMap::new();
    watcher.observe_host("mac", &[item], look, &mut next);
    watcher.seen = next;
    watcher.seeded = true;
    watcher.outbox.drain(..).map(|m| m.title).collect()
}

const FINISHED: &str = "mac · overlord finished";
const NEEDS_YOU: &str = "mac · overlord needs you";

#[test]
fn what_happens_just_after_leaving_is_told_once_the_quiet_time_is_over() {
    for (state, title) in [("needs_you", NEEDS_YOU), ("idle", FINISHED)] {
        let mut w = WatcherState::default();
        assert!(look(&mut w, 0, Look::Regular, item("working", 0, false)).is_empty());
        for after in [4_000, 8_000] {
            let stopped = item(state, LEFT + 3_000, true);
            assert!(look(&mut w, after, Look::Regular, stopped).is_empty());
            assert!(w.expecting(), "looked at again soon");
        }
        let stopped = || item(state, LEFT + 3_000, true);
        assert_eq!(look(&mut w, 12_000, Look::Regular, stopped()), [title]);
        assert!(look(&mut w, 16_000, Look::Regular, stopped()).is_empty(), "only once");
    }
}

#[test]
fn what_was_seen_answered_or_happened_before_leaving_is_not_told() {
    let (early, at) = (LEFT - 2_000, LEFT + 3_000);
    // When it asked, when somebody was last there, and how the pane is once it is quiet.
    let cases = [
        ("happened before", early, LEFT, item("needs_you", early, true)),
        ("seen", at, LEFT, item("needs_you", at, false)),
        ("answered", at, LEFT, item("working", LEFT + 9_000, false)),
        ("came back", at, at + 1, item("needs_you", at, true)),
    ];
    for (why, asked, there, later) in cases {
        let mut w = WatcherState::default();
        look(&mut w, 0, Look::Regular, item("working", 0, false));
        w.looked.insert("mac".into(), LEFT - 4_000);
        assert!(look(&mut w, 4_000, Look::Regular, item("needs_you", asked, true)).is_empty());
        w.presence.there = there;
        assert!(look(&mut w, 12_000, Look::Regular, later).is_empty(), "{why}");
        assert!(w.held.is_empty(), "{why}");
    }
}

#[test]
fn a_dashboard_that_only_seems_open_delays_a_push() {
    let mut w = WatcherState::default();
    look(&mut w, 0, Look::Regular, item("working", 0, false));
    let stopped = || item("needs_you", LEFT + 3_000, true);
    for after in (4_000..45_000).step_by(4_000) {
        w.presence.active = LEFT + after;
        assert!(look(&mut w, after, Look::Regular, stopped()).is_empty());
    }
    assert_eq!(look(&mut w, 60_000, Look::Regular, stopped()), [NEEDS_YOU]);
}

#[test]
fn a_bell_nobody_was_told_of_does_not_silence_the_end_of_the_turn() {
    let mut w = WatcherState::default();
    let belled = |state: &str| {
        let mut v = item(state, LEFT + 6_000, state == "idle");
        v["bell"] = json!(1);
        v
    };
    look(&mut w, 0, Look::Regular, item("working", 0, false));
    assert!(look(&mut w, 4_000, Look::Regular, belled("working")).is_empty());
    assert!(look(&mut w, 8_000, Look::Regular, belled("idle")).is_empty());
    assert_eq!(look(&mut w, 12_000, Look::Regular, belled("idle")), [FINISHED]);
}

#[test]
fn a_host_not_asked_for_a_while_tells_only_what_happened_after_leaving() {
    // Also when the whole turn went by unseen: idle before, idle now.
    for before in ["working", "idle"] {
        let mut w = WatcherState::default();
        look(&mut w, 0, Look::Regular, item(before, 1, false));
        let stopped = || item("idle", LEFT + 5_000, true);
        assert!(look(&mut w, 13_000, Look::AfterPause, stopped()).is_empty());
        assert_eq!(look(&mut w, 17_000, Look::Regular, stopped()), [FINISHED], "{before}");
    }
    let mut w = WatcherState::default();
    look(&mut w, 0, Look::Regular, item("working", 1, false));
    let stopped = || item("idle", LEFT - 5_000, true);
    assert!(look(&mut w, 13_000, Look::AfterPause, stopped()).is_empty());
    assert!(look(&mut w, 17_000, Look::Regular, stopped()).is_empty());
}

fn subscription(endpoint: &str) -> Subscription {
    let (_, public) = generate_p256().unwrap();
    Subscription {
        endpoint: endpoint.into(),
        p256dh: B64.encode(public),
        auth: B64.encode([7; 16]),
    }
}

#[test]
fn a_browser_subscribes_once_and_can_leave() {
    assert!(!has_subscriptions());
    subscribe(subscription("https://push.example/a")).unwrap();
    subscribe(subscription("https://push.example/a")).unwrap();
    subscribe(subscription("https://push.example/b")).unwrap();
    assert_eq!(load_subs().len(), 2, "kept for the next start");
    unsubscribe("https://push.example/a");
    unsubscribe("https://push.example/b");
    assert!(!has_subscriptions() && load_subs().is_empty());
    let mut short = subscription("https://push.example/c");
    short.auth = B64.encode([7; 3]);
    for wrong in [subscription("http://push.example/c"), short] {
        assert!(subscribe(wrong).is_err());
    }
    assert_eq!(
        public_key(),
        load_or_create_vapid().public_key,
        "the key outlives a restart"
    );
}

#[test]
fn only_a_browser_that_left_is_forgotten() {
    for name in ["here", "left", "broken", "offline"] {
        subscribe(subscription(&format!("https://push.example/{name}"))).unwrap();
    }
    let (_, subs) = load_push_targets().unwrap();
    let sent = deliver(&subs, true, |sub| match sub.endpoint.rsplit('/').next().unwrap() {
        "here" => Ok((201, String::new())),
        "left" => Ok((410, "gone".into())),
        "broken" => Ok((500, "later".into())),
        _ => Err("no route".into()),
    });
    let left: Vec<_> = load_subs().into_iter().map(|s| s.endpoint).collect();
    let kept = ["here", "broken", "offline"].map(|name| format!("https://push.example/{name}"));
    assert_eq!((sent, left), (1, kept.to_vec()));
}

#[test]
fn a_busy_push_service_is_asked_once_more() {
    subscribe(subscription("https://push.example/busy")).unwrap();
    let (_, subs) = load_push_targets().unwrap();
    let mut answers = vec![Ok((201, String::new())), Err("connection reset".into())];
    assert_eq!(deliver(&subs, true, |_| answers.pop().unwrap()), 1);
    let mut asked = 0;
    let refused = deliver(&subs, true, |_| {
        asked += 1;
        Ok((400, "bad".into()))
    });
    assert_eq!((refused, asked), (0, 1), "a refusal is final");
    let pane = topic("overlord:mac:%1");
    assert_eq!(pane.len(), 32, "the longest a push service takes");
    assert_ne!(pane, topic("overlord:mac:%2"));
}

/// What is told of a pane that nobody watches, looked at every 12 seconds.
fn told(looks: &[Value]) -> Vec<String> {
    let mut watcher = WatcherState::default();
    let at = |n: usize| 100_000 + 12_000 * n as u64;
    let looks = looks.iter().enumerate();
    looks
        .flat_map(|(n, seen)| look(&mut watcher, at(n), Look::Regular, seen.clone()))
        .collect()
}

/// A pane in the turn that began before the reader left.
fn in_turn(state: &str, at: u64, questions: u64) -> Value {
    let mut seen = item(state, LEFT + at, true);
    seen["task"] = json!({"started_at": LEFT + 50, "finished_at": null});
    seen["session_id"] = json!("a");
    seen["pending_questions"] = json!(questions);
    seen
}

#[test]
fn an_answered_agent_that_ends_before_the_next_look_is_told_to_have_finished() {
    let looks = [
        in_turn("working", 60, 0),
        in_turn("needs_you", 105_000, 0),
        in_turn("idle", 120_000, 0),
    ];
    assert_eq!(told(&looks), [NEEDS_YOU, FINISHED]);
}

#[test]
fn a_question_is_told_once_though_the_status_follows_later() {
    let (asked, waits) = (in_turn("working", 60, 1), in_turn("needs_you", 113_000, 1));
    let begun = in_turn("working", 60, 0);
    assert_eq!(told(&[begun.clone(), asked.clone(), waits.clone()]), [NEEDS_YOU]);
    let snapshot = |seen: &Value| snapshot_from_session(seen).unwrap().1;
    let mut dedup = PushDedup::default();
    let start = Instant::now();
    let (begun, asked, waits) = (snapshot(&begun), snapshot(&asked), snapshot(&waits));
    assert!(dedup.check("mac|%1", &begun, &asked, start).is_some());
    let later = start + Duration::from_secs(60);
    assert!(
        dedup.check("mac|%1", &asked, &waits, later).is_some(),
        "an approval, long after a question that the agent does not wait for"
    );
}

#[test]
fn an_approval_asked_for_just_after_a_bell_is_told() {
    let mut rang = in_turn("working", 60, 0);
    rang["bell"] = json!(1);
    let mut asks = in_turn("needs_you", 113_000, 0);
    asks["bell"] = json!(1);
    assert_eq!(told(&[in_turn("working", 60, 0), rang, asks]), [FINISHED, NEEDS_YOU]);
}

#[test]
fn what_happened_between_two_looks_is_told() {
    let turn = |state: &str, began: u64, at: u64| {
        let mut seen = item(state, LEFT + at, true);
        seen["task"] = json!({"started_at": LEFT + began, "finished_at": null});
        seen
    };
    let asks = turn("needs_you", 50, 90_000);
    assert_eq!(told(&[asks.clone(), asks.clone()]), Vec::<String>::new(), "asked once");
    assert_eq!(
        told(&[asks.clone(), turn("needs_you", 50, 105_000)]),
        [NEEDS_YOU],
        "approved, and asked again"
    );
    assert_eq!(
        told(&[asks, turn("idle", 50, 105_000)]),
        [FINISHED],
        "approved, and finished"
    );
    let idle = turn("idle", 50, 90_000);
    assert_eq!(
        told(&[idle.clone(), turn("idle", 104_000, 105_000)]),
        [FINISHED],
        "a whole turn"
    );
    assert!(
        told(&[idle.clone(), turn("idle", 50, 95_000)]).is_empty(),
        "the same turn, dated anew"
    );
}

#[test]
fn an_idle_conversation_that_was_resumed_has_not_just_finished() {
    let idle = |session: &str, began: u64| {
        let mut seen = item("idle", LEFT + began, true);
        seen["task"] = json!({"started_at": LEFT + began, "finished_at": null});
        seen["session_id"] = json!(session);
        seen
    };
    assert_eq!(told(&[idle("a", 50), idle("a", 60)]), [FINISHED], "another turn");
    assert!(told(&[idle("a", 50), idle("b", 60)]).is_empty(), "another conversation");
}

#[test]
fn the_first_turn_of_a_conversation_is_told_though_no_look_saw_it_work() {
    let seen = |began: Option<u64>, at: u64, session: &str| {
        let mut seen = item("idle", LEFT + at, true);
        seen["task"] = began.map_or(Value::Null, |ms| json!({"started_at": LEFT + ms, "finished_at": null}));
        seen["session_id"] = json!(session);
        seen
    };
    let new = seen(None, 50, "a");
    assert_eq!(told(&[new.clone(), seen(Some(104_000), 108_000, "a")]), [FINISHED]);
    assert!(told(&[new.clone(), new.clone()]).is_empty(), "nothing happened");
    assert!(
        told(&[new.clone(), seen(Some(20), 50, "a")]).is_empty(),
        "only read later"
    );
    assert!(
        told(&[new, seen(Some(104_000), 108_000, "b")]).is_empty(),
        "another conversation"
    );
}

#[test]
fn a_host_that_sleeps_is_not_waited_for() {
    let mut watcher = WatcherState::default();
    let mut next = HashMap::new();
    watcher.observe_host("laptop", &[item("working", LEFT, true)], Look::Regular, &mut next);
    (watcher.seen, watcher.seeded) = (next, true);
    assert!(watcher.expecting());
    let mut next = HashMap::new();
    watcher.observe_peer("laptop", "http://127.0.0.1:1", false, &mut next);
    assert!(!watcher.expecting());
    assert_eq!(next.len(), 1, "it is still known how it was");
}

#[test]
fn the_others_do_not_wait_for_the_second_try() {
    let subs = ["down", "here"].map(|name| subscription(&format!("https://push.example/{name}")));
    let mut asked = Vec::new();
    let sent = deliver(&subs, true, |sub| {
        let here = sub.endpoint.ends_with("here");
        asked.push(if here { "here" } else { "down" });
        if here {
            Ok((201, String::new()))
        } else {
            Err("no route".into())
        }
    });
    assert_eq!((sent, asked), (1, vec!["down", "here", "down"]));
}
