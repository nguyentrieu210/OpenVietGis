//! Real SQLCipher data-plane tests. Transport deliberately has no network.
use ed25519_dalek::{Signer, SigningKey};
use ovg_desktop_managed_host::{
    ipc::{
        BoundWorkspace, Command, Data, Edit, Geometry, Handler, Intent, OperationState, SyncPhase,
    },
    Coordinator, Error, HostClock, HumanTransport, Response, Route,
};
use ovg_managed_mobile::{
    lease::{Claims, Clock, Lease},
    sync::{Bootstrap, Commit, Feature, Receipt},
    Scope,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    io::{Cursor, Write},
    path::Path,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use uuid::Uuid;
use zeroize::Zeroizing;
#[derive(Clone)]
struct Time(Rc<Cell<u64>>);
impl HostClock for Time {
    fn now(&self) -> Result<Clock, Error> {
        Ok(Clock {
            boot_id: "ipc-test-boot".into(),
            monotonic_ms: self.0.get(),
            wall_ms: 1_700_000_000_000 + self.0.get() as i64,
        })
    }
}
#[derive(Default)]
struct MockServer {
    online: Cell<bool>,
    deny_session: Cell<bool>,
    session_status: Cell<Option<u16>>,
    posts: Cell<usize>,
    receipt_reads: Cell<usize>,
    receipt: RefCell<Option<Receipt>>,
    delta: RefCell<Option<serde_json::Value>>,
}
struct Offline {
    scope: Scope,
    active: Arc<AtomicBool>,
    network_attempts: Rc<Cell<usize>>,
    server: Rc<MockServer>,
}
impl HumanTransport for Offline {
    fn scope(&self) -> &Scope {
        &self.scope
    }
    fn request(&mut self, route: &Route, body: Option<&[u8]>) -> Result<Response, Error> {
        self.network_attempts.set(self.network_attempts.get() + 1);
        if !self.server.online.get() {
            return Err(Error::Offline);
        }
        if matches!(route, Route::Session) && self.server.deny_session.get() {
            return Ok(Response {
                status: 403,
                final_url: route.url(&self.scope)?,
                content_type: String::new(),
                bytes: vec![],
            });
        }
        if matches!(route, Route::Session) {
            if let Some(status) = self.server.session_status.get() {
                return Ok(Response {
                    status,
                    final_url: route.url(&self.scope)?,
                    content_type: "application/json".into(),
                    bytes: vec![],
                });
            }
        }
        let value = match route {
            Route::Session => json!({
                "id":self.scope.session,"organization_id":self.scope.organization,
                "project_id":self.scope.project,"actor_id":self.scope.subject,
                "actor_type":"human","mode":"managed","state":"active","revoked_at":null,
                "permission_epoch":1,"capabilities":{"can_read":true,"can_edit":true,"can_delete":false}
            }),
            Route::Delta(cursor) => self.server.delta.borrow().clone().unwrap_or_else(|| {
                json!({
                    "reset_required":false,"next_cursor":cursor,"permission_epoch":1,
                    "has_more":false,"changes":[]
                })
            }),
            Route::HistoricalReceipt => return Err(Error::Offline),
            Route::HistoricalPrepare => {
                let c: Commit = serde_json::from_slice(body.unwrap()).unwrap();
                assert_ne!(c.session_id, self.scope.session);
                json!({"status":"not_applied","operation_id":c.operation_id,"previous_session":c.session_id,
                    "source_id":c.source_id,"permission_epoch":1,"request_sha256":"d".repeat(64)})
            }
            Route::Commit => {
                self.server.posts.set(self.server.posts.get() + 1);
                let commit: Commit = serde_json::from_slice(body.unwrap()).unwrap();
                *self.server.receipt.borrow_mut() = Some(Receipt {
                    status: "accepted".into(),
                    operation_id: commit.operation_id,
                    source_id: commit.source_id,
                    resulting_content_revision: "c".repeat(64),
                    event_cursor: 11,
                    changeset_id: Uuid::from_u128(20),
                    operation_count: commit.operations.len() as u32,
                });
                return Err(Error::Offline); // Server applied it; acknowledgement was lost.
            }
            Route::Receipt(id) => {
                self.server
                    .receipt_reads
                    .set(self.server.receipt_reads.get() + 1);
                let receipt = self.server.receipt.borrow();
                let Some(receipt) = receipt.as_ref() else {
                    return Ok(Response {
                        status: 404,
                        final_url: route.url(&self.scope)?,
                        content_type: "application/json".into(),
                        bytes: vec![],
                    });
                };
                assert_eq!(&receipt.operation_id, id);
                serde_json::to_value(receipt).unwrap()
            }
        };
        Ok(Response {
            status: 200,
            final_url: route.url(&self.scope)?,
            content_type: "application/json".into(),
            bytes: serde_json::to_vec(&value).unwrap(),
        })
    }
    fn close(&mut self) {}
    fn invalidate(&mut self) {
        self.active.store(false, Ordering::Release);
    }
    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}
struct Fixture {
    scope: Scope,
    layer: Uuid,
    source: Uuid,
    snapshot: Vec<u8>,
    time: Time,
    active: Arc<AtomicBool>,
    network_attempts: Rc<Cell<usize>>,
    server: Rc<MockServer>,
}
impl Fixture {
    fn new() -> Self {
        let scope = Scope {
            origin: "https://ipc.example.invalid".into(),
            issuer: "https://ipc.example.invalid".into(),
            subject: Uuid::from_u128(1),
            organization: Uuid::from_u128(2),
            project: Uuid::from_u128(3),
            device: Uuid::from_u128(4),
            session: Uuid::from_u128(5),
        };
        let layer = Uuid::from_u128(6);
        let source = Uuid::from_u128(7);
        let snapshot = serde_json::to_vec(&[Bootstrap {
            layer_id: layer,
            source_id: source,
            content_revision: "a".repeat(64),
            schema_revision: "b".repeat(64),
            cursor: 10,
            permission_epoch: 1,
            cacheable: true,
            features: vec![Feature {
                feature_id: "f1".into(),
                geometry: json!({"type":"Point","coordinates":[106.65,10.75]}),
                properties: json!({"name":"Mốc khảo sát đã bảo vệ"}),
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
            snapshot,
            time: Time(Rc::new(Cell::new(100))),
            active: Arc::new(AtomicBool::new(true)),
            network_attempts: Rc::new(Cell::new(0)),
            server: Rc::new(MockServer::default()),
        }
    }
    fn open(&self, path: &Path, install: bool) -> Result<BoundWorkspace<Offline, Time>, Error> {
        BoundWorkspace::new(self.open_coordinator(path, install)?, &[self.layer])
    }
    fn lease(&self) -> Lease {
        let key = SigningKey::from_bytes(&[31; 32]);
        let claims = Claims {
            version: 1,
            scope: self.scope.clone(),
            key_id: "ipc-test".into(),
            package_digest: format!("{:x}", Sha256::digest(&self.snapshot)),
            permission_epoch: 1,
            issued_ms: 1000,
            expires_ms: 60000,
            can_edit: true,
            can_create: false,
            can_delete: false,
            can_export: false,
        };
        let payload = serde_json::to_vec(&claims).unwrap();
        let anchor = Clock {
            boot_id: "ipc-test-boot".into(),
            monotonic_ms: 100,
            wall_ms: 1_700_000_000_100,
        };
        Lease::verify(
            &payload,
            &key.sign(&payload).to_bytes(),
            &key.verifying_key(),
            "ipc-test",
            &self.scope,
            1000,
            anchor,
        )
        .unwrap()
    }
    fn open_coordinator(
        &self,
        path: &Path,
        install: bool,
    ) -> Result<Coordinator<Offline, Time>, Error> {
        let lease = self.lease();
        let mut coordinator = Coordinator::open(
            path,
            Zeroizing::new([29; 32]),
            lease,
            Offline {
                scope: self.scope.clone(),
                active: self.active.clone(),
                network_attempts: self.network_attempts.clone(),
                server: self.server.clone(),
            },
            self.time.clone(),
            self.scope.clone(),
        )?;
        if install {
            coordinator.install_signed_snapshot(&self.snapshot)?;
        }
        Ok(coordinator)
    }
    fn edit(&self, operation: Uuid) -> Intent {
        Intent {
            operation,
            layer: self.layer,
            base_content_revision: "a".repeat(64),
            base_schema_revision: "b".repeat(64),
            edits: vec![Edit::Update {
                feature_id: "f1".into(),
                geometry: Some(Geometry::Point {
                    coordinates: vec![106.7, 10.8],
                }),
                properties: Some(
                    json!({"name":"Giữ bản nháp qua tiến trình"})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            }],
        }
    }
}
#[test]
fn ipc_bound_workspace_preserves_offline_intent_scope_and_encrypted_reopen() {
    let fixture = Fixture::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("managed.db");
    let mut workspace = fixture.open(&path, true).unwrap();
    let operation = Uuid::from_u128(10);
    for _ in 0..2 {
        assert!(matches!(
            workspace.dispatch(Command::Queue {intent:fixture.edit(operation)}),
            Ok(Data::Queued {operation:op}) if op == operation
        ));
    }
    let items = match workspace
        .dispatch(Command::Outbox {
            after: None,
            limit: 100,
        })
        .unwrap()
    {
        Data::Outbox { items } => items,
        _ => panic!("wrong reply"),
    };
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].operation, operation);
    assert_eq!(items[0].source, fixture.source);
    assert_eq!(items[0].state, OperationState::Queued);
    let mut different = fixture.edit(operation);
    different.edits = vec![Edit::Update {
        feature_id: "f1".into(),
        geometry: None,
        properties: Some(
            json!({"name":"changed immutable bytes"})
                .as_object()
                .unwrap()
                .clone(),
        ),
    }];
    assert!(matches!(
        workspace.dispatch(Command::Queue { intent: different }),
        Err(Error::Conflict)
    ));
    let mut stale = fixture.edit(Uuid::from_u128(11));
    stale.base_content_revision = "c".repeat(64);
    assert!(matches!(
        workspace.dispatch(Command::Queue { intent: stale }),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        workspace.dispatch(Command::Feature {
            layer: Uuid::from_u128(999),
            feature: "f1".into()
        }),
        Err(Error::Locked)
    ));
    assert!(matches!(
        workspace.dispatch(Command::Feature {
            layer: fixture.layer,
            feature: "f1".into()
        }),
        Ok(Data::Feature { feature: Some(_) })
    ));
    workspace.dispatch(Command::Close {}).unwrap();
    assert!(fixture.active.load(Ordering::Acquire));
    assert!(matches!(
        workspace.dispatch(Command::Status {}),
        Err(Error::Locked)
    ));
    drop(workspace);
    let bytes = std::fs::read(&path).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"));
    assert!(!String::from_utf8_lossy(&bytes).contains("Giữ bản nháp"));
    let mut reopened = fixture.open(&path, false).unwrap();
    let value =
        serde_json::to_value(reopened.dispatch(Command::Inspect { operation }).unwrap()).unwrap();
    assert_eq!(value["intent"]["operation"], operation.to_string());
    assert_eq!(
        value["intent"]["edits"][0]["properties"]["name"],
        "Giữ bản nháp qua tiến trình"
    );
    assert_eq!(
        value["intent"]["edits"][0]["geometry"]["coordinates"],
        json!([106.7, 10.8])
    );
    assert_eq!(value["intent"]["state"], "queued");
    assert!(value.to_string().find("session_id").is_none());
    assert_eq!(fixture.network_attempts.get(), 0);
}
#[test]
fn ipc_lock_and_expired_lease_block_reads_and_preflight_does_not_send() {
    let fixture = Fixture::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("managed.db");
    let mut workspace = fixture.open(&path, true).unwrap();
    let operation = Uuid::from_u128(12);
    workspace
        .dispatch(Command::Queue {
            intent: fixture.edit(operation),
        })
        .unwrap();
    // A connection failure during preflight has no write and stays queued.
    assert!(matches!(
        workspace.dispatch(Command::Send { operation }),
        Err(Error::Offline)
    ));
    assert!(matches!(
        workspace.dispatch(Command::State { operation }),
        Ok(Data::State {
            state: OperationState::Queued,
            ..
        })
    ));
    assert_eq!(fixture.network_attempts.get(), 1);
    fixture.time.0.set(60_100);
    assert!(matches!(
        workspace.dispatch(Command::Feature {
            layer: fixture.layer,
            feature: "f1".into()
        }),
        Err(Error::Locked)
    ));
    assert!(!fixture.active.load(Ordering::Acquire));
    assert!(matches!(fixture.open(&path, false), Err(Error::Locked)));
    let fixture = Fixture::new();
    let path2 = directory.path().join("managed2.db");
    let mut workspace = fixture.open(&path2, true).unwrap();
    workspace.dispatch(Command::Lock {}).unwrap();
    assert!(!fixture.active.load(Ordering::Acquire));
    assert!(matches!(fixture.open(&path2, false), Err(Error::Locked)));
}

#[test]
fn unlink_refuses_unresolved_work_then_revokes_and_locks_without_deleting_data() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("managed.db");
    let mut w = f.open(&path, true).unwrap();
    let operation = Uuid::from_u128(60);
    w.dispatch(Command::Queue {
        intent: f.edit(operation),
    })
    .unwrap();
    // A queued edit blocks Unlink; the refusal is typed, local only and leaves the workspace usable.
    assert!(matches!(
        w.dispatch(Command::Unlink {}),
        Err(Error::UnlinkBlocked)
    ));
    assert_eq!(f.network_attempts.get(), 0);
    assert!(f.active.load(Ordering::Acquire));
    assert!(matches!(w.dispatch(Command::Status {}), Ok(Data::Status { .. })));
    // An explicit discard resolves it; only then does Unlink revoke the OS authority and lock.
    w.dispatch(Command::Discard { operation }).unwrap();
    assert!(matches!(w.dispatch(Command::Unlink {}), Ok(Data::Closed {})));
    assert!(!f.active.load(Ordering::Acquire));
    assert_eq!(f.network_attempts.get(), 0);
    assert!(matches!(w.dispatch(Command::Status {}), Err(Error::Locked)));
    assert!(matches!(w.dispatch(Command::Unlink {}), Err(Error::Locked)));
    // Nothing was deleted: the encrypted store is still on disk, but it cannot be reopened.
    assert!(path.exists());
    assert!(matches!(f.open(&path, false), Err(Error::Locked)));
}

#[test]
fn ipc_lost_ack_and_broken_pipe_reopen_recover_without_resending() {
    let fixture = Fixture::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("managed.db");
    let mut workspace = fixture.open(&path, true).unwrap();
    let operation = Uuid::from_u128(30);
    workspace
        .dispatch(Command::Queue {
            intent: fixture.edit(operation),
        })
        .unwrap();
    fixture.server.online.set(true);
    let input = serde_json::to_vec(&json!({
        "version":1,"id":1,"command":{"kind":"send","operation":operation}
    }))
    .unwrap();
    let mut frame = (input.len() as u32).to_be_bytes().to_vec();
    frame.extend(input);
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    assert_eq!(
        ovg_desktop_managed_host::ipc::serve(&mut Cursor::new(frame), &mut Broken, &mut workspace),
        Err(ovg_desktop_managed_host::ipc::PipeError::Output)
    );
    assert_eq!(fixture.server.posts.get(), 1);
    assert!(matches!(
        workspace.dispatch(Command::State { operation }),
        Ok(Data::State {
            state: OperationState::Unknown,
            ..
        })
    ));
    assert!(matches!(
        workspace.dispatch(Command::Send { operation }),
        Err(Error::Unknown)
    ));
    assert_eq!(fixture.server.posts.get(), 1);
    workspace.dispatch(Command::Close {}).unwrap();
    drop(workspace);
    let mut reopened = fixture.open(&path, false).unwrap();
    assert!(matches!(
        reopened.dispatch(Command::State { operation }),
        Ok(Data::State {
            state: OperationState::Unknown,
            ..
        })
    ));
    for _ in 0..2 {
        reopened.dispatch(Command::Recover { operation }).unwrap();
        assert!(matches!(
            reopened.dispatch(Command::State { operation }),
            Ok(Data::State {
                state: OperationState::Acknowledged,
                ..
            })
        ));
    }
    assert_eq!(fixture.server.posts.get(), 1);
    assert_eq!(fixture.server.receipt_reads.get(), 2);
}

#[test]
fn ipc_workbench_restores_raw_input_camera_and_atomically_queues_exact_form() {
    use ovg_desktop_managed_bridge::workbench::{RawForm, Viewport, WorkspaceState};
    let fixture = Fixture::new();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workbench.db");
    let mut workspace = fixture.open(&path, true).unwrap();
    let operation = Uuid::from_u128(77);
    let mut state = WorkspaceState {
        version: 1,
        layer: fixture.layer,
        source: fixture.source,
        selected_feature: Some("f1".into()),
        base_content_revision: "a".repeat(64),
        base_schema_revision: "b".repeat(64),
        viewport: Viewport {
            longitude: 106.654321,
            latitude: 10.789123,
            zoom: 13.125,
            bearing: 32.0,
            pitch: 16.0,
        },
        form: Some(RawForm {
            operation,
            attributes: "{\"name\":\"raw-đang-nhập".into(),
            longitude: "-".into(),
            latitude: "10.".into(),
        }),
    };
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 0,
            state: state.clone()
        }),
        Ok(Data::WorkbenchSaved { revision: 1 })
    ));
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 0,
            state: state.clone()
        }),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSubmit { expected: 1 }),
        Err(Error::Invalid)
    ));
    assert!(
        matches!(workspace.dispatch(Command::Outbox{after:None,limit:20}),Ok(Data::Outbox{items}) if items.is_empty())
    );
    drop(workspace);
    let mut workspace = fixture.open(&path, false).unwrap();
    match workspace.dispatch(Command::WorkbenchGet {}).unwrap() {
        Data::Workbench {
            revision,
            state: Some(value),
            stale: false,
        } => {
            assert_eq!(revision, 1);
            assert_eq!(value, state)
        }
        _ => panic!("original raw form and camera not recovered"),
    }
    let mut foreign = state.clone();
    foreign.layer = Uuid::new_v4();
    assert!(workspace
        .dispatch(Command::WorkbenchSave {
            expected: 1,
            state: foreign
        })
        .is_err());
    let mut wrong = state.clone();
    wrong.source = Uuid::new_v4();
    assert!(workspace
        .dispatch(Command::WorkbenchSave {
            expected: 1,
            state: wrong
        })
        .is_err());
    let mut rebased = state.clone();
    rebased.base_content_revision = "c".repeat(64);
    assert!(workspace
        .dispatch(Command::WorkbenchSave {
            expected: 1,
            state: rebased
        })
        .is_err());
    let form = state.form.as_mut().unwrap();
    form.attributes = "{\"name\":\"exact-native-form\",\"raw\":\"-\"}".into();
    form.longitude = "106.7".into();
    form.latitude = "10.8".into();
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 1,
            state: state.clone()
        }),
        Ok(Data::WorkbenchSaved { revision: 2 })
    ));
    assert!(
        matches!(workspace.dispatch(Command::WorkbenchSubmit{expected:2}),Ok(Data::WorkbenchQueued{revision:3,operation:id}) if id==operation)
    );
    assert!(workspace
        .dispatch(Command::WorkbenchSubmit { expected: 2 })
        .is_err());
    assert!(
        matches!(workspace.dispatch(Command::Outbox{after:None,limit:20}),Ok(Data::Outbox{items}) if items.len()==1)
    );
    match workspace.dispatch(Command::Inspect { operation }).unwrap() {
        Data::Intent { intent } => {
            let body = serde_json::to_value(intent).unwrap();
            assert_eq!(body["edits"][0]["properties"]["name"], "exact-native-form");
            assert_eq!(
                body["edits"][0]["geometry"]["coordinates"],
                json!([106.7, 10.8])
            );
        }
        _ => panic!("queued data absent"),
    }
    assert!(
        matches!(workspace.dispatch(Command::WorkbenchGet{}),Ok(Data::Workbench{revision:3,state:Some(value),stale:false}) if value.form.is_none() && value.viewport==state.viewport && value.selected_feature==state.selected_feature)
    );
    assert_eq!(
        fixture.network_attempts.get(),
        0,
        "local checkpoint is never network sync"
    );
    fixture.active.store(false, Ordering::Release);
    assert!(workspace.dispatch(Command::WorkbenchGet {}).is_err());
}

