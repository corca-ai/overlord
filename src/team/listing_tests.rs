use super::*;
use serde_json::json;

const NOW: u64 = 1_800_000_000_000;

fn in_days(days: f64) -> u64 {
    (NOW as f64 / 1000.0 + days * DAY_MS / 1000.0) as u64
}

#[test]
fn a_list_shows_every_machine_with_its_agents_and_tells_which_could_not_be_asked() {
    let gib = 1u64 << 30;
    let capacity = json!({ "os": "macos", "arch": "aarch64", "cores": 10, "cpu": 41.6, "mem": 50.0,
        "mem_total": 32 * gib, "disk": { "available": 1_250_000_000_000u64, "total": 2_000_000_000_000u64 } });
    let answer = json!({ "hosts": [
        { "host": "m4", "capacity": capacity, "agents": [
            { "pane": "%7", "agent": "codex", "name": "engine", "project": "tools", "state": "working" },
            { "pane": "%8", "agent": "claude", "name": null, "project": null, "state": "idle" },
            { "pane": "%9", "agent": "pi", "name": "twin", "duplicate": true, "project": "shop", "state": "idle" },
        ] },
        { "host": "old", "agents": [] },
        { "host": "lap", "agents": null },
    ] });
    let (table, silent) = listing(&answer, NOW);
    let expected = "\
m4: macOS arm64, 10 cores 42% busy, memory 16 of 32 GB free, disk 1.2 TB free
  engine@m4  codex   tools  working
  —          claude  —      idle     (no address: %8)
  twin@m4    pi      shop   idle     (duplicate name: %9)

old
  no agents
";
    assert_eq!((table.as_str(), silent), (expected, vec!["lap"]));
}

#[test]
fn an_account_is_shown_once_with_its_use_against_the_time_gone() {
    let account = |provider: &str, id: &str, at: u64, windows: Value| json!({ "provider": provider, "id": id, "updated_at": at, "error": null, "windows": windows });
    let week =
        |remaining: f64, days: f64| json!([{ "label": "7d", "remaining": remaining, "resets_at": in_days(days) }]);
    let answer = json!({ "hosts": [
        { "host": "a", "agents": [], "accounts": [
            account("claude", "x", NOW - 60_000, week(90.0, 3.5)),
            account("codex", "one", NOW, week(20.0, 3.5)),
        ] },
        { "host": "b", "agents": [], "accounts": [
            account("claude", "x", NOW, week(50.0, 3.5)),
            account("codex", "two", NOW - 2 * 3_600_000, week(100.0, 7.0)),
            account("google", "g", NOW, json!([{ "label": "5h", "remaining": 1.0, "resets_at": in_days(-1.0) }])),
        ] },
    ] });
    let (printed, _) = listing(&answer, NOW);
    let expected = "\
ACCOUNTS
antigravity on b (not known yet)
claude on a, b
  7d  50% used  50% of time gone  resets in 3.5d  on pace
codex on a
  7d  80% used  50% of time gone  resets in 3.5d  too fast
codex on b (as of 2h ago)
  7d  0% used  0% of time gone  resets in 7.0d  on pace
";
    assert_eq!(&printed[printed.find("ACCOUNTS").unwrap()..], expected);
}

#[test]
fn sizes_and_spans_change_their_unit_before_they_grow_long() {
    let sizes = [0.0, 591.4e9, 999.4e9, 999.6e9, 1.25e12].map(disk_size);
    assert_eq!(sizes, ["0 GB", "591 GB", "999 GB", "1.0 TB", "1.2 TB"]);
    let hour = 3_600_000.0;
    let spans = [1.0, 1.5 * hour, 2.0 * hour, 47.0 * hour, 60.0 * hour].map(span);
    assert_eq!(spans, ["1m", "90m", "2h", "47h", "2.5d"]);
}

#[test]
fn the_pace_is_what_is_left_against_the_time_that_is_left() {
    for (remaining, left, word) in [
        (0.0, 50.0, "used up"),
        (30.0, 50.0, "too fast"),
        (50.0, 50.0, "on pace"),
        (90.0, 50.0, "plenty left"),
        (5.0, 0.0, "plenty left"),
    ] {
        assert_eq!(pace(remaining, left), word, "{remaining} of {left}");
    }
}
