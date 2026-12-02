//! Journal/activity delivery state machines over a private SQLite state file.
//!
//! The table names, DDL, queue ordering, checkpoint rules and the signed body bytes are
//! the Python workers' own, so an existing state database keeps working and a receiver
//! sees byte-identical payloads. Delivery and paging are injected so the logic is testable
//! without a network.

use crate::fault::{runtime, value, Fault, R};
use hmac::{Hmac, Mac};
use ovg_pyjson::{dumps_with, COMPACT_SORTED, J};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::Sha256;
use uuid::Uuid;

pub const TOPICS: [&str; 6] = [
    "changeset.committed",
    "changeset.reverted",
    "review.requested",
    "review.commented",
    "review.approved",
    "review.changes_requested",
];
pub const MAX_PAGES: usize = 50;
const MAX_ITEMS: usize = 200;

/// `sha256=` + HMAC-SHA256(secret, timestamp + "." + body) in lower-case hex.
pub fn signature(secret: &[u8], timestamp: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC accepts any key length");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256={hex}")
}

fn key<'a>(object: &'a J, name: &str) -> R<&'a J> {
    if object.as_object().is_none() {
        return Err(Fault::Type("expected an object".to_owned()));
    }
    object.get(name).ok_or_else(|| Fault::Key(name.to_owned()))
}

/// `str(UUID(value))`.
pub fn canonical_uuid(raw: &J) -> R<String> {
    let text = raw
        .as_str()
        .ok_or_else(|| Fault::Type("expected a UUID string".to_owned()))?;
    Uuid::parse_str(text)
        .map(|id| id.hyphenated().to_string())
        .map_err(|_| value("badly formed UUID"))
}

/// The metadata-only activity event, or `None` for a kind that is not delivered.
/// No actor, summary, arbitrary metadata, attributes or geometry is ever included.
pub fn event_value(item: &J, project_id: &str) -> R<Option<J>> {
    let kind = key(item, "event_kind")?
        .as_str()
        .ok_or_else(|| Fault::Type("event_kind must be a string".to_owned()))?;
    if !TOPICS.contains(&kind) {
        return Ok(None);
    }
    Ok(Some(J::obj(vec![
        ("schema", J::s("openvietgis.activity.v1")),
        ("id", J::Str(canonical_uuid(key(item, "id")?)?)),
        ("type", J::s(kind)),
        ("project_id", J::Str(canonical_uuid(&J::s(project_id))?)),
        ("resource_type", key(item, "resource_type")?.clone()),
        (
            "resource_id",
            J::Str(canonical_uuid(key(item, "resource_id")?)?),
        ),
        (
            "revision",
            item.get("revision_ref").cloned().unwrap_or(J::Null),
        ),
        ("created_at", key(item, "created_at")?.clone()),
    ])))
}

pub fn compact_body(event: &J) -> Vec<u8> {
    dumps_with(event, COMPACT_SORTED).into_bytes()
}

pub fn event_body(item: &J, project_id: &str) -> R<Option<Vec<u8>>> {
    Ok(event_value(item, project_id)?.map(|event| compact_body(&event)))
}

fn items_of(page: &J) -> R<&Vec<J>> {
    match key(page, "items")? {
        J::Arr(items) if items.len() <= MAX_ITEMS => Ok(items),
        _ => Err(value("Invalid activity page")),
    }
}