#[test]
fn ipc_stale_workbench_form_remains_readable_but_never_rebased_or_submitted() {
    use ovg_desktop_managed_bridge::workbench::{RawForm, Viewport, WorkspaceState};
    let fixture = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut workspace = fixture
        .open(&dir.path().join("workbench.db"), true)
        .unwrap();
    let mut state = WorkspaceState {
        version: 1,
        layer: fixture.layer,
        source: fixture.source,
        selected_feature: Some("f1".into()),
        base_content_revision: "a".repeat(64),
        base_schema_revision: "b".repeat(64),
        viewport: Viewport {
            longitude: 106.7,
            latitude: 10.8,
            zoom: 9.0,
            bearing: 0.0,
            pitch: 0.0,
        },
        form: Some(RawForm {
            operation: Uuid::new_v4(),
            attributes: "{\"name\":\"not-yet-reviewed\"}".into(),
            longitude: "106.7".into(),
            latitude: "10.8".into(),
        }),
    };
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 0,
            state: state.clone()
        }),
        Ok(Data::WorkbenchSaved { revision: 1 })
    ));
    *fixture.server.delta.borrow_mut() = Some(
        json!({"reset_required":false,"next_cursor":11,"permission_epoch":1,"has_more":false,"changes":[{
            "cursor":11,"layer_id":fixture.layer,"source_id":fixture.source,"content_revision":"c".repeat(64),"upserts":[],"removals":[]
        }]}),
    );
    fixture.server.online.set(true);
    assert!(matches!(
        workspace.dispatch(Command::Pull {}),
        Ok(Data::Pulled { has_more: false })
    ));
    assert!(
        matches!(workspace.dispatch(Command::WorkbenchGet{}),Ok(Data::Workbench{revision:1,state:Some(value),stale:true}) if value==state)
    );
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSubmit { expected: 1 }),
        Err(Error::Conflict)
    ));
    let mut rebased = state.clone();
    rebased.base_content_revision = "c".repeat(64);
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 1,
            state: rebased
        }),
        Err(Error::Conflict)
    ));
    state.viewport.zoom = 12.0;
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave {
            expected: 1,
            state: state.clone()
        }),
        Ok(Data::WorkbenchSaved { revision: 2 })
    ));
    assert!(
        matches!(workspace.dispatch(Command::WorkbenchGet{}),Ok(Data::Workbench{revision:2,state:Some(value),stale:true}) if value==state)
    );
    assert!(
        matches!(workspace.dispatch(Command::Outbox{after:None,limit:10}),Ok(Data::Outbox{items}) if items.is_empty())
    );
    state.form = None;
    state.base_content_revision = "c".repeat(64);
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchSave { expected: 2, state }),
        Ok(Data::WorkbenchSaved { revision: 3 })
    ));
    assert!(matches!(
        workspace.dispatch(Command::WorkbenchGet {}),
        Ok(Data::Workbench {
            revision: 3,
            stale: false,
            ..
        })
    ));
    assert_eq!(fixture.server.posts.get(), 0);
}

