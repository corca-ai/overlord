use super::db::{DbCache, latest_request, latest_response, summary};
use super::log::Log;
use super::owned_log;
use super::proto::request_text;
use rusqlite::Connection;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const FIRST: &str = "475dbb2d-e57b-42ca-8e04-fe2b4b6cd44c";
const SECOND: &str = "ab054420-3dbb-4e9b-b7a0-1cb065a4eb41";

struct Fixture {
    root: PathBuf,
    log: PathBuf,
    db: PathBuf,
    born: u64,
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "overlord-agy-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(root.join("log")).unwrap();
        Self {
            log: root.join("log/cli-fixture.log"),
            db: root.join("conversation_summaries.db"),
            root,
            born: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        }
    }

    fn database(&self) -> Connection {
        let db = Connection::open(&self.db).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE conversation_summaries (conversation_id TEXT PRIMARY KEY,status TEXT,not_fully_idle INTEGER,last_modified_time TEXT,last_user_input_time TEXT);",
        )
        .unwrap();
        db
    }

    fn steps_db(&self) -> Connection {
        let db = self.database();
        db.execute_batch(
            "CREATE TABLE steps(idx INTEGER PRIMARY KEY,step_type INTEGER,step_payload BLOB,step_format INTEGER);",
        )
        .unwrap();
        db
    }

    fn insert_step(&self, db: &Connection, idx: i64, step_type: i64, payload: &[u8]) {
        db.execute(
            "INSERT INTO steps VALUES (?1,?2,?3,0)",
            rusqlite::params![idx, step_type, payload],
        )
        .unwrap();
    }

    fn append(&self, text: &str) {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }

    fn line(&self, at: u64, text: &str) -> String {
        let seconds = at as libc::time_t;
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        unsafe { libc::localtime_r(&seconds, &mut tm) };
        format!(
            "I{:02}{:02} {:02}:{:02}:{:02}.125000 1 conversation_manager.go:1080] {text}\n",
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }

    fn append_line(&self, at: u64, text: &str) {
        self.append(&self.line(at, text));
    }

    fn row(&self, db: &Connection, id: &str, status: &str, at: u64) {
        db.execute(
            "INSERT OR REPLACE INTO conversation_summaries VALUES (?1,?2,0,datetime(?3,'unixepoch'),datetime(?3,'unixepoch'))",
            rusqlite::params![id, status, at as i64],
        )
        .unwrap();
    }

    fn send_user_message(&self, at: u64, conv: &str) {
        self.append_line(
            at,
            &format!("Forwarding user message to conversation {conv} (items=1, media=0)"),
        );
    }

    fn root_listing(&self) -> Vec<OsString> {
        let mut names: Vec<_> = std::fs::read_dir(&self.root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn native_pid_selects_own_log_among_watched_foreign_logs() {
    let f = Fixture::new();
    let other = f.root.join("log/cli-other.log");
    let pid_line = |pid| f.line(f.born, &format!("Starting language server process with pid {pid}"));
    std::fs::write(&f.log, pid_line(51659)).unwrap();
    std::fs::write(&other, pid_line(72121)).unwrap();
    let paths = HashSet::from([f.log.clone(), other.clone()]);
    let mut cache = std::collections::HashMap::new();
    assert_eq!(owned_log(&paths, 51659, f.born, &mut cache), Some(f.log.clone()));
    assert_eq!(owned_log(&paths, 72121, f.born, &mut cache), Some(other.clone()));
    assert!(owned_log(&paths, 5165, f.born, &mut cache).is_none());
    assert!(owned_log(&HashSet::from([other.clone()]), 51659, f.born, &mut cache).is_none());
    assert!(
        owned_log(&paths, 51659, f.born + 60, &mut cache).is_none(),
        "PID reuse cannot claim an old log"
    );
    std::fs::write(&other, pid_line(51659)).unwrap();
    assert!(
        owned_log(&paths, 51659, f.born, &mut std::collections::HashMap::new()).is_none(),
        "two owner-matching logs remain ambiguous"
    );
}

#[test]
fn assistant_preview_reads_visible_text_and_skips_private_reasoning() {
    let f = Fixture::new();
    let db = f.steps_db();
    // Envelope 20 / visible text 1; a later reasoning-only step must not leak field 3.
    f.insert_step(&db, 0, 15, &[0xa2, 1, 7, 0x0a, 5, b'h', b'e', b'l', b'l', b'o']);
    f.insert_step(
        &db,
        1,
        15,
        &[0xa2, 1, 9, 0x1a, 7, b'p', b'r', b'i', b'v', b'a', b't', b'e'],
    );
    assert_eq!(latest_response(&f.db).unwrap().as_deref(), Some("hello"));
    f.insert_step(&db, 2, 15, &[0xa2, 1, 5, 0x42, 3, b'n', b'e', b'w']);
    assert_eq!(latest_response(&f.db).unwrap().as_deref(), Some("new"));
    f.insert_step(&db, 3, 14, &[0x9a, 1, 3, 0x12, 1, b'?']);
    assert!(
        latest_response(&f.db).unwrap().is_none(),
        "old answers must not appear after a new question"
    );
    db.execute("DELETE FROM steps WHERE idx=3", []).unwrap();
    db.execute("UPDATE steps SET step_format=1 WHERE idx=2", []).unwrap();
    assert!(latest_response(&f.db).unwrap().is_none());
}

#[test]
fn native_user_input_extracts_only_user_text_and_rejects_broken_records() {
    let hello = [
        8, 14, 32, 3, 0x9a, 1, 9, 0x12, 7, 0xec, 0x95, 0x88, 0xeb, 0x85, 0x95, b'?',
    ];
    assert_eq!(request_text(&hello).as_deref(), Some("안녕?"));
    assert_eq!(request_text(&hello[4..]).as_deref(), Some("안녕?"));
    let f = Fixture::new();
    let db = f.steps_db();
    f.insert_step(&db, 0, 14, &hello);
    assert_eq!(latest_request(&f.db).unwrap().as_deref(), Some("안녕?"));
    drop(db);
    assert_eq!(latest_request(&f.db).unwrap().as_deref(), Some("안녕?"));
    for end in 0..hello.len() {
        assert!(request_text(&hello[..end]).is_none());
    }
    assert!(request_text(&[0x9a, 1, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 2]).is_none());
    // A matching-looking string inside metadata is not a user message.
    let mut metadata = vec![0x2a, hello.len() as u8];
    metadata.extend(hello);
    assert!(request_text(&metadata).is_none());
    let parts = [
        0x9a, 1, 14, 0x1a, 5, 0x0a, 3, b'o', b'n', b'e', 0x1a, 5, 0x0a, 3, b't', b'w', b'o',
    ];
    assert_eq!(request_text(&parts).as_deref(), Some("one two"));
}

#[test]
fn reading_a_closed_wal_database_leaves_no_sidecar_files() {
    let f = Fixture::new();
    let db = f.steps_db();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born);
    f.insert_step(&db, 0, 14, &[0x9a, 1, 3, 0x12, 1, b'?']);
    // While the agent holds the database open its WAL exists and must be honoured.
    assert!(f.root_listing().iter().any(|n| n.to_string_lossy().ends_with("-wal")));
    assert_eq!(
        summary(&f.db, FIRST).unwrap().unwrap().status,
        "CASCADE_RUN_STATUS_IDLE"
    );
    drop(db); // the last writer checkpoints and removes -wal/-shm
    let closed = f.root_listing();
    let has_sidecar = closed
        .iter()
        .any(|n| n.to_string_lossy().contains("-wal") || n.to_string_lossy().contains("-shm"));
    assert!(!has_sidecar);
    assert_eq!(
        summary(&f.db, FIRST).unwrap().unwrap().status,
        "CASCADE_RUN_STATUS_IDLE"
    );
    assert_eq!(latest_request(&f.db).unwrap().as_deref(), Some("?"));
    assert!(latest_response(&f.db).unwrap().is_none());
    assert_eq!(f.root_listing(), closed, "read-only inspection must not create files");
    // Paths needing URI quoting still open.
    let odd = f.root.join("a b#c?d%.db");
    std::fs::copy(&f.db, &odd).unwrap();
    assert_eq!(summary(&odd, FIRST).unwrap().unwrap().status, "CASCADE_RUN_STATUS_IDLE");
}

#[test]
fn fresh_ready_submission_and_summary_transitions() {
    let f = Fixture::new();
    let mut log = Log::default();
    f.append("CLI ready for user input\n");
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    assert!(!f.db.exists(), "reading must not create a DB");
    let db = f.database();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born - 5);
    let at = f.born + 2;
    let event = f.line(
        at,
        &format!("Forwarding user message to conversation {FIRST} (items=1, media=0)"),
    );
    f.append(&event[..40]);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    f.append(&event[40..]);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.sent_at, Some(at * 1000 + 125));
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", at);
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", at);
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    db.execute("UPDATE conversation_summaries SET not_fully_idle=1", [])
        .unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
}