fn read_value(db: &Connection, table: &str, name: &str) -> R<Option<String>> {
    Ok(db
        .query_row(
            &format!("SELECT value FROM {table} WHERE key='{name}'"),
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?)
}

/// Legacy partner-operated relay over the collaboration activity feed.
pub struct Relay {
    db: Connection,
    project_id: String,
}

impl Relay {
    pub fn new(db: Connection, project_id: &str) -> R<Relay> {
        let project_id = canonical_uuid(&J::s(project_id))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS relay_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS relay_queue (
               seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
               body BLOB NOT NULL, delivered INTEGER NOT NULL DEFAULT 0
             );",
        )?;
        if let Some(bound) = read_value(&db, "relay_state", "project")? {
            if bound != project_id {
                return Err(value("Relay state already belongs to another project"));
            }
        }
        {
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO relay_state VALUES ('project',?)",
                [&project_id],
            )?;
            tx.commit()?;
        }
        Ok(Relay { db, project_id })
    }

    pub fn poll(&self, page: &mut dyn FnMut(Option<&str>) -> R<J>) -> R<usize> {
        let previous = read_value(&self.db, "relay_state", "checkpoint")?;
        let mut cursor: Option<String> = None;
        let mut head = String::new();
        let mut found = false;
        let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
        for page_index in 0..MAX_PAGES {
            let response = page(cursor.as_deref())?;
            let items = items_of(&response)?;
            if page_index == 0 {
                if let Some(first) = items.first() {
                    head = canonical_uuid(key(first, "id")?)?;
                }
            }
            // First run starts at the current head; historical records are not sent.
            let Some(previous) = previous.as_deref() else {
                found = true;
                break;
            };
            for item in items {
                let event_id = canonical_uuid(key(item, "id")?)?;
                if event_id == previous {
                    found = true;
                    break;
                }
                if let Some(body) = event_body(item, &self.project_id)? {
                    entries.push((event_id, body));
                }
            }
            if found {
                break;
            }
            match response.get("next_cursor") {
                None | Some(J::Null) => {
                    found = previous.is_empty();
                    break;
                }
                Some(J::Str(next)) => cursor = Some(next.clone()),
                Some(J::Int(next)) => cursor = Some(next.clone()),
                Some(_) => return Err(Fault::Type("invalid cursor".to_owned())),
            }
        }
        if !found {
            return Err(runtime(
                "Checkpoint unavailable or backlog exceeds scan limit; no checkpoint advanced",
            ));
        }
        let tx = self.db.unchecked_transaction()?;
        for (event_id, body) in entries.iter().rev() {
            tx.execute(
                "INSERT OR IGNORE INTO relay_queue(id,body) VALUES (?,?)",
                params![event_id, body],
            )?;
        }
        tx.execute(
            "INSERT INTO relay_state VALUES ('checkpoint',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [&head],
        )?;
        tx.commit()?;
        Ok(entries.len())
    }

    pub fn flush(&self, deliver: &mut dyn FnMut(&str, &[u8]) -> R<()>, limit: i64) -> R<usize> {
        let rows: Vec<(String, Vec<u8>)> = {
            let mut statement = self.db.prepare(
                "SELECT id, body FROM relay_queue WHERE delivered=0 ORDER BY seq LIMIT ?",
            )?;
            let mapped = statement.query_map([limit], |row| Ok((row.get(0)?, row.get(1)?)))?;
            mapped.collect::<Result<_, _>>()?
        };
        let mut count = 0;
        for (event_id, body) in &rows {
            // Acknowledge only after the HTTP delivery succeeded; retries can repeat an event ID.
            deliver(event_id, body)?;
            let tx = self.db.unchecked_transaction()?;
            tx.execute("UPDATE relay_queue SET delivered=1 WHERE id=?", [event_id])?;
            tx.commit()?;
            count += 1;
        }
        Ok(count)
    }
}

/// Platform-operated worker over the append-only, project-scoped integration event journal.
pub struct NativeWorker {
    db: Connection,
    project: String,
    replay: bool,
}

impl NativeWorker {
    pub fn new(db: Connection, project: &str, replay: bool) -> R<NativeWorker> {
        let project = canonical_uuid(&J::s(project))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS native_state(key TEXT PRIMARY KEY,value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS native_queue(
               sequence INTEGER PRIMARY KEY,id TEXT NOT NULL UNIQUE,body BLOB NOT NULL,delivered INTEGER NOT NULL DEFAULT 0);",
        )?;
        if let Some(existing) = read_value(&db, "native_state", "project")? {
            if existing != project {
                return Err(value("state belongs to another project"));
            }
        }
        {
            let tx = db.unchecked_transaction()?;
            tx.execute(
                "INSERT OR IGNORE INTO native_state VALUES('project',?)",
                [&project],
            )?;
            tx.commit()?;
        }
        Ok(NativeWorker {
            db,
            project,
            replay,
        })
    }