#[test]
fn renewal_preflight_is_read_only_and_offline_preserves_exact_checkpoint() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut owner = f
        .open_coordinator(&dir.path().join("renew.db"), true)
        .unwrap();
    let raw = b"{\"raw\":\"partial-\",\"longitude\":\"-\"}";
    owner.save_workbench_state(0, raw, true).unwrap();
    assert_eq!(owner.lease_remaining_ms().unwrap(), 59000);
    assert_eq!(owner.prepare_renewal(0), Err(Error::Conflict));
    assert_eq!(f.network_attempts.get(), 0);
    assert_eq!(owner.prepare_renewal(1), Err(Error::Offline));
    assert!(owner.edit_allowed().unwrap());
    assert_eq!(owner.workbench_state().unwrap().unwrap().body, raw);
    assert_eq!(f.network_attempts.get(), 1);
    f.server.online.set(true);
    f.time.0.set(600);
    owner.prepare_renewal(1).unwrap();
    assert_eq!(owner.lease_remaining_ms().unwrap(), 58500);
    assert_eq!(f.network_attempts.get(), 2);
    assert_eq!(f.server.posts.get(), 0);
    f.server.deny_session.set(true);
    assert_eq!(owner.prepare_renewal(1), Err(Error::Locked));
    assert!(owner.workbench_state().is_err());
    assert!(owner.prepare_renewal(1).is_err());
    assert_eq!(f.network_attempts.get(), 3);
    assert_eq!(f.server.posts.get(), 0);
}

