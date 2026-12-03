//! Port of packages/plugin-sdk/test_native_webhook_worker.py and test_webhook_relay.py,
//! limited to the cases the in-crate tests (src/core.rs, src/net.rs) do not already cover.
//! UNVERIFIED: written without being compiled or run.
//!
//! Per Python test case:
//! - test_native_webhook_worker.test_checkpoint_queue_retry_order: in-crate
//!   `native_checkpoint_queue_retry_order` covers the single-worker flow; the *restart on
//!   the same state database* part is here (`native_worker_resumes_after_restart_...`).
//! - test_native_webhook_worker.test_deny_nonpublic_or_mixed_dns: in-crate
//!   `mixed_public_and_private_dns_answers_are_denied` only checks `is_err`; here the error
//!   class (ValueError) and the single-public-answer tuple are asserted.
//! - test_native_webhook_worker.test_replay: already covered at
//!   src/core.rs `native_replay_sends_history_on_first_start` (not repeated).
//! - test_webhook_relay.test_checkpoint_durable_queue_retry_and_redaction: here (paged
//!   feed, restart, retry, redaction); in-crate relay tests use one page and no restart.
//! - test_webhook_relay.test_signature_and_empty_initial_feed: here; in-crate
//!   `signature_is_prefixed_hmac_sha256_hex` does not compare with an independent HMAC.

use hmac::{Hmac, Mac};
use ovg_pyjson::{parse, J};
use ovg_webhook::core::{signature, NativeWorker, Relay};
use ovg_webhook::fault::{Fault, R};
use ovg_webhook::net::public_target;
use rusqlite::Connection;
use sha2::Sha256;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use uuid::Uuid;

fn uid(n: u128) -> String {
    Uuid::from_u128(n).hyphenated().to_string()
}

/// File-backed SQLite state so a "restart" reopens the same database.
fn db_path(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "ovg-webhook-parity-{}-{name}.sqlite",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    path
}

fn open(path: &PathBuf) -> Connection {
    Connection::open(path).expect("open state database")
}

// ------------------------------------------------------------- native worker

fn journal_item(seq: i64) -> J {
    parse(&format!(
        r#"{{"sequence":{seq},"id":"{id}","event_kind":"changeset.committed","resource_type":"changeset","resource_id":"{id}","revision_ref":"abc","created_at":"2026-11-23T00:00:00Z","actor_display":"PRIVATE"}}"#,
        id = uid(seq as u128)
    ))
    .unwrap()
}

/// The Python test's `page(after)`: at most two events after `after`.
fn journal_page(events: &RefCell<Vec<J>>, after: i64) -> J {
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
fn native_worker_resumes_after_restart_without_loss_or_duplicates() {
    let path = db_path("native");
    let project = uid(999);
    let events = RefCell::new(vec![journal_item(1)]);
    let sent: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let failure = Cell::new(false);
    let mut page = |after: i64| -> R<J> { Ok(journal_page(&events, after)) };
    let mut deliver = |_: &str, body: &[u8]| -> R<()> {
        if failure.get() {
            return Err(Fault::Os("unavailable".to_owned()));
        }
        sent.borrow_mut()
            .push(String::from_utf8(body.to_vec()).unwrap());
        Ok(())
    };

    let worker = NativeWorker::new(open(&path), &project, false).unwrap();
    assert_eq!(worker.poll(&mut page).unwrap(), 0);
    events
        .borrow_mut()
        .extend([journal_item(3), journal_item(6), journal_item(9)]);
    assert_eq!(worker.poll(&mut page).unwrap(), 2);
    failure.set(true);
    assert!(matches!(worker.flush(&mut deliver, 100), Err(Fault::Os(_))));
    assert!(sent.borrow().is_empty());
    drop(worker);

    // Restart on the same state database: the queued 3 and 6 are kept, the checkpoint
    // continues after 6.
    let worker = NativeWorker::new(open(&path), &project, false).unwrap();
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
    assert_eq!(worker.poll(&mut page).unwrap(), 0);
    assert_eq!(worker.flush(&mut deliver, 100).unwrap(), 0);
    assert!(!sent.borrow().join("").contains("PRIVATE"));

    // A journal that went backwards (head 1 < checkpoint 9) is a ValueError.
    events.replace(vec![journal_item(1)]);
    assert!(matches!(worker.poll(&mut page), Err(Fault::Value(_))));
    drop(worker);
    let _ = std::fs::remove_file(&path);
}

// ------------------------------------------------------------------ DNS / SSRF

fn resolver(answers: &'static [&'static str]) -> impl Fn(&str) -> std::io::Result<Vec<IpAddr>> {
    move |_| Ok(answers.iter().map(|ip| ip.parse().unwrap()).collect())
}