    pub fn poll(&self, page: &mut dyn FnMut(i64) -> R<J>) -> R<usize> {
        let row = read_value(&self.db, "native_state", "checkpoint")?;
        let after: i64 = match &row {
            Some(text) => text
                .trim()
                .parse()
                .map_err(|_| value("invalid checkpoint"))?,
            None => 0,
        };
        let response = page(after)?;
        let head = key(&response, "head_sequence")?
            .as_i64()
            .ok_or_else(|| value("invalid event journal or checkpoint"))?;
        let items = match key(&response, "items")? {
            J::Arr(items) if items.len() <= MAX_ITEMS => items,
            _ => return Err(value("invalid event journal or checkpoint")),
        };
        if head < after {
            return Err(value("invalid event journal or checkpoint"));
        }
        if row.is_none() && !self.replay {
            let tx = self.db.unchecked_transaction()?;
            tx.execute(
                "INSERT INTO native_state VALUES('checkpoint',?)",
                [head.to_string()],
            )?;
            tx.commit()?;
            return Ok(0);
        }
        let mut last = after;
        let mut entries: Vec<(i64, String, Vec<u8>)> = Vec::new();
        for event in items {
            let sequence = key(event, "sequence")?
                .as_i64()
                .filter(|seq| last < *seq && *seq <= head)
                .ok_or_else(|| value("non-monotonic event sequence"))?;
            last = sequence;
            let Some(J::Obj(mut fields)) = event_value(event, &self.project)? else {
                return Err(value("unknown journal event"));
            };
            let id = fields
                .iter()
                .find(|(name, _)| name == "id")
                .and_then(|(_, id)| id.as_str().map(str::to_owned))
                .ok_or_else(|| value("unknown journal event"))?;
            for (name, field) in fields.iter_mut() {
                if name == "schema" {
                    *field = J::s("openvietgis.integration.event.v1");
                }
            }
            fields.push(("sequence".to_owned(), J::i(sequence)));
            entries.push((sequence, id, compact_body(&J::Obj(fields))));
        }
        if response.get("next_after_sequence").and_then(J::as_i64) != Some(last) {
            if response.get("next_after_sequence").is_none() {
                return Err(Fault::Key("next_after_sequence".to_owned()));
            }
            return Err(value("invalid continuation"));
        }
        let tx = self.db.unchecked_transaction()?;
        for (sequence, id, body) in &entries {
            tx.execute(
                "INSERT OR IGNORE INTO native_queue(sequence,id,body) VALUES(?,?,?)",
                params![sequence, id, body],
            )?;
        }
        tx.execute(
            "INSERT INTO native_state VALUES('checkpoint',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [last.to_string()],
        )?;
        tx.commit()?;
        Ok(entries.len())
    }