#[test]
fn ipc_replacement_draft_recovers_raw_json_rechecks_revision_and_queues_exact_once() {
    use ovg_managed_mobile::store::Store;
    let mut f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery-draft.db");
    let old_scope = f.scope.clone();
    let old_uuid = Uuid::from_u128(45);
    let old_id = format!("desktop-{}-{old_uuid}", old_scope.session);
    let mut w = f.open(&path, true).unwrap();
    assert!(matches!(
        w.dispatch(Command::Queue {
            intent: f.edit(old_uuid)
        }),
        Ok(Data::Queued { .. })
    ));
    drop(w);
    f.scope.session = Uuid::new_v4();
    f.scope.device = Uuid::new_v4();
    Store::recover_session(
        &path,
        Zeroizing::new([29; 32]),
        &old_scope,
        &f.scope,
        &f.lease(),
        &f.time.now().unwrap(),
        &f.snapshot,
    )
    .unwrap();
    let mut w = f.open(&path, false).unwrap();
    f.server.online.set(true);
    w.dispatch(Command::RecoveryPrepare {
        operation: old_id.clone(),
    })
    .unwrap();
    let original = match w
        .dispatch(Command::RecoveryDraftBegin {
            operation: old_id.clone(),
            expected: 0,
        })
        .unwrap()
    {
        Data::RecoveryDraft {
            revision: 1,
            draft: Some(draft),
            stale: false,
            ..
        } => draft,
        _ => panic!("no durable recovery draft"),
    };
    let raw = "[{\"op_type\":\"update\",\"properties\":{\"name\":\"raw-replacement-secret";
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftSave {
            expected: 1,
            raw: raw.into()
        }),
        Ok(Data::RecoveryDraftSaved { revision: 2 })
    ));
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftSave {
            expected: 1,
            raw: "stale".into()
        }),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftSubmit { expected: 2 }),
        Err(Error::Invalid)
    ));
    assert!(
        matches!(w.dispatch(Command::Outbox{after:None,limit:20}),Ok(Data::Outbox{items}) if items.is_empty())
    );
    drop(w);
    f.server.online.set(false);
    let mut w = f.open(&path, false).unwrap();
    let attempts = f.network_attempts.get();
    match w.dispatch(Command::RecoveryDraftGet {}).unwrap() {
        Data::RecoveryDraft {
            revision: 2,
            draft: Some(draft),
            stale: false,
            ..
        } => {
            assert_eq!(draft.raw_edits, raw);
            assert_eq!(draft.operation, original.operation);
            assert_eq!(draft.old_id, old_id);
        }
        _ => panic!("raw draft not restored offline"),
    }
    assert_eq!(f.network_attempts.get(), attempts);
    let valid = serde_json::to_string(&vec![
        json!({"op_type":"update","feature_id":"f1","properties":{"name":"reviewed-replacement"}}),
    ])
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftSave {
            expected: 2,
            raw: valid.clone()
        }),
        Ok(Data::RecoveryDraftSaved { revision: 3 })
    ));
    f.server.online.set(true);
    *f.server.delta.borrow_mut() = Some(
        json!({"reset_required":false,"next_cursor":11,"permission_epoch":1,"has_more":false,"changes":[{
            "cursor":11,"layer_id":f.layer,"source_id":f.source,"content_revision":"c".repeat(64),"upserts":[],"removals":[]
        }]}),
    );
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftSubmit { expected: 3 }),
        Err(Error::Conflict)
    ));
    *f.server.delta.borrow_mut() = None;
    match w.dispatch(Command::RecoveryDraftGet {}).unwrap() {
        Data::RecoveryDraft {
            revision: 3,
            draft: Some(draft),
            stale: true,
            ..
        } => assert_eq!(draft.raw_edits, valid),
        _ => panic!("stale form must remain intact"),
    }
    assert!(
        matches!(w.dispatch(Command::RecoveryDraftRecheck{expected:3}),Ok(Data::RecoveryDraft{revision:4,draft:Some(draft),stale:false,..}) if draft.raw_edits==valid && draft.operation==original.operation && draft.base_content_revision=="c".repeat(64))
    );
    assert!(
        matches!(w.dispatch(Command::RecoveryDraftSubmit{expected:4}),Ok(Data::RecoveryDraftQueued{revision:5,operation}) if operation==original.operation)
    );
    assert!(w
        .dispatch(Command::RecoveryDraftSave {
            expected: 4,
            raw: valid.clone()
        })
        .is_err());
    assert!(w
        .dispatch(Command::RecoveryDraftSubmit { expected: 4 })
        .is_err());
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftGet {}),
        Ok(Data::RecoveryDraft {
            revision: 5,
            draft: None,
            ..
        })
    ));
    assert!(
        matches!(w.dispatch(Command::Outbox{after:None,limit:20}),Ok(Data::Outbox{items}) if items.len()==1)
    );
    assert_eq!(f.server.posts.get(), 0);
    drop(w);
    let mut w = f.open(&path, false).unwrap();
    assert!(matches!(
        w.dispatch(Command::RecoveryDraftGet {}),
        Ok(Data::RecoveryDraft {
            revision: 5,
            draft: None,
            ..
        })
    ));
    assert!(matches!(
        w.dispatch(Command::RecoveryInspect { operation: old_id }),
        Ok(Data::RecoveryIntent {
            state: OperationState::Superseded,
            ..
        })
    ));
}