#[test]
fn thread_switches_and_empty_redraw_reset_session() {
    let f = Fixture::new();
    let db = f.database();
    let mut log = Log::default();
    let at = f.born + 2;
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", at);
    f.append_line(
        at,
        &format!("Forwarding user message to conversation {FIRST} (items=1, media=0)"),
    );
    log.refresh(&f.log, f.born).unwrap();
    f.row(&db, SECOND, "CASCADE_RUN_STATUS_BUSY", at);
    f.append_line(
        at,
        &format!("Full redraw completed (RerenderAll) for conversation {SECOND} (epoch 2, items 3) in 0s"),
    );
    log.refresh(&f.log, f.born).unwrap();
    let state = log.state(Some(&f.db)).unwrap();
    assert_eq!(state.kind, "working");
    assert_eq!(state.session_id.as_deref(), Some(SECOND));
    f.append_line(
        at,
        "Full redraw completed (RerenderAll) for conversation  (epoch 0, items 1) in 0s",
    );
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    assert!(log.state(Some(&f.db)).unwrap().session_id.is_none());
}

#[test]
fn restart_rotation_pid_reuse_and_unknown_states_are_not_stale_idle() {
    let f = Fixture::new();
    let db = f.database();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born);
    f.append_line(
        f.born,
        &format!("Full redraw completed (RerenderAll) for conversation {FIRST} (epoch 1, items 3) in 0s"),
    );
    let mut log = Log::default();
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    let mut restarted = Log::default();
    restarted.refresh(&f.log, f.born).unwrap();
    assert_eq!(restarted.state(Some(&f.db)).unwrap().session_id.as_deref(), Some(FIRST));
    f.row(&db, FIRST, "NEW_UNKNOWN_STATUS", f.born);
    assert!(log.state(Some(&f.db)).is_none());
    assert!(
        summary(&f.db, SECOND).unwrap().is_none(),
        "never substitute another conversation"
    );
    let replacement = f.root.join("replacement");
    std::fs::write(&replacement, "startup incomplete\n").unwrap();
    std::fs::rename(replacement, &f.log).unwrap();
    log.refresh(&f.log, f.born).unwrap();
    assert!(log.state(Some(&f.db)).is_none());
    f.append("CLI ready for user input\n");
    log.refresh(&f.log, f.born + 10).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().since, (f.born + 10) * 1000);
}

