//! OpenCode v2 stores busy and idle timestamps in the database held by the TUI.
//! A directory by itself cannot identify a live session.
use super::{Observation, State, Task};
use crate::procs::{self, Agent};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

fn database(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s == "opencode.db" || (s.starts_with("opencode-") && s.ends_with(".db")))
        || std::env::var_os("OPENCODE_DB").is_some_and(|p| path == Path::new(&p))
}

pub(super) fn observe(pid: i32, cwd: &str, agents: &[(i32, Agent, String, String)]) -> Option<Observation> {
    if agents
        .iter()
        .filter(|(_, a, c, _)| *a == Agent::OpenCode && c == cwd)
        .count()
        != 1
    {
        return None;
    }
    let files = procs::open_files_matching(pid, database);
    let path = files.first()?;
    if files.iter().any(|p| p != path) || !path.is_file() {
        return None;
    }
    let started = procs::bsd_info(pid)?.start_secs.checked_mul(1000)?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    db.busy_timeout(Duration::ZERO).ok()?;
    current(&db, cwd, started)
}

fn millis(value: u64) -> u64 {
    // Session stores use either epoch microseconds or epoch milliseconds.
    if value >= 100_000_000_000_000 {
        value / 1000
    } else {
        value
    }
}

fn timestamp(row: &rusqlite::Row, index: usize) -> Option<Option<u64>> {
    row.get::<_, Option<i64>>(index)
        .ok()?
        .map(u64::try_from)
        .transpose()
        .ok()
}

fn current(db: &Connection, cwd: &str, started: u64) -> Option<Observation> {
    let mut query = db
        .prepare(
            "SELECT id, time_created, time_busy, time_idle FROM session_v2
         WHERE directory = ?1 AND parent_id IS NULL AND time_archived IS NULL
         AND time_created >= CASE WHEN time_created >= 100000000000000 THEN ?2 * 1000 ELSE ?2 END LIMIT 2",
        )
        .ok()?;
    let mut rows = query.query((cwd, i64::try_from(started).ok()?)).ok()?;
    let row = rows.next().ok()??;
    let id: String = row.get(0).ok()?;
    let created = millis(u64::try_from(row.get::<_, i64>(1).ok()?).ok()?);
    let busy = timestamp(row, 2)?;
    let idle = timestamp(row, 3)?;
    if rows.next().ok()?.is_some() || id.is_empty() || id.len() > 128 || created > crate::now_ms() {
        return None;
    }
    Some(observation(id, created, busy, idle))
}

fn observation(id: String, created: u64, busy: Option<u64>, idle: Option<u64>) -> Observation {
    let running = busy > idle;
    let since = busy.max(idle).map(millis).unwrap_or(created);
    Observation {
        state: Some(State {
            kind: if running { "working" } else { "idle" },
            since,
            approx: false,
            source: "opencode_session",
            session_id: Some(id),
        }),
        task: (!running).then_some(Task {
            started_at: created,
            finished_at: idle.map(millis),
        }),
        ..Observation::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_unique_current_top_level_v2_session_matches() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE session (id);").unwrap();
        assert!(current(&db, "slot", 500).is_none());
        db.execute_batch(
            "CREATE TABLE session_v2(id,directory,parent_id,time_archived,time_created,time_busy,time_idle);
            INSERT INTO session_v2 VALUES ('stale','slot',NULL,NULL,499,1000,NULL),
            ('old','slot',NULL,600,500,550,600), ('child','slot','a',NULL,500,550,600);",
        )
        .unwrap();
        assert!(current(&db, "slot", 500).is_none());
        db.execute_batch("INSERT INTO session_v2 VALUES ('live','slot',NULL,NULL,501,700,600);")
            .unwrap();
        let live = current(&db, "slot", 500).unwrap().state.unwrap();
        assert_eq!((live.kind, live.session_id.as_deref()), ("working", Some("live")));
        db.execute_batch("UPDATE session_v2 SET time_idle = 800;").unwrap();
        let idle = current(&db, "slot", 500).unwrap();
        assert_eq!(idle.task.unwrap().finished_at, Some(800));
        db.execute_batch("INSERT INTO session_v2 VALUES ('other','slot',NULL,NULL,502,700,NULL);")
            .unwrap();
        assert!(current(&db, "slot", 500).is_none());
    }
}