#[test]
fn sync_cycle_preserves_local_queue_until_authorized_and_receipt_is_reconciled() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    let first = Uuid::from_u128(40);
    let second = Uuid::from_u128(41);
    for operation in [first, second] {
        w.dispatch(Command::Queue {
            intent: f.edit(operation),
        })
        .unwrap();
    }

    assert!(matches!(w.dispatch(Command::SyncStatus {}),
        Ok(Data::SyncStatus { progress }) if progress.queued == 2
            && progress.cursor == 10 && progress.uncertain == 0));
    assert_eq!(f.network_attempts.get(), 0);
    assert!(matches!(
        w.dispatch(Command::SyncStep { allow_upload: true }),
        Err(Error::Offline)
    ));
    assert_eq!(f.server.posts.get(), 0);

    f.server.online.set(true);
    assert!(
        matches!(w.dispatch(Command::SyncStep { allow_upload: false }),
        Ok(Data::SyncStepped { phase: SyncPhase::Checked, progress })
        if progress.queued == 2)
    );
    assert_eq!(f.server.posts.get(), 0);
    assert!(matches!(
        w.dispatch(Command::SyncStep { allow_upload: true }),
        Err(Error::Unknown)
    ));
    assert_eq!(f.server.posts.get(), 1);
    assert!(matches!(w.dispatch(Command::SyncStatus {}),
        Ok(Data::SyncStatus { progress }) if progress.queued == 1 && progress.uncertain == 1));

    let receipt = f.server.receipt.borrow_mut().take().unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncStep { allow_upload: true }),
        Err(Error::Unknown)
    ));
    assert_eq!(
        f.server.posts.get(),
        1,
        "missing receipt must never authorize replay"
    );
    *f.server.receipt.borrow_mut() = Some(receipt);
    assert!(
        matches!(w.dispatch(Command::SyncStep { allow_upload: true }),
        Ok(Data::SyncStepped { phase: SyncPhase::ReceiptReconciled, progress })
        if progress.uncertain == 0 && progress.awaiting_delta == 1 && progress.cursor == 10)
    );
    assert_eq!(f.server.posts.get(), 1);

    assert!(
        matches!(w.dispatch(Command::SyncStep { allow_upload: true }),
        Ok(Data::SyncStepped { phase: SyncPhase::Checked, progress })
        if progress.awaiting_delta == 1 && progress.queued == 1)
    );
    assert_eq!(
        f.server.posts.get(),
        1,
        "receipt alone is not a fresh replica"
    );

    *f.server.delta.borrow_mut() = Some(json!({
        "reset_required":false,"next_cursor":11,"permission_epoch":1,"has_more":false,
        "changes":[{"cursor":11,"layer_id":f.layer,"source_id":f.source,
            "content_revision":"c".repeat(64),"upserts":[],"removals":["f1"]}]
    }));
    assert!(
        matches!(w.dispatch(Command::SyncStep { allow_upload: true }),
        Ok(Data::SyncStepped { phase: SyncPhase::Checked, progress })
        if progress.cursor == 11 && progress.awaiting_delta == 0 && progress.conflicts == 1)
    );
    assert_eq!(f.server.posts.get(), 1);
    assert!(matches!(
        w.dispatch(Command::State { operation: second }),
        Ok(Data::State {
            state: OperationState::Conflict,
            ..
        })
    ));
}

