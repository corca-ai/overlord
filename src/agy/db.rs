use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::proto::{byte_fields, request_text};
use crate::file_state::RecentLink;
use crate::file_state::links::{MAX_TRACKED_LINKS, extract_from_text, push_recent};

#[derive(Clone)]
pub(super) struct Summary {
    pub(super) status: String,
    pub(super) background: bool,
    pub(super) changed_at: Option<u64>,
    pub(super) input_at: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct DbStamp {
    db: Option<(i128, u64)>,
    wal: Option<(i128, u64)>,
}

fn file_stamp(path: &Path) -> Option<(i128, u64)> {
    let m = std::fs::metadata(path).ok()?;
    Some((crate::fs_util::mtime_ns(&m), m.len()))
}

fn wal_path(path: &Path) -> PathBuf {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    PathBuf::from(wal)
}

fn db_stamp(path: &Path) -> DbStamp {
    DbStamp {
        db: file_stamp(path),
        wal: file_stamp(&wal_path(path)),
    }
}

#[derive(Default)]
pub(super) struct DbCache {
    summaries: HashMap<(PathBuf, String), (DbStamp, Option<Summary>)>,
    requests: HashMap<PathBuf, (DbStamp, Option<String>)>,
    responses: HashMap<PathBuf, (DbStamp, Option<String>)>,
    links: HashMap<PathBuf, (DbStamp, Vec<RecentLink>)>,
}

impl DbCache {
    pub(super) fn retain(&mut self, active_ids: &HashSet<&str>) {
        self.summaries.retain(|(_, id), _| active_ids.contains(id.as_str()));
        let keep = |p: &PathBuf| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| active_ids.contains(s))
        };
        self.requests.retain(|p, _| keep(p));
        self.responses.retain(|p, _| keep(p));
        self.links.retain(|p, _| keep(p));
    }

    pub(super) fn summary(&mut self, path: &Path, id: &str) -> rusqlite::Result<Option<Summary>> {
        let stamp = db_stamp(path);
        let key = (path.to_path_buf(), id.to_owned());
        if let Some((cached_stamp, cached)) = self.summaries.get(&key)
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let fresh = summary(path, id)?;
        self.summaries.insert(key, (stamp, fresh.clone()));
        Ok(fresh)
    }

    pub(super) fn latest_request(&mut self, path: &Path) -> rusqlite::Result<Option<String>> {
        let stamp = db_stamp(path);
        if let Some((cached_stamp, cached)) = self.requests.get(path)
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let fresh = latest_request(path)?;
        self.requests.insert(path.to_path_buf(), (stamp, fresh.clone()));
        Ok(fresh)
    }

    pub(super) fn latest_response(&mut self, path: &Path) -> rusqlite::Result<Option<String>> {
        let stamp = db_stamp(path);
        if let Some((cached_stamp, cached)) = self.responses.get(path)
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let fresh = latest_response(path)?;
        self.responses.insert(path.to_path_buf(), (stamp, fresh.clone()));
        Ok(fresh)
    }

    pub(super) fn recent_links(&mut self, path: &Path) -> rusqlite::Result<Vec<RecentLink>> {
        let stamp = db_stamp(path);
        if let Some((cached_stamp, cached)) = self.links.get(path)
            && *cached_stamp == stamp
        {
            return Ok(cached.clone());
        }
        let fresh = recent_links(path)?;
        self.links.insert(path.to_path_buf(), (stamp, fresh.clone()));
        Ok(fresh)
    }
}

/// A read-only connection that leaves nothing behind in the agent's directory.
/// Opening a WAL database creates its `-wal`/`-shm` files when they are absent, and
/// a reader cannot remove them again. With no WAL to replay the main file is
/// complete, so it is read as immutable instead. Never waits on a lock.
fn open(path: &Path) -> rusqlite::Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut header = [0u8; 20];
    let wal_mode =
        File::open(path).and_then(|mut f| f.read_exact(&mut header)).is_ok() && header[18] == 2 && header[19] == 2;
    let wal = wal_path(path);
    let db = match path.to_str().filter(|_| wal_mode && !wal.exists()) {
        Some(text) => {
            let quoted: String = text
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect();
            Connection::open_with_flags(format!("file:{quoted}?immutable=1"), flags | OpenFlags::SQLITE_OPEN_URI)?
        }
        None => Connection::open_with_flags(path, flags)?,
    };
    db.busy_timeout(std::time::Duration::ZERO)?;
    Ok(db)
}

