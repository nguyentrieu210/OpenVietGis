use ed25519_dalek::{Signer, SigningKey};
use ovg_desktop_managed_host::{Coordinator, Error, HostClock, HumanTransport, Response, Route};
use ovg_managed_mobile::{
    lease::{Claims, Clock, Lease},
    sync::{Bootstrap, Change, Commit, Delta, Feature, Receipt},
    Scope,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use uuid::Uuid;
use zeroize::Zeroizing;
#[derive(Clone)]
struct Time(Rc<RefCell<Clock>>);
impl HostClock for Time {
    fn now(&self) -> Result<Clock, Error> {
        Ok(self.0.borrow().clone())
    }
}
#[derive(Default)]
struct Server {
    posts: usize,
    closed: usize,
    epoch: i64,
    receipt: Option<Receipt>,
    responses: VecDeque<(u16, Vec<u8>)>,
    delta: Option<Delta>,
    wrong_origin: bool,
    revoked: bool,
    /// Changes the server while a commit is in flight (revocation, lost edit right, outage).
    on_commit: Option<fn(&mut Server)>,
    /// Edit right withdrawn without a new permission epoch (role change, archived project).
    viewer: bool,
    session_down: bool,
    bodies: Vec<Vec<u8>>,
}
struct Transport {
    scope: Scope,
    server: Rc<RefCell<Server>>,
}
impl HumanTransport for Transport {
    fn scope(&self) -> &Scope {
        &self.scope
    }
    fn close(&mut self) {
        self.server.borrow_mut().closed += 1;
    }
    fn request(&mut self, r: &Route, body: Option<&[u8]>) -> Result<Response, Error> {
        let mut s = self.server.borrow_mut();
        let mut url = r.url(&self.scope)?;
        let (status, bytes) = match r {
            Route::Session => {
                if s.session_down {
                    (503, vec![])
                } else {
                    (200,serde_json::to_vec(&json!({"id":self.scope.session,"organization_id":self.scope.organization,"project_id":self.scope.project,"actor_id":self.scope.subject,"actor_type":"human","mode":"managed","state":if s.revoked{"revoked"}else{"active"},"revoked_at":null,"permission_epoch":s.epoch,"capabilities":{"can_read":true,"can_edit":(!s.viewer),"can_delete":false}})).unwrap())
                }
            }
            Route::Delta(start) => {
                let d = s.delta.clone().unwrap_or(Delta {
                    reset_required: false,
                    next_cursor: *start,
                    permission_epoch: s.epoch,
                    has_more: false,
                    changes: vec![],
                });
                (200, serde_json::to_vec(&d).unwrap())
            }
            Route::Commit => {
                s.posts += 1;
                s.bodies.push(body.unwrap().to_vec());
                if let Some(change) = s.on_commit {
                    change(&mut s);
                }
                if let Some(r) = s.responses.pop_front() {
                    r
                } else {
                    return Err(Error::Offline);
                }
            }
            Route::HistoricalReceipt | Route::HistoricalPrepare => (404, vec![]),
            Route::Receipt(_) => match &s.receipt {
                Some(r) => (200, serde_json::to_vec(r).unwrap()),
                None => (404, vec![]),
            },
        };
        if s.wrong_origin {
            url = url::Url::parse("https://other.invalid/").unwrap()
        }
        Ok(Response {
            status,
            final_url: url,
            content_type: "application/json".into(),
            bytes,
        })
    }
}
struct Fixture {
    scope: Scope,
    layer: Uuid,
    source: Uuid,
    bytes: Vec<u8>,
    time: Time,
    server: Rc<RefCell<Server>>,
}
impl Fixture {
    fn new() -> Self {
        let scope = Scope {
            origin: "https://gis.example.invalid".into(),
            issuer: "fixture".into(),
            subject: Uuid::new_v4(),
            organization: Uuid::new_v4(),
            project: Uuid::new_v4(),
            device: Uuid::new_v4(),
            session: Uuid::new_v4(),
        };
        let layer = Uuid::new_v4();
        let source = Uuid::new_v4();
        let bytes = serde_json::to_vec(&[Bootstrap {
            layer_id: layer,
            source_id: source,
            content_revision: "a".repeat(64),
            schema_revision: "b".repeat(64),
            cursor: 10,
            permission_epoch: 1,
            cacheable: true,
            features: vec![Feature {
                feature_id: "f1".into(),
                geometry: json!({"type":"Point","coordinates":[106.,11.]}),
                properties: json!({"name":"protected-fixture"}),
                content_revision: "a".repeat(64),
            }],
            has_more: false,
            next_offset: None,
        }])
        .unwrap();
        Self {
            scope,
            layer,
            source,
            bytes,
            time: Time(Rc::new(RefCell::new(Clock {
                boot_id: "process".into(),
                monotonic_ms: 100,
                wall_ms: 1700000000000,
            }))),
            server: Rc::new(RefCell::new(Server {
                epoch: 1,
                ..Default::default()
            })),
        }
    }
    fn open(&self, p: &std::path::Path) -> Coordinator<Transport, Time> {
        let key = SigningKey::from_bytes(&[7; 32]);
        let c = Claims {
            version: 1,
            scope: self.scope.clone(),
            key_id: "fixture".into(),
            package_digest: format!("{:x}", Sha256::digest(&self.bytes)),
            permission_epoch: 1,
            issued_ms: 1000,
            expires_ms: 60000,
            can_edit: true,
            can_create: false,
            can_delete: false,
            can_export: false,
        };
        let b = serde_json::to_vec(&c).unwrap();
        let l = Lease::verify(
            &b,
            &key.sign(&b).to_bytes(),
            &key.verifying_key(),
            "fixture",
            &self.scope,
            2000,
            self.time.now().unwrap(),
        )
        .unwrap();
        Coordinator::open(
            p,
            Zeroizing::new([9; 32]),
            l,
            Transport {
                scope: self.scope.clone(),
                server: self.server.clone(),
            },
            self.time.clone(),
            self.scope.clone(),
        )
        .unwrap()
    }
    fn op(&self, id: &str) -> Commit {
        Commit {
            session_id: self.scope.session,
            source_id: self.source,
            base_content_revision: "a".repeat(64),
            base_schema_revision: Some("b".repeat(64)),
            operation_id: id.into(),
            allow_deletes: false,
            operations: vec![
                json!({"op_type":"update","feature_id":"f1","properties":{"name":"edited"}}),
            ],
        }
    }
    fn receipt(&self, id: &str) -> Receipt {
        Receipt {
            status: "accepted".into(),
            operation_id: id.into(),
            source_id: self.source,
            resulting_content_revision: "c".repeat(64),
            event_cursor: 14,
            changeset_id: Uuid::new_v4(),
            operation_count: 1,
        }
    }
}
#[test]
fn lost_ack_restart_receipt_without_resend() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("managed.db");
    let mut h = f.open(&p);
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("op-1")).unwrap();
    assert_eq!(h.send("op-1"), Err(Error::Unknown));
    assert_eq!(h.operation_state("op-1").unwrap(), "unknown");
    drop(h);
    let mut h = f.open(&p);
    assert_eq!(h.recover("op-1"), Err(Error::Unknown));
    assert_eq!(h.send("op-1"), Err(Error::Unknown));
    assert_eq!(f.server.borrow().posts, 1);
    f.server.borrow_mut().receipt = Some(f.receipt("op-1"));
    h.recover("op-1").unwrap();
    h.recover("op-1").unwrap();
    assert_eq!(h.operation_state("op-1").unwrap(), "acknowledged");
    assert_eq!(f.server.borrow().posts, 1);
}
#[test]
fn current_delta_conflict_blocks_upload_and_revocation_locks() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("op-2")).unwrap();
    f.server.borrow_mut().delta = Some(Delta {
        reset_required: false,
        next_cursor: 14,
        permission_epoch: 1,
        has_more: false,
        changes: vec![Change {
            cursor: 14,
            layer_id: f.layer,
            source_id: f.source,
            content_revision: "c".repeat(64),
            upserts: vec![],
            removals: vec!["f1".into()],
            changeset_id: None,
            coalesced_changesets: None,
        }],
    });
    assert_eq!(h.send("op-2"), Err(Error::Conflict));
    assert_eq!(f.server.borrow().posts, 0);
    assert!(h.feature(f.layer, "f1").unwrap().is_none());
    f.server.borrow_mut().revoked = true;
    assert_eq!(h.pull(), Err(Error::Locked));
    assert!(h.feature(f.layer, "f1").is_err());
    assert_eq!(f.server.borrow().closed, 1);
}
#[test]
fn route_scope_and_expired_lease_fail_closed() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    let u = Route::Delta(10).url(&f.scope).unwrap();
    assert!(u.as_str().contains(&f.scope.project.to_string()));
    assert!(u.as_str().contains(&f.scope.session.to_string()));
    for id in ["..", "x/y", "field-sync-x", "x?y"] {
        assert!(Route::Receipt(id.into()).url(&f.scope).is_err())
    }
    f.time.0.borrow_mut().monotonic_ms += 60000;
    assert!(h.feature(f.layer, "f1").is_err());
    assert_eq!(f.server.borrow().closed, 1);
}
#[test]
fn redirect_and_wrong_receipt_refused() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("op-3")).unwrap();
    let r = f.receipt("different");
    f.server
        .borrow_mut()
        .responses
        .push_back((201, serde_json::to_vec(&r).unwrap()));
    assert_eq!(h.send("op-3"), Err(Error::Unknown));
    assert_eq!(h.operation_state("op-3").unwrap(), "unknown");
    f.server.borrow_mut().wrong_origin = true;
    assert_eq!(h.recover("op-3"), Err(Error::Locked));
    assert!(h.feature(f.layer, "f1").is_err());
}