#[test]
fn sync_cycle_stops_after_partial_delta_and_on_revoked_authority() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    let operation = Uuid::from_u128(50);
    w.dispatch(Command::Queue {
        intent: f.edit(operation),
    })
    .unwrap();
    f.server.online.set(true);
    *f.server.delta.borrow_mut() = Some(json!({
        "reset_required":false,"next_cursor":11,"permission_epoch":1,
        "has_more":true,"changes":[]
    }));
    assert!(
        matches!(w.dispatch(Command::SyncStep { allow_upload: true }),
        Ok(Data::SyncStepped { phase: SyncPhase::MoreDelta, progress })
        if progress.cursor == 11 && progress.queued == 1)
    );
    assert_eq!(f.server.posts.get(), 0);
    *f.server.delta.borrow_mut() = None;
    f.server.deny_session.set(true);
    assert!(matches!(
        w.dispatch(Command::SyncStep { allow_upload: true }),
        Err(Error::Locked)
    ));
    assert!(matches!(
        w.dispatch(Command::SyncStatus {}),
        Err(Error::Locked)
    ));
    assert!(!f.active.load(Ordering::Acquire));
    assert_eq!(f.server.posts.get(), 0);
}

#[test]
fn sync_commands_cross_the_existing_framed_bridge_contract() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    let operation = Uuid::from_u128(60);
    w.dispatch(Command::Queue {
        intent: f.edit(operation),
    })
    .unwrap();
    f.server.online.set(true);

    let mut input = Vec::new();
    for (id, command) in [
        (1, ovg_desktop_managed_bridge::Command::SyncStatus {}),
        (
            2,
            ovg_desktop_managed_bridge::Command::SyncStep {
                allow_upload: false,
            },
        ),
    ] {
        let payload = serde_json::to_vec(&json!({"version":1,"id":id,"command":command})).unwrap();
        input.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        input.extend_from_slice(&payload);
    }
    let mut output = Vec::new();
    ovg_desktop_managed_host::ipc::serve(&mut Cursor::new(input), &mut output, &mut w).unwrap();
    let mut offset = 0usize;
    for (id, kind) in [(1, "sync_status"), (2, "sync_stepped")] {
        let len = u32::from_be_bytes(output[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        let reply: serde_json::Value =
            serde_json::from_slice(&output[offset..offset + len]).unwrap();
        offset += len;
        assert_eq!(reply["id"], id);
        assert_eq!(reply["version"], 1);
        assert_eq!(reply["outcome"]["status"], "ok");
        assert_eq!(reply["outcome"]["data"]["kind"], kind);
        assert_eq!(reply["outcome"]["data"]["progress"]["queued"], 1);
        if id == 2 {
            assert_eq!(reply["outcome"]["data"]["phase"], "checked");
        }
    }
    assert_eq!(offset, output.len());
    assert_eq!(f.server.posts.get(), 0);
}

#[test]
fn connection_policy_uses_verified_session_manual_offline_and_explicit_upload() {
    use ovg_managed_mobile::connection::{LinkState, SyncMode};
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    let operation = Uuid::from_u128(70);
    w.dispatch(Command::Queue {
        intent: f.edit(operation),
    })
    .unwrap();
    assert!(matches!(w.dispatch(Command::ConnectionStatus {}),
        Ok(Data::Connection { status }) if status.link == LinkState::Unverified
            && status.mode == SyncMode::Manual));
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { phase: None, .. })
    ));
    assert_eq!(f.network_attempts.get(), 0);

    f.server.online.set(true);
    w.dispatch(Command::SetOffline { offline: true }).unwrap();
    assert!(matches!(w.dispatch(Command::Pull {}), Err(Error::Offline)));
    assert!(matches!(
        w.dispatch(Command::Send { operation }),
        Err(Error::Offline)
    ));
    assert!(matches!(
        w.dispatch(Command::ConfigureSync {
            enabled: true,
            allow_upload: true
        }),
        Err(Error::Offline)
    ));
    assert!(matches!(w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { status, phase: None, .. }) if status.link == LinkState::ManualOffline));
    assert_eq!(f.network_attempts.get(), 0);
    assert!(matches!(
        w.dispatch(Command::State { operation }),
        Ok(Data::State {
            state: OperationState::Queued,
            ..
        })
    ));

    w.dispatch(Command::SetOffline { offline: false }).unwrap();
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: false,
    })
    .unwrap();
    assert!(matches!(w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { status, phase: Some(SyncPhase::Checked), .. })
        if status.link == LinkState::Online && status.next_tick_in_ms == Some(15000)));
    let attempts = f.network_attempts.get();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { phase: None, .. })
    ));
    assert_eq!(f.network_attempts.get(), attempts);
    assert_eq!(f.server.posts.get(), 0);

    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: true,
    })
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Err(Error::Unknown)
    ));
    assert_eq!(f.server.posts.get(), 1);
    let delay = match w.dispatch(Command::ConnectionStatus {}).unwrap() {
        Data::Connection { status } => {
            assert_eq!(status.link, LinkState::Offline);
            assert_eq!(status.failures, 1);
            status.next_tick_in_ms.unwrap()
        }
        _ => panic!("expected status"),
    };
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { phase: None, .. })
    ));
    f.time.0.set(f.time.0.get() + delay);
    assert!(matches!(w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { phase: Some(SyncPhase::ReceiptReconciled), progress: Some(p), .. })
        if p.awaiting_delta == 1 && p.uncertain == 0));
    assert_eq!(f.server.posts.get(), 1);

    w.dispatch(Command::SetOffline { offline: true }).unwrap();
    w.dispatch(Command::SetOffline { offline: false }).unwrap();
    assert!(matches!(w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { status, phase: None, .. }) if status.mode == SyncMode::Manual));
    assert_eq!(f.server.posts.get(), 1);
}