pub(super) fn summary(path: &Path, id: &str) -> rusqlite::Result<Option<Summary>> {
    // No database yet (a first conversation) is not an error: there is just no row.
    if !path.exists() {
        return Ok(None);
    }
    let db = open(path)?;
    db.query_row(
        "SELECT status,not_fully_idle,CAST((julianday(last_modified_time)-2440587.5)*86400000 AS INTEGER),CAST((julianday(last_user_input_time)-2440587.5)*86400000 AS INTEGER) FROM conversation_summaries WHERE conversation_id=?1",
        [id],
        |r| {
            Ok(Summary {
                status: r.get(0)?,
                background: r.get(1)?,
                changed_at: r.get::<_, Option<i64>>(2)?.and_then(|n| u64::try_from(n).ok()),
                input_at: r.get::<_, Option<i64>>(3)?.and_then(|n| u64::try_from(n).ok()),
            })
        },
    )
    .optional()
}

/// Native steps use an envelope protobuf (step_format=0). USER_INPUT is
/// step_type 14; its user_input message is field 19, with plain text in field 2
/// and repeated content parts in field 3 (text at field 1). Read only that schema,
/// never the summary title, assistant messages, metadata or arbitrary blob strings.
pub(super) fn latest_request(path: &Path) -> rusqlite::Result<Option<String>> {
    let db = open(path)?;
    let row = db
        .query_row(
            "SELECT CASE WHEN length(step_payload)<=1048576 THEN step_payload END,step_format FROM steps WHERE step_type=14 ORDER BY idx DESC LIMIT 1",
            [],
            |r| Ok((r.get::<_, Option<Vec<u8>>>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?;
    let Some((payload, format)) = row else { return Ok(None) };
    if format != 0 {
        return Ok(None);
    }
    Ok(payload.as_deref().and_then(request_text))
}

enum AssistantRow {
    Text(String),
    Skip,
    Abort,
}

fn decode_assistant_raw(payload: Option<Vec<u8>>, format: i64) -> AssistantRow {
    if format != 0 {
        return AssistantRow::Abort;
    }
    let Some(payload) = payload else {
        return AssistantRow::Abort;
    };
    let Some(messages) = byte_fields(&payload, 20) else {
        return AssistantRow::Abort;
    };
    let Some(message) = messages.last() else {
        return AssistantRow::Abort;
    };
    for field in [1, 8] {
        let Some(parts) = byte_fields(message, field) else {
            return AssistantRow::Abort;
        };
        if let Some(text) = parts
            .last()
            .and_then(|b| std::str::from_utf8(b).ok())
            .filter(|t| !t.trim().is_empty())
        {
            return AssistantRow::Text(text.to_owned());
        }
    }
    AssistantRow::Skip
}

fn decode_assistant_row(payload: Option<Vec<u8>>, format: i64) -> AssistantRow {
    match decode_assistant_raw(payload, format) {
        AssistantRow::Text(raw) => match crate::file_state::request_prefix(&raw) {
            Some(text) => AssistantRow::Text(text),
            None => AssistantRow::Skip,
        },
        other => other,
    }
}

// ASSISTANT_MESSAGE is step 15 / envelope field 20. Fields 1 and 8
// contain visible text; field 3 is private reasoning and must never be shown.
pub(super) fn latest_response(path: &Path) -> rusqlite::Result<Option<String>> {
    let db = open(path)?;
    let mut statement = db.prepare(
        "SELECT CASE WHEN length(step_payload)<=1048576 THEN step_payload END,step_format FROM steps WHERE step_type=15 AND idx>COALESCE((SELECT MAX(idx) FROM steps WHERE step_type=14),-1) ORDER BY idx DESC LIMIT 32",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        match decode_assistant_row(row.get(0)?, row.get(1)?) {
            AssistantRow::Text(text) => return Ok(Some(text)),
            AssistantRow::Abort => return Ok(None),
            AssistantRow::Skip => {}
        }
    }
    Ok(None)
}

pub(super) fn recent_links(path: &Path) -> rusqlite::Result<Vec<RecentLink>> {
    let db = open(path)?;
    let mut statement = db.prepare(
        "SELECT CASE WHEN length(step_payload)<=1048576 THEN step_payload END,step_format,idx>COALESCE((SELECT MAX(idx) FROM steps WHERE step_type=14),-1) FROM steps WHERE step_type=15 ORDER BY idx DESC LIMIT 24",
    )?;
    let mut rows = statement.query([])?;
    let mut entries = Vec::new();
    while let Some(row) = rows.next()? {
        if let AssistantRow::Text(text) = decode_assistant_raw(row.get(0)?, row.get(1)?) {
            let current: bool = row.get(2)?;
            entries.push((text, current));
        }
    }
    let mut links = Vec::new();
    for (text, current) in entries.into_iter().rev() {
        let extracted = extract_from_text(&text).into_iter().map(|mut l| {
            l.current_turn = current;
            l
        });
        push_recent(&mut links, extracted, MAX_TRACKED_LINKS);
    }
    Ok(links)
}