#[test]
fn locked_or_absent_summary_db_is_non_blocking_and_read_only() {
    let f = Fixture::new();
    let db = f.database();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born);
    let before = std::fs::read(&f.db).unwrap();
    summary(&f.db, FIRST).unwrap();
    assert_eq!(std::fs::read(&f.db).unwrap(), before);
    db.execute_batch("PRAGMA journal_mode=DELETE; BEGIN EXCLUSIVE;")
        .unwrap();
    let start = std::time::Instant::now();
    assert!(summary(&f.db, FIRST).is_err());
    assert!(start.elapsed() < std::time::Duration::from_millis(200));
    // A lock is not evidence of work: an idle conversation with an earlier
    // submission must not flip to working while the database cannot be read.
    let mut sent = Log::default();
    f.send_user_message(f.born, FIRST);
    sent.refresh(&f.log, f.born).unwrap();
    assert!(sent.sent_at.is_some());
    assert!(sent.state(Some(&f.db)).is_none());
    db.execute_batch("ROLLBACK;").unwrap();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born);
    assert_eq!(sent.state(Some(&f.db)).unwrap().kind, "idle");
    assert_eq!(sent.state(Some(&f.root.join("absent.db"))).unwrap().kind, "working");
}

#[test]
fn stale_submission_does_not_override_idle_summary_forever() {
    // An old submission must not override a persisted IDLE summary forever when agy skips updating last_user_input_time.
    let f = Fixture::new();
    let db = f.database();
    let mut stale = Log::default();
    let old = f.born.saturating_sub(60);
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", old.saturating_sub(60));
    let stale_log = f.root.join("log/cli-stale.log");
    std::fs::write(
        &stale_log,
        f.line(
            old,
            &format!("Forwarding user message to conversation {FIRST} (items=1, media=0)"),
        ),
    )
    .unwrap();
    stale.refresh(&stale_log, old).unwrap();
    assert_eq!(stale.state(Some(&f.db)).unwrap().kind, "idle");
}