#[test]
fn automatic_retry_exhaustion_preserves_queue_and_requires_explicit_resume() {
    use ovg_managed_mobile::connection::{LinkState, SyncHold};
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    let operation = Uuid::from_u128(71);
    w.dispatch(Command::Queue {
        intent: f.edit(operation),
    })
    .unwrap();
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: true,
    })
    .unwrap();
    for n in 1..=6 {
        assert!(matches!(
            w.dispatch(Command::SyncTick {}),
            Err(Error::Offline)
        ));
        let status = match w.dispatch(Command::ConnectionStatus {}).unwrap() {
            Data::Connection { status } => status,
            _ => panic!("expected status"),
        };
        assert_eq!(status.failures, n);
        assert_eq!(status.link, LinkState::Offline);
        if n < 6 {
            let delay = status.next_tick_in_ms.unwrap();
            assert!(delay >= 1000);
            let attempts = f.network_attempts.get();
            assert!(matches!(
                w.dispatch(Command::SyncTick {}),
                Ok(Data::SyncTicked { phase: None, .. })
            ));
            assert_eq!(f.network_attempts.get(), attempts);
            f.time.0.set(f.time.0.get() + delay);
        } else {
            assert_eq!(status.hold, Some(SyncHold::RetryExhausted));
            assert_eq!(status.next_tick_in_ms, None);
        }
    }
    f.server.online.set(true);
    let attempts = f.network_attempts.get();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { phase: None, .. })
    ));
    assert_eq!(f.network_attempts.get(), attempts);
    assert_eq!(f.server.posts.get(), 0);
    assert!(matches!(
        w.dispatch(Command::State { operation }),
        Ok(Data::State {
            state: OperationState::Queued,
            ..
        })
    ));
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: false,
    })
    .unwrap();
    assert!(matches!(w.dispatch(Command::SyncTick {}),
        Ok(Data::SyncTicked { status, phase: Some(SyncPhase::Checked), .. })
        if status.link == LinkState::Online && status.failures == 0));
    assert_eq!(f.server.posts.get(), 0);
    f.server.deny_session.set(true);
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: true,
    })
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Err(Error::Locked)
    ));
    assert!(matches!(
        w.dispatch(Command::ConnectionStatus {}),
        Err(Error::Locked)
    ));
    assert_eq!(f.server.posts.get(), 0);
}