    pub fn flush(&self, deliver: &mut dyn FnMut(&str, &[u8]) -> R<()>, limit: i64) -> R<usize> {
        let rows: Vec<(i64, String, Vec<u8>)> = {
            let mut statement = self.db.prepare(
                "SELECT sequence,id,body FROM native_queue WHERE delivered=0 ORDER BY sequence LIMIT ?",
            )?;
            let mapped =
                statement.query_map([limit], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            mapped.collect::<Result<_, _>>()?
        };
        for (sequence, event_id, body) in &rows {
            deliver(event_id, body)?;
            let tx = self.db.unchecked_transaction()?;
            tx.execute(
                "UPDATE native_queue SET delivered=1 WHERE sequence=?",
                [sequence],
            )?;
            tx.commit()?;
        }
        Ok(rows.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ovg_pyjson::parse;
    use std::cell::{Cell, RefCell};

    fn uid(n: u128) -> String {
        Uuid::from_u128(n).hyphenated().to_string()
    }

    fn item(seq: i64) -> J {
        parse(&format!(
            r#"{{"sequence":{seq},"id":"{}","event_kind":"changeset.committed","resource_type":"changeset","resource_id":"{}","revision_ref":"abc","created_at":"2026-11-23T00:00:00Z","actor_display":"PRIVATE"}}"#,
            uid(seq as u128),
            uid(seq as u128)
        ))
        .unwrap()
    }

    fn page_of(events: &RefCell<Vec<J>>, after: i64) -> J {
        let events = events.borrow();
        let selected: Vec<J> = events
            .iter()
            .filter(|e| e.get("sequence").and_then(J::as_i64).unwrap() > after)
            .take(2)
            .cloned()
            .collect();
        let head = events
            .last()
            .and_then(|e| e.get("sequence"))
            .and_then(J::as_i64)
            .unwrap();
        let next = selected
            .last()
            .and_then(|e| e.get("sequence"))
            .and_then(J::as_i64)
            .unwrap_or(after);
        J::obj(vec![
            ("items", J::Arr(selected)),
            ("head_sequence", J::i(head)),
            ("next_after_sequence", J::i(next)),
        ])
    }

    #[test]
    fn signature_is_prefixed_hmac_sha256_hex() {
        let value = signature(&[b'k'; 32], "1700000000", b"{\"a\":1}");
        assert!(value.starts_with("sha256="));
        assert_eq!(value.len(), "sha256=".len() + 64);
        assert_eq!(value, signature(&[b'k'; 32], "1700000000", b"{\"a\":1}"));
        assert_ne!(value, signature(&[b'k'; 32], "1700000001", b"{\"a\":1}"));
    }

    #[test]
    fn event_body_is_metadata_only_compact_and_sorted() {
        let body = event_body(&item(3), &uid(999)).unwrap().unwrap();
        let text = String::from_utf8(body).unwrap();
        assert_eq!(
            text,
            format!(
                "{{\"created_at\":\"2026-11-23T00:00:00Z\",\"id\":\"{0}\",\"project_id\":\"{1}\",\"resource_id\":\"{0}\",\"resource_type\":\"changeset\",\"revision\":\"abc\",\"schema\":\"openvietgis.activity.v1\",\"type\":\"changeset.committed\"}}",
                uid(3),
                uid(999)
            )
        );
        assert!(!text.contains("PRIVATE"));
        let other = parse(&format!(
            r#"{{"id":"{0}","event_kind":"project.deleted","resource_type":"x","resource_id":"{0}","created_at":"t"}}"#,
            uid(1)
        ))
        .unwrap();
        assert_eq!(event_body(&other, &uid(999)).unwrap(), None);
    }

    #[test]
    fn native_checkpoint_queue_retry_order() {
        let events = RefCell::new(vec![item(1)]);
        let sent: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let failure = Cell::new(false);
        let project = uid(999);
        let db = Connection::open_in_memory().unwrap();
        let worker = NativeWorker::new(db, &project, false).unwrap();
        let mut page = |after: i64| -> R<J> { Ok(page_of(&events, after)) };
        let mut deliver = |_: &str, body: &[u8]| -> R<()> {
            if failure.get() {
                return Err(Fault::Os("unavailable".to_owned()));
            }
            sent.borrow_mut()
                .push(String::from_utf8(body.to_vec()).unwrap());
            Ok(())
        };
        assert_eq!(worker.poll(&mut page).unwrap(), 0);
        events.borrow_mut().extend([item(3), item(6), item(9)]);
        assert_eq!(worker.poll(&mut page).unwrap(), 2);
        failure.set(true);
        assert!(matches!(worker.flush(&mut deliver, 100), Err(Fault::Os(_))));
        assert_eq!(worker.poll(&mut page).unwrap(), 1);
        failure.set(false);
        assert_eq!(worker.flush(&mut deliver, 100).unwrap(), 3);
        let sequences: Vec<i64> = sent
            .borrow()
            .iter()
            .map(|body| {
                parse(body)
                    .unwrap()
                    .get("sequence")
                    .and_then(J::as_i64)
                    .unwrap()
            })
            .collect();
        assert_eq!(sequences, vec![3, 6, 9]);
        assert!(sent
            .borrow()
            .iter()
            .all(|body| body.contains("openvietgis.integration.event.v1")));
        assert_eq!(worker.poll(&mut page).unwrap(), 0);
        assert_eq!(worker.flush(&mut deliver, 100).unwrap(), 0);
        assert!(!sent.borrow().join("").contains("PRIVATE"));
        events.replace(vec![item(1)]);
        assert!(matches!(worker.poll(&mut page), Err(Fault::Value(_))));
    }

    #[test]
    fn native_replay_sends_history_on_first_start() {
        let project = uid(999);
        let worker =
            NativeWorker::new(Connection::open_in_memory().unwrap(), &project, true).unwrap();
        let mut page = |after: i64| -> R<J> {
            let items = if after < 4 { vec![item(4)] } else { vec![] };
            Ok(J::obj(vec![
                ("items", J::Arr(items)),
                ("head_sequence", J::i(4)),
                ("next_after_sequence", J::i(4)),
            ]))
        };
        assert_eq!(worker.poll(&mut page).unwrap(), 1);
        let mut deliver = |_: &str, _: &[u8]| -> R<()> { Ok(()) };
        assert_eq!(worker.flush(&mut deliver, 100).unwrap(), 1);
    }

    #[test]
    fn native_state_cannot_be_reused_for_another_project() {
        let path = std::env::temp_dir().join(format!("ovg-webhook-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&path);
        NativeWorker::new(Connection::open(&path).unwrap(), &uid(1), false).unwrap();
        let other = NativeWorker::new(Connection::open(&path).unwrap(), &uid(2), false);
        assert!(matches!(other, Err(Fault::Value(_))));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn native_rejects_non_monotonic_sequences_and_bad_continuation() {
        let worker =
            NativeWorker::new(Connection::open_in_memory().unwrap(), &uid(9), true).unwrap();
        let mut backwards = |_: i64| -> R<J> {
            Ok(J::obj(vec![
                ("items", J::Arr(vec![item(5), item(4)])),
                ("head_sequence", J::i(5)),
                ("next_after_sequence", J::i(4)),
            ]))
        };
        assert!(matches!(worker.poll(&mut backwards), Err(Fault::Value(_))));
        let mut wrong_next = |_: i64| -> R<J> {
            Ok(J::obj(vec![
                ("items", J::Arr(vec![item(1)])),
                ("head_sequence", J::i(1)),
                ("next_after_sequence", J::i(7)),
            ]))
        };
        assert!(matches!(worker.poll(&mut wrong_next), Err(Fault::Value(_))));
    }

    fn activity(id: u128) -> J {
        parse(&format!(
            r#"{{"id":"{0}","event_kind":"review.approved","resource_type":"review","resource_id":"{0}","created_at":"t"}}"#,
            uid(id)
        ))
        .unwrap()
    }

    #[test]
    fn relay_starts_at_head_then_sends_only_new_activity_oldest_first() {
        let relay = Relay::new(Connection::open_in_memory().unwrap(), &uid(7)).unwrap();
        let feed = RefCell::new(vec![activity(2), activity(1)]);
        let mut page = |_: Option<&str>| -> R<J> {
            Ok(J::obj(vec![("items", J::Arr(feed.borrow().clone()))]))
        };
        assert_eq!(relay.poll(&mut page).unwrap(), 0);
        feed.replace(vec![activity(4), activity(3), activity(2), activity(1)]);
        assert_eq!(relay.poll(&mut page).unwrap(), 2);
        let sent: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let mut deliver = |id: &str, _: &[u8]| -> R<()> {
            sent.borrow_mut().push(id.to_owned());
            Ok(())
        };
        assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 2);
        assert_eq!(*sent.borrow(), vec![uid(3), uid(4)]);
        assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 0);
    }

    #[test]
    fn relay_refuses_to_advance_when_checkpoint_is_lost() {
        let relay = Relay::new(Connection::open_in_memory().unwrap(), &uid(7)).unwrap();
        let mut first =
            |_: Option<&str>| -> R<J> { Ok(J::obj(vec![("items", J::Arr(vec![activity(1)]))])) };
        assert_eq!(relay.poll(&mut first).unwrap(), 0);
        let mut unrelated =
            |_: Option<&str>| -> R<J> { Ok(J::obj(vec![("items", J::Arr(vec![activity(9)]))])) };
        assert!(matches!(relay.poll(&mut unrelated), Err(Fault::Runtime(_))));
    }
}
