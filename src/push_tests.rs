use super::*;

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

#[test]
fn stale_peer_reseeds_without_firing_phantom_transition() {
    let mut watcher = WatcherState {
        seeded: true,
        ..WatcherState::default()
    };
    watcher.seen.insert("m2|%1".into(), snap("working", 0, 0, ""));
    watcher.stale_peers.insert("m2".into());

    let idle_item = json!({"pane": "%1", "agent": "claude", "state": "idle", "cwd": "/tmp/overlord"});
    let mut next = HashMap::new();
    let notify = !watcher.stale_peers.remove("m2");
    watcher.observe_host("m2", vec![idle_item], notify, &mut next);
    watcher.seen = next;

    assert!(!notify);
    assert!(watcher.dedup.turn_notified.is_empty());
    assert_eq!(watcher.seen["m2|%1"].state, "idle");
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
    let sent = deliver(&subs, |sub| match sub.endpoint.rsplit('/').next().unwrap() {
        "here" => Ok((201, String::new())),
        "left" => Ok((410, "gone".into())),
        "broken" => Ok((500, "later".into())),
        _ => Err("no route".into()),
    });
    let left: Vec<_> = load_subs().into_iter().map(|s| s.endpoint).collect();
    let kept = ["here", "broken", "offline"].map(|name| format!("https://push.example/{name}"));
    assert_eq!((sent, left), (1, kept.to_vec()));
}