#[test]
fn service_failure_is_distinct_from_network_loss_and_local_authority_survives() {
    use ovg_managed_mobile::connection::{LinkState, SyncHold};
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    f.server.online.set(true);
    f.server.session_status.set(Some(503));
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: false,
    })
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Err(Error::Offline)
    ));
    assert!(matches!(w.dispatch(Command::ConnectionStatus {}),
        Ok(Data::Connection { status }) if status.link == LinkState::ServerUnavailable
            && status.failures == 1 && status.next_tick_in_ms.is_some()));
    assert!(matches!(
        w.dispatch(Command::Feature {
            layer: f.layer,
            feature: "f1".into()
        }),
        Ok(Data::Feature { feature: Some(_) })
    ));
    f.server.session_status.set(Some(429));
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: false,
    })
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Err(Error::Offline)
    ));
    assert!(matches!(w.dispatch(Command::ConnectionStatus {}),
        Ok(Data::Connection { status }) if status.link == LinkState::ServerUnavailable));
    f.server.session_status.set(Some(400));
    w.dispatch(Command::ConfigureSync {
        enabled: true,
        allow_upload: false,
    })
    .unwrap();
    assert!(matches!(
        w.dispatch(Command::SyncTick {}),
        Err(Error::Offline)
    ));
    assert!(matches!(w.dispatch(Command::ConnectionStatus {}),
        Ok(Data::Connection { status }) if status.link == LinkState::ProtocolError
            && status.hold == Some(SyncHold::LocalError)));
    assert_eq!(f.server.posts.get(), 0);
}

#[test]
fn connection_controls_roundtrip_existing_bridge_framing_without_network() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let mut w = f.open(&dir.path().join("managed.db"), true).unwrap();
    use ovg_desktop_managed_bridge::Command as BridgeCommand;
    let mut input = Vec::new();
    for (i, command) in [
        BridgeCommand::ConnectionStatus {},
        BridgeCommand::ConfigureSync {
            enabled: true,
            allow_upload: false,
        },
        BridgeCommand::SetOffline { offline: true },
        BridgeCommand::SyncTick {},
    ]
    .into_iter()
    .enumerate()
    {
        assert!(command.valid());
        let body = serde_json::to_vec(&json!({"version":1,"id":i+1,"command":command})).unwrap();
        input.extend_from_slice(&(body.len() as u32).to_be_bytes());
        input.extend_from_slice(&body);
    }
    assert!(!BridgeCommand::ConfigureSync {
        enabled: false,
        allow_upload: true
    }
    .valid());
    let mut output = Vec::new();
    ovg_desktop_managed_host::ipc::serve(&mut Cursor::new(input), &mut output, &mut w).unwrap();
    let mut offset = 0;
    for (index, expected) in [
        "unverified",
        "unverified",
        "manual_offline",
        "manual_offline",
    ]
    .into_iter()
    .enumerate()
    {
        let len = u32::from_be_bytes(output[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        let reply: serde_json::Value =
            serde_json::from_slice(&output[offset..offset + len]).unwrap();
        offset += len;
        assert_eq!(reply["id"], index + 1);
        assert_eq!(reply["outcome"]["status"], "ok");
        assert_eq!(reply["outcome"]["data"]["status"]["link"], expected);
        if index == 3 {
            assert_eq!(reply["outcome"]["data"]["kind"], "sync_ticked");
            assert_eq!(reply["outcome"]["data"]["phase"], serde_json::Value::Null);
        }
    }
    assert_eq!(offset, output.len());
    assert_eq!(f.network_attempts.get(), 0);
}