#[test]
fn tool_confirmation_marks_needs_you_until_resolved() {
    let f = Fixture::new();
    let db = f.database();
    let mut log = Log::default();
    let at = f.born + 2;
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", at);
    f.send_user_message(at, FIRST);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
    // Surfacing a confirmation switches to needs_you; same-conversation redraw preserves it.
    f.append_line(at + 1, "Surfacing tool confirmation: \"Bash\" at step 58");
    let redraw = format!("Full redraw completed (RerenderAll) for conversation {FIRST} (epoch 1, items 11) in 9ms");
    f.append_line(at + 2, &redraw);
    log.refresh(&f.log, f.born).unwrap();
    let waiting = log.state(Some(&f.db)).unwrap();
    assert_eq!(waiting.kind, "needs_you");
    assert_eq!(waiting.since, (at + 1) * 1000 + 125);
    // A second concurrent confirmation keeps needs_you until both resolve.
    f.append_line(at + 3, "Surfacing tool confirmation: \"Bash\" at step 59");
    let resp = format!("Responding to tool confirmation: convID={FIRST}, stepIdx=58, approved=true");
    f.append_line(at + 4, &resp);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "needs_you");
    let done = format!("Tool confirmation for conversation {FIRST} step 59 (type=*Step_Generic approved=true)");
    f.append_line(at + 5, &done);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
}

#[test]
fn tool_confirmation_idle_override_and_waiting_for_user() {
    let f = Fixture::new();
    let db = f.database();
    let mut log = Log::default();
    let at = f.born + 2;
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", at);
    f.append_line(
        at,
        &format!("Forwarding user message to conversation {FIRST} (items=1, media=0)"),
    );
    // If a confirmation is cancelled without a response log, IDLE overrides it and the next turn starts clean.
    f.append_line(at + 6, "Surfacing tool confirmation: \"Bash\" at step 66");
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "needs_you");
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", at + 7);
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    f.append_line(
        at + 8,
        &format!("Forwarding user message to conversation {FIRST} (items=1, media=0)"),
    );
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", at + 8);
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
    // Summary WAITING_FOR_USER also maps to needs_you.
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_WAITING_FOR_USER", at + 9);
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "needs_you");
}

#[test]
fn a_locked_database_is_as_it_was_seen_last() {
    let f = Fixture::new();
    let db = f.database();
    db.execute_batch("PRAGMA journal_mode=DELETE;").unwrap();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", f.born);
    let mut cache = DbCache::default();
    let mut status = || cache.summary(&f.db, FIRST).map(|s| s.unwrap().status);
    assert_eq!(status().unwrap(), "CASCADE_RUN_STATUS_RUNNING");
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born + 1);
    std::fs::File::options()
        .write(true)
        .open(&f.db)
        .unwrap()
        .set_modified(std::time::SystemTime::now())
        .unwrap();
    db.execute_batch("BEGIN EXCLUSIVE;").unwrap();
    assert_eq!(status().unwrap(), "CASCADE_RUN_STATUS_RUNNING");
    db.execute_batch("ROLLBACK;").unwrap();
    assert_eq!(status().unwrap(), "CASCADE_RUN_STATUS_IDLE");
}