#[test]
fn mixed_dns_is_a_value_error_and_single_public_answer_is_pinned() {
    let mixed = resolver(&["8.8.8.8", "127.0.0.1"]);
    assert!(matches!(
        public_target("https://webhooks.example.com/events", &mixed),
        Err(Fault::Value(_))
    ));
    let public = resolver(&["8.8.8.8"]);
    let (host, ip, path) = public_target("https://webhooks.example.com/events", &public).unwrap();
    assert_eq!(
        (host.as_str(), ip.to_string().as_str(), path.as_str()),
        ("webhooks.example.com", "8.8.8.8", "/events")
    );
}

// ----------------------------------------------------------------------- relay

fn activity(n: u128) -> J {
    parse(&format!(
        r#"{{"id":"{id}","event_kind":"changeset.committed","resource_type":"changeset","resource_id":"{id}","revision_ref":"abc","created_at":"2026-11-23T00:00:00Z","actor_display":"PRIVATE","metadata":{{"secret":"PRIVATE"}}}}"#,
        id = uid(n)
    ))
    .unwrap()
}

fn feed_page(items: Vec<J>, next_cursor: Option<&str>) -> J {
    J::obj(vec![
        ("items", J::Arr(items)),
        (
            "next_cursor",
            next_cursor.map_or(J::Null, |cursor| J::s(cursor)),
        ),
    ])
}

#[test]
fn relay_checkpoint_durable_queue_retry_and_redaction() {
    let path = db_path("relay");
    let project = uid(999);
    // Python `pages` dict: cursor (None for the first page) -> page.
    let pages: RefCell<HashMap<Option<String>, J>> = RefCell::new(HashMap::new());
    pages
        .borrow_mut()
        .insert(None, feed_page(vec![activity(1)], None));
    let sent: RefCell<Vec<(String, Vec<u8>)>> = RefCell::new(Vec::new());
    let fail = Cell::new(false);
    let mut page = |cursor: Option<&str>| -> R<J> {
        pages
            .borrow()
            .get(&cursor.map(str::to_owned))
            .cloned()
            .ok_or_else(|| Fault::Key("page".to_owned()))
    };
    let mut deliver = |event_id: &str, body: &[u8]| -> R<()> {
        if fail.get() {
            return Err(Fault::Os("fixture outage".to_owned()));
        }
        sent.borrow_mut().push((event_id.to_owned(), body.to_vec()));
        Ok(())
    };

    let relay = Relay::new(open(&path), &project).unwrap();
    assert_eq!(relay.poll(&mut page).unwrap(), 0);
    assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 0);
    pages.borrow_mut().insert(
        None,
        feed_page(vec![activity(4), activity(3)], Some("next")),
    );
    pages.borrow_mut().insert(
        Some("next".to_owned()),
        feed_page(vec![activity(2), activity(1)], None),
    );
    assert_eq!(relay.poll(&mut page).unwrap(), 3);
    fail.set(true);
    assert!(matches!(relay.flush(&mut deliver, 100), Err(Fault::Os(_))));
    drop(relay);

    // Restart and recover without duplicating queued entries.
    let relay = Relay::new(open(&path), &project).unwrap();
    assert_eq!(relay.poll(&mut page).unwrap(), 0);
    fail.set(false);
    assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 3);
    let ids: Vec<String> = sent.borrow().iter().map(|(id, _)| id.clone()).collect();
    assert_eq!(ids, vec![uid(2), uid(3), uid(4)]);
    for (_, body) in sent.borrow().iter() {
        let text = String::from_utf8(body.clone()).unwrap();
        assert!(!text.contains("PRIVATE"), "{text}");
        assert!(parse(&text).unwrap().get("metadata").is_none());
    }
    assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 0);

    // The checkpoint (event 4) is gone from the feed: refuse to advance (RuntimeError).
    pages
        .borrow_mut()
        .insert(None, feed_page(vec![activity(6)], None));
    assert!(matches!(relay.poll(&mut page), Err(Fault::Runtime(_))));
    assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 0);
    drop(relay);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn signature_matches_independent_hmac_and_empty_initial_feed_is_tolerated() {
    let mut mac = Hmac::<Sha256>::new_from_slice(b"key").unwrap();
    mac.update(b"123.{}");
    let expected: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        signature(b"key", "123", b"{}"),
        format!("sha256={expected}")
    );

    let relay = Relay::new(Connection::open_in_memory().unwrap(), &uid(999)).unwrap();
    let feed: RefCell<J> = RefCell::new(feed_page(vec![], None));
    let mut page = |_: Option<&str>| -> R<J> { Ok(feed.borrow().clone()) };
    assert_eq!(relay.poll(&mut page).unwrap(), 0);
    feed.replace(feed_page(vec![activity(1)], None));
    assert_eq!(relay.poll(&mut page).unwrap(), 1);
    let sent: RefCell<usize> = RefCell::new(0);
    let mut deliver = |_: &str, _: &[u8]| -> R<()> {
        *sent.borrow_mut() += 1;
        Ok(())
    };
    assert_eq!(relay.flush(&mut deliver, 100).unwrap(), 1);
    assert_eq!(*sent.borrow(), 1);
}