#[test]
fn desktop_commit_budget_rejects_before_durable_queue() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    let mut large = f.op("too-large");
    large.operations[0]["properties"]["name"] = serde_json::Value::String("x".repeat(65536));
    assert_eq!(h.enqueue(&large), Err(Error::Invalid));
    let mut many = f.op("too-many");
    many.operations = vec![many.operations[0].clone(); 17];
    assert_eq!(h.enqueue(&many), Err(Error::Invalid));
    assert!(h.outbox_status(None, 50).unwrap().is_empty());
    assert!(h.feature(f.layer, "f1").unwrap().is_some());
    assert_eq!(f.server.borrow().posts, 0);
}
#[test]
fn web_edit_on_a_layer_outside_the_snapshot_neither_locks_nor_flags_the_queue() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("mine")).unwrap();
    f.server.borrow_mut().delta = Some(Delta {
        reset_required: false,
        next_cursor: 11,
        permission_epoch: 1,
        has_more: false,
        changes: vec![Change {
            cursor: 11,
            layer_id: Uuid::new_v4(),
            source_id: Uuid::new_v4(),
            content_revision: "d".repeat(64),
            upserts: vec![],
            removals: vec!["f9".into()],
            changeset_id: Some(Uuid::new_v4()),
            coalesced_changesets: Some(1),
        }],
    });
    assert_eq!(h.pull(), Ok(false));
    assert_eq!(h.operation_state("mine").unwrap(), "queued");
    assert!(h.feature(f.layer, "f1").unwrap().is_some());
    assert_eq!(f.server.borrow().closed, 0);
}
#[test]
fn business_rule_refusal_rejects_the_intent_and_only_a_lost_session_locks() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("managed.db");
    let mut h = f.open(&p);
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("read-only")).unwrap();
    // The Desktop route strips the rule code (read-only source, GIS scope): a bare 403 on the commit.
    f.server.borrow_mut().responses.push_back((403, vec![]));
    assert_eq!(h.send("read-only"), Err(Error::Conflict));
    assert_eq!(h.operation_state("read-only").unwrap(), "conflict");
    assert!(h.feature(f.layer, "f1").unwrap().is_some());
    assert_eq!(f.server.borrow().closed, 0);
    h.discard("read-only").unwrap();
    // The same reply when the session really went away still locks the workspace.
    h.enqueue(&f.op("revoked")).unwrap();
    {
        let mut s = f.server.borrow_mut();
        s.responses.push_back((403, vec![]));
        s.on_commit = Some(|s| s.revoked = true);
    }
    assert_eq!(h.send("revoked"), Err(Error::Locked));
    assert!(h.feature(f.layer, "f1").is_err());
    assert_eq!(f.server.borrow().closed, 1);
    // Never a conflict: the refused intent reopens as unknown, for the receipt or fence check after a fresh login.
    drop(h);
    let state = f.open(&p).operation_state("revoked").unwrap();
    assert_eq!(state, "unknown");
}
/// Send one intent whose commit is refused (403) while `on_commit` changes the server. Returns the send result,
/// how often the transport was closed, and the intent's state after reopening the store.
fn refused_commit(on_commit: fn(&mut Server)) -> (Result<(), Error>, usize, String) {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("managed.db");
    let mut h = f.open(&p);
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("refused")).unwrap();
    {
        let mut s = f.server.borrow_mut();
        s.responses.push_back((403, vec![]));
        s.on_commit = Some(on_commit);
    }
    let sent = h.send("refused");
    let closed = f.server.borrow().closed;
    drop(h);
    let state = f.open(&p).operation_state("refused").unwrap();
    (sent, closed, state)
}
#[test]
fn commit_refusal_after_losing_edit_rights_locks_and_an_unverified_one_stays_unknown() {
    // A role change or an archived project keeps the permission epoch: only can_edit shows the lost right.
    assert_eq!(
        refused_commit(|s| s.viewer = true),
        (Err(Error::Locked), 1, "unknown".to_string())
    );
    // Without a session answer the refusal proves nothing either way: no lock and no conflict.
    assert_eq!(
        refused_commit(|s| s.session_down = true),
        (Err(Error::Unknown), 0, "unknown".to_string())
    );
}
#[test]
fn uncertain_intent_is_resent_as_the_same_operation_until_the_server_decides() {
    let f = Fixture::new();
    let d = tempfile::tempdir().unwrap();
    let mut h = f.open(&d.path().join("managed.db"));
    h.install_signed_snapshot(&f.bytes).unwrap();
    h.enqueue(&f.op("lost")).unwrap();
    assert_eq!(h.resend("lost"), Err(Error::Conflict), "never sent");
    assert_eq!(h.send("lost"), Err(Error::Unknown));
    assert_eq!(h.recover("lost"), Err(Error::Unknown));
    // The server replays an identical (operation, digest, actor) commit instead of applying it twice.
    let receipt = f.receipt("lost");
    f.server
        .borrow_mut()
        .responses
        .push_back((200, serde_json::to_vec(&receipt).unwrap()));
    h.resend("lost").unwrap();
    assert_eq!(h.operation_state("lost").unwrap(), "acknowledged");
    assert_eq!(h.resend("lost"), Err(Error::Conflict), "settled");
    {
        let s = f.server.borrow();
        assert_eq!(s.posts, 2);
        assert_eq!(s.bodies[0], s.bodies[1], "same bytes, same operation ID");
    }
    // A resend refused before the replay lookup proves nothing; a 409 proves it never landed.
    h.enqueue(&f.op("stale")).unwrap();
    assert_eq!(h.send("stale"), Err(Error::Unknown));
    f.server.borrow_mut().responses.push_back((403, vec![]));
    assert_eq!(h.resend("stale"), Err(Error::Unknown));
    assert_eq!(h.operation_state("stale").unwrap(), "unknown");
    f.server.borrow_mut().responses.push_back((409, vec![]));
    assert_eq!(h.resend("stale"), Err(Error::Conflict));
    assert_eq!(h.operation_state("stale").unwrap(), "conflict");
    assert_eq!(f.server.borrow().closed, 0);
}