#[test]
fn db_cache_reuses_unchanged_queries_and_invalidates_on_wal_update() {
    let f = Fixture::new();
    let db = f.steps_db();
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_IDLE", f.born);
    f.insert_step(&db, 0, 14, &[0x9a, 1, 3, 0x12, 1, b'?']);
    f.insert_step(&db, 1, 15, &[0xa2, 1, 7, 0x0a, 5, b'h', b'e', b'l', b'l', b'o']);
    let mut cache = DbCache::default();
    assert_eq!(
        cache.summary(&f.db, FIRST).unwrap().unwrap().status,
        "CASCADE_RUN_STATUS_IDLE"
    );
    assert_eq!(cache.latest_request(&f.db).unwrap().as_deref(), Some("?"));
    assert_eq!(cache.latest_response(&f.db).unwrap().as_deref(), Some("hello"));
    // Unchanged DB + WAL hits cache without error even when DB is locked.
    db.execute_batch("BEGIN EXCLUSIVE;").unwrap();
    assert_eq!(
        cache.summary(&f.db, FIRST).unwrap().unwrap().status,
        "CASCADE_RUN_STATUS_IDLE"
    );
    assert_eq!(cache.latest_request(&f.db).unwrap().as_deref(), Some("?"));
    assert_eq!(cache.latest_response(&f.db).unwrap().as_deref(), Some("hello"));
    db.execute_batch("ROLLBACK;").unwrap();
    // Updating rows mutates the WAL stamp and invalidates the cache.
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", f.born + 1);
    f.insert_step(&db, 2, 15, &[0xa2, 1, 5, 0x42, 3, b'n', b'e', b'w']);
    assert_eq!(
        cache.summary(&f.db, FIRST).unwrap().unwrap().status,
        "CASCADE_RUN_STATUS_RUNNING"
    );
    assert_eq!(cache.latest_response(&f.db).unwrap().as_deref(), Some("new"));
}

#[test]
fn ask_question_surfaces_needs_you_and_zero_timestamp_summary_is_idle() {
    let f = Fixture::new();
    let db = f.database();
    let mut log = Log::default();
    let at = f.born + 2;
    f.append_line(
        at,
        &format!("Full redraw completed (RerenderAll) for conversation {FIRST} (epoch 0, items 1) in 0s"),
    );
    db.execute(
        "INSERT OR REPLACE INTO conversation_summaries VALUES (?1,'CASCADE_RUN_STATUS_IDLE',0,'0001-01-01 00:00:00+00:00','0001-01-01 00:00:00+00:00')",
        [FIRST],
    )
    .unwrap();
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "idle");
    f.row(&db, FIRST, "CASCADE_RUN_STATUS_RUNNING", at + 1);
    f.append_line(at + 2, "Surfacing ask_question at step 496");
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "needs_you");
    f.append_line(
        at + 5,
        &format!("AskQuestion response for conversation {FIRST} step 496 (1 responses)"),
    );
    log.refresh(&f.log, f.born).unwrap();
    assert_eq!(log.state(Some(&f.db)).unwrap().kind, "working");
}

#[test]
fn agy_tool_formats_plan_schedule_workflow_and_extracts_script_path() {
    let f = Fixture::new();
    let transcript = f.root.join("transcript.jsonl");
    std::fs::write(
        &transcript,
        concat!(
            "{\"type\":\"PLANNER_RESPONSE\",\"tool_calls\":[{\"name\":\"run_workflow\",\"args\":{\"Description\":\"\\\"Audit repos\\\"\",\"ScriptPath\":\"\\\"/repo/workflows/audit.py\\\"\"}}]}\n",
            "{\"type\":\"PLANNER_RESPONSE\",\"tool_calls\":[{\"name\":\"exit_plan_mode\",\"args\":{\"plan\":\"\\\"step 1\\\"\"}}]}\n",
        ),
    )
    .unwrap();
    assert_eq!(super::tool::latest_activity(&transcript).as_deref(), Some("Plan ready"));
    let links = super::tool::recent_tool_links(&transcript);
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].target, "/repo/workflows/audit.py");
}
