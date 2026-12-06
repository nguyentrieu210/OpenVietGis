//! Explicitly ignored qualification: actual Chromium consent, native TLS,
//! signed server package, SQLCipher and the disposable PostGIS server.
//! The callback travels through a private test pipe, NOT an OS app-link.
use super::*;
use crate::{clock::ProcessClock, HumanTransport, Response, Route};
use ovg_managed_mobile::sync::Commit;
use std::{
    cell::Cell,
    fs,
    io::Write,
    net::SocketAddr,
    path::PathBuf,
    process::{Command, Stdio},
    rc::Rc,
};
use ureq::{
    config::Config,
    http::Uri,
    tls::{Certificate, RootCerts, TlsConfig},
    unversioned::{
        resolver::{ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
};

#[derive(Deserialize)]
struct Fixture {
    origin: String,
    tls_port: u16,
    api_base_url: String,
    organization_id: Uuid,
    project_id: Uuid,
    layer_id: Uuid,
    source_id: Uuid,
    feature_id: String,
    editor_grant_id: Uuid,
    device_a: Uuid,
    device_b: Uuid,
    public_key_hex: String,
    key_id: String,
    tls_ca: PathBuf,
    evidence_dir: PathBuf,
    repo_root: PathBuf,
    actors: Vec<Actor>,
}
#[derive(Deserialize)]
struct Actor {
    id: Uuid,
}
fn fixture() -> Fixture {
    let path = PathBuf::from(
        std::env::var("OVG_DESKTOP_NATIVE_FIXTURE")
            .expect("explicit private isolated fixture required"),
    );
    assert!(path.is_absolute());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
    }
    let value: Fixture =
        serde_json::from_slice(&fs::read(path).unwrap()).expect("valid private fixture");
    assert_eq!(value.origin, "https://desktop-acceptance.example.invalid");
    assert_eq!(value.api_base_url, "http://127.0.0.1:18583");
    assert_eq!(value.tls_port, 19443);
    assert_eq!(value.actors.len(), 2);
    assert_ne!(value.actors[0].id, value.actors[1].id);
    assert_ne!(value.device_a, value.device_b);
    assert!(value.repo_root.is_absolute() && value.evidence_dir.is_absolute());
    value
}
#[derive(Debug)]
struct LoopbackResolver(u16);
impl Resolver for LoopbackResolver {
    fn resolve(
        &self,
        uri: &Uri,
        _: &Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        if uri.scheme_str() != Some("https")
            || uri.host() != Some("desktop-acceptance.example.invalid")
            || uri.port_u16().is_some_and(|p| p != 443)
        {
            return Err(ureq::Error::HostNotFound);
        }
        let mut addresses = self.empty();
        addresses.push(SocketAddr::from(([127, 0, 0, 1], self.0)));
        Ok(addresses)
    }
}
fn test_agent(f: &Fixture) -> Agent {
    let ca = Certificate::from_pem(&fs::read(&f.tls_ca).unwrap()).unwrap();
    let config = Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .max_response_header_size(32 * 1024)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::new_with_certs(&[ca]))
                .build(),
        )
        .build();
    Agent::with_parts(
        config,
        DefaultConnector::default(),
        LoopbackResolver(f.tls_port),
    )
}
#[derive(Deserialize)]
struct Callback {
    callback: String,
}
impl Drop for Callback {
    fn drop(&mut self) {
        self.callback.zeroize();
    }
}
fn sign_in(f: &Fixture, actor_index: usize, device: Uuid, verify_bad_pkce: bool) -> NativeSession {
    use ovg_desktop_managed_bridge::{
        auth::AuthorizationGate,
        enrollment::{read_grant, EnrollmentProfile},
    };
    let profile = EnrollmentProfile::parse(
        &f.origin,
        &f.key_id,
        &f.public_key_hex,
        &f.organization_id.to_string(),
        &f.project_id.to_string(),
        &f.layer_id.to_string(),
        "1",
    )
    .unwrap();
    let gate = AuthorizationGate::default();
    let url = gate.begin(&profile.origin, device).unwrap();
    let mut child = Command::new("/opt/toolchains/node26/bin/node")
        .arg(f.repo_root.join("tests/desktop-server/consent-driver.mjs"))
        .env_remove("DEBUG")
        .env_remove("PWDEBUG")
        .env_remove("NODE_DEBUG")
        .env_remove("NODE_OPTIONS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("private browser helper starts");
    {
        let mut stdin = child.stdin.take().unwrap();
        serde_json::to_writer(
            &mut stdin,
            &serde_json::json!({"url":url.as_str(),"actor_index":actor_index}),
        )
        .unwrap();
        stdin.flush().unwrap();
    }
    let output = child.wait_with_output().expect("browser helper exits");
    assert!(output.status.success(), "isolated browser consent failed");
    let bytes = Zeroizing::new(output.stdout);
    assert!(bytes.len() <= 8192);
    let callback: Callback = serde_json::from_slice(&bytes).expect("private callback envelope");
    gate.accept_callback(&callback.callback)
        .expect("native verifies OS-link-shaped callback");
    let mut bytes = Zeroizing::new(Vec::new());
    gate.take_native_grant()
        .unwrap()
        .write_to(&mut *bytes, &profile)
        .unwrap();
    assert!(
        gate.take_native_grant().is_err(),
        "parent grant already consumed"
    );
    let grant =
        read_grant(&mut bytes.as_slice(), &profile).expect("bounded native enrollment frame");
    let exchange = crate::enrollment::exchange_from_pipe(grant, &profile)
        .expect("native pipe pinned profile revalidation");
    if verify_bad_pkce {
        let bad = Exchange {
            code: exchange.code.clone(),
            verifier: Zeroizing::new("x".repeat(43)),
            origin: exchange.origin.clone(),
            device: exchange.device,
        };
        assert!(matches!(
            NativeSession::exchange_using(bad, test_agent(f)),
            Err(Error::Locked)
        ));
        // A wrong verifier burns the code: the right one is refused too, so sign in again.
        assert!(
            matches!(
                NativeSession::exchange_using(exchange, test_agent(f)),
                Err(Error::Locked)
            ),
            "burned code refused"
        );
        return sign_in(f, actor_index, device, false);
    }
    let replay = Exchange {
        code: exchange.code.clone(),
        verifier: exchange.verifier.clone(),
        origin: exchange.origin.clone(),
        device: exchange.device,
    };
    let session =
        NativeSession::exchange_using(exchange, test_agent(f)).expect("real native PKCE exchange");
    assert_eq!(session.identity().subject, f.actors[actor_index].id);
    assert_eq!(session.identity().device, device);
    assert!(
        matches!(
            NativeSession::exchange_using(replay, test_agent(f)),
            Err(Error::Locked)
        ),
        "code replay denied"
    );
    session
}
#[derive(Clone)]
struct ClockRef(Rc<ProcessClock>);
impl HostClock for ClockRef {
    fn now(&self) -> R<Clock> {
        self.0.now()
    }
}
struct ObservedTransport {
    inner: NativeHttps,
    posts: Rc<Cell<usize>>,
    lose_success_once: bool,
}
impl HumanTransport for ObservedTransport {
    fn scope(&self) -> &Scope {
        self.inner.scope()
    }
    fn close(&mut self) {
        self.inner.close();
    }
    fn active(&self) -> bool {
        self.inner.active()
    }
    fn invalidate(&mut self) {
        self.inner.invalidate();
    }
    fn request(&mut self, route: &Route, body: Option<&[u8]>) -> R<Response> {
        if matches!(route, Route::Commit) {
            self.posts.set(self.posts.get() + 1);
        }
        let response = self.inner.request(route, body)?;
        if matches!(route, Route::Commit) && self.lose_success_once {
            assert!(
                matches!(response.status, 200 | 201),
                "must discard a real successful server response"
            );
            self.lose_success_once = false;
            return Err(Error::Offline);
        }
        Ok(response)
    }
}
fn observed(
    package: &VerifiedPackage,
    path: &Path,
    key: [u8; 32],
    session: &mut NativeSession,
    clock: ClockRef,
    posts: Rc<Cell<usize>>,
    lose: bool,
) -> Coordinator<ObservedTransport, ClockRef> {
    Coordinator::open(
        path,
        Zeroizing::new(key),
        package.lease().unwrap(),
        ObservedTransport {
            inner: session.transport(package.scope()).unwrap(),
            posts,
            lose_success_once: lose,
        },
        clock,
        package.scope().clone(),
    )
    .unwrap()
}
fn intent<T: HumanTransport, C: HostClock>(
    host: &mut Coordinator<T, C>,
    scope: &Scope,
    f: &Fixture,
    name: &str,
    rank: i64,
) -> Commit {
    let pins = host.layer_pins(f.layer_id).unwrap();
    Commit {
        session_id: scope.session,
        source_id: f.source_id,
        base_content_revision: pins["content_revision"].as_str().unwrap().into(),
        base_schema_revision: Some(pins["schema_revision"].as_str().unwrap().into()),
        operation_id: operation_id(scope),
        allow_deletes: false,
        operations: vec![
            serde_json::json!({"op_type":"update","feature_id":f.feature_id,"properties":{"name":name,"rank":rank}}),
        ],
    }
}
fn public_key(value: &str) -> [u8; 32] {
    assert_eq!(value.len(), 64);
    let mut key = [0; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[2 * i..2 * i + 2], 16).unwrap();
    }
    key
}

// This fixture control changes only its own synthetic editor grant, then
// restores it even if an assertion panics. Production targets are refused.
struct EditorRole {
    grant: Uuid,
    user: Uuid,
    organization: Uuid,
    project: Uuid,
    changed: bool,
}
impl EditorRole {
    fn viewer(f: &Fixture) -> Self {
        let check = Command::new("docker")
            .args([
                "inspect",
                "ovg083-real-sync-db",
                "--format",
                "{{index .Config.Labels \"ovg.task\"}}",
            ])
            .output()
            .unwrap();
        assert!(check.status.success());
        assert_eq!(
            String::from_utf8(check.stdout).unwrap().trim(),
            "083-real-sync"
        );
        let mut role = Self {
            grant: f.editor_grant_id,
            user: f.actors[1].id,
            organization: f.organization_id,
            project: f.project_id,
            changed: true,
        };
        assert!(
            role.set("editor", "viewer"),
            "only the isolated active editor grant changes"
        );
        role.changed = true;
        role
    }
    fn set(&self, from: &str, to: &str) -> bool {
        assert!(matches!(
            (from, to),
            ("editor", "viewer") | ("viewer", "editor")
        ));
        let sql = format!(
            "DO $ovg_fixture$ BEGIN IF current_database()<>'openvietgis_test' OR session_user<>'openvietgis' THEN RAISE EXCEPTION 'wrong fixture'; END IF; END $ovg_fixture$;\nWITH changed AS (UPDATE org.resource_grants g SET role='{to}' FROM org.organization_memberships m WHERE g.id='{}' AND g.organization_id='{}' AND g.project_id='{}' AND g.membership_id=m.id AND m.user_id='{}' AND g.revoked_at IS NULL AND g.role='{from}' RETURNING g.id) SELECT count(*) FROM changed;",
            self.grant,self.organization,self.project,self.user);
        let mut child = match Command::new("docker")
            .args([
                "exec",
                "-i",
                "ovg083-real-sync-db",
                "psql",
                "-XAt",
                "--set",
                "ON_ERROR_STOP=1",
                "-U",
                "openvietgis",
                "-d",
                "openvietgis_test",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => return false,
        };
        if child
            .stdin
            .take()
            .unwrap()
            .write_all(sql.as_bytes())
            .is_err()
        {
            return false;
        }
        match child.wait_with_output() {
            Ok(output) => {
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout).lines().last() == Some("1")
            }
            Err(_) => false,
        }
    }
    fn restore(&mut self) {
        assert!(
            self.set("viewer", "editor"),
            "restore isolated editor grant"
        );
        self.changed = false;
    }
}
impl Drop for EditorRole {
    fn drop(&mut self) {
        if self.changed {
            let _ = self.set("viewer", "editor");
        }
    }
}

#[test]
#[ignore = "requires isolated loopback TLS, real API/PostGIS and Chromium fixture"]
fn desktop_native_consent_signed_sync_and_recovery() {
    let f = fixture();
    let trust = ServerTrust::new(&f.origin, &f.key_id, public_key(&f.public_key_hex)).unwrap();
    let clock = ClockRef(Rc::new(ProcessClock::new().unwrap()));
    let initial_boot = clock.now().unwrap().boot_id;
    let mut a = sign_in(&f, 0, f.device_a, true);
    let pa = a
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let scope_a = pa.scope().clone();
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("actor-a.db");
    let key_a = [71u8; 32];
    let posts = Rc::new(Cell::new(0));
    let mut ha = observed(
        &pa,
        &path_a,
        key_a,
        &mut a,
        clock.clone(),
        posts.clone(),
        true,
    );
    ha.install_signed_snapshot(pa.snapshot().unwrap()).unwrap();
    assert!(ha.edit_allowed().unwrap());
    assert_eq!(ha.feature_page(f.layer_id, None, 50).unwrap().len(), 1);
    assert!(ha.feature_page(f.layer_id, None, 51).is_err());

    let first = intent(&mut ha, &scope_a, &f, "native-ack-lost", 11);
    ha.enqueue(&first).unwrap();
    assert_eq!(ha.operation_state(&first.operation_id).unwrap(), "queued");
    assert_eq!(posts.get(), 0, "durable queue must not post");
    assert_eq!(ha.send(&first.operation_id), Err(Error::Unknown));
    assert_eq!(posts.get(), 1);
    assert_eq!(ha.operation_state(&first.operation_id).unwrap(), "unknown");
    assert_eq!(
        ha.inspect_intent(&first.operation_id).unwrap()["intent"]["operations"][0]["properties"]
            ["name"],
        "native-ack-lost"
    );
    drop(ha);

    let bytes = fs::read(&path_a).unwrap();
    assert!(!bytes.starts_with(b"SQLite format 3"), "cache is SQLCipher");
    assert!(!bytes
        .windows(b"native-ack-lost".len())
        .any(|w| w == b"native-ack-lost"));
    // Same process, original native clock and original signed anchor retained.
    let mut ha = observed(
        &pa,
        &path_a,
        key_a,
        &mut a,
        clock.clone(),
        posts.clone(),
        false,
    );
    assert_eq!(clock.now().unwrap().boot_id, initial_boot);
    assert_eq!(ha.operation_state(&first.operation_id).unwrap(), "unknown");
    assert_eq!(ha.send(&first.operation_id), Err(Error::Unknown));
    ha.recover(&first.operation_id).unwrap();
    ha.recover(&first.operation_id).unwrap();
    assert_eq!(
        ha.operation_state(&first.operation_id).unwrap(),
        "acknowledged"
    );
    assert_eq!(posts.get(), 1, "receipt recovery never retransmits");
    assert_eq!(
        ha.feature(f.layer_id, &f.feature_id)
            .unwrap()
            .unwrap()
            .properties["name"],
        "native-ack-lost"
    );

    // Keep an incomplete, unsent Workbench form in the same encrypted
    // store while performing an actual server refresh and signed bootstrap.
    let raw_form = b"{\"attributes\":\"{incomplete\",\"longitude\":\"-\"}";
    let revision = ha.save_workbench_state(0, raw_form, true).unwrap();
    ha.prepare_renewal(revision).unwrap();
    let mut stale = a.transport(&scope_a).unwrap();
    let stale_access = a.access.as_ref().unwrap().clone();
    drop(ha);
    a.refresh().unwrap();
    assert_eq!(a.scope(f.organization_id, f.project_id).unwrap(), scope_a);
    assert!(matches!(
        stale.request(&Route::Session, None),
        Err(Error::Locked)
    ));
    let denied = json_request(
        &test_agent(&f),
        Route::Session.url(&scope_a).unwrap(),
        Some(authorization(&stale_access).unwrap()),
        None,
        AUTH_LIMIT,
    )
    .unwrap();
    assert_eq!(denied.status, 401);
    assert!(pa.snapshot().is_err());
    assert!(pa
        .open(&path_a, Zeroizing::new(key_a), &mut a, clock.clone())
        .is_err());
    let pa = a
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let mut ha = observed(
        &pa,
        &path_a,
        key_a,
        &mut a,
        clock.clone(),
        posts.clone(),
        false,
    );
    ha.install_signed_snapshot(pa.snapshot().unwrap()).unwrap();
    ha.pull().unwrap();
    let restored = ha.workbench_state().unwrap().unwrap();
    assert_eq!(restored.revision, revision);
    assert_eq!(restored.body, raw_form);
    assert!(restored.has_form);
    assert_eq!(
        ha.operation_state(&first.operation_id).unwrap(),
        "acknowledged"
    );

    let mut b = sign_in(&f, 1, f.device_b, false);
    let pb = b
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let scope_b = pb.scope().clone();
    assert_ne!(scope_a.session, scope_b.session);
    assert!(b.transport(&scope_a).is_err());
    let mut hb = pb
        .open(
            &dir.path().join("actor-b.db"),
            Zeroizing::new([72u8; 32]),
            &mut b,
            clock.clone(),
        )
        .unwrap();
    hb.install_signed_snapshot(pb.snapshot().unwrap()).unwrap();

    let mine = intent(&mut ha, &scope_a, &f, "native-stale-local", 12);
    ha.enqueue(&mine).unwrap();
    let theirs = intent(&mut hb, &scope_b, &f, "native-second-actor", 13);
    hb.enqueue(&theirs).unwrap();
    hb.send(&theirs.operation_id).unwrap();
    assert_eq!(
        hb.operation_state(&theirs.operation_id).unwrap(),
        "acknowledged"
    );
    assert_eq!(ha.send(&mine.operation_id), Err(Error::Conflict));
    assert_eq!(posts.get(), 1, "stale change blocked before POST");
    assert_eq!(ha.operation_state(&mine.operation_id).unwrap(), "conflict");
    assert_eq!(
        ha.feature(f.layer_id, &f.feature_id)
            .unwrap()
            .unwrap()
            .properties["name"],
        "native-second-actor"
    );
    assert_eq!(
        ha.inspect_intent(&mine.operation_id).unwrap()["intent"]["operations"][0]["properties"]
            ["name"],
        "native-stale-local"
    );

    let replacement = intent(&mut ha, &scope_a, &f, "native-reviewed-final", 14);
    ha.replace_conflict(&mine.operation_id, &replacement)
        .unwrap();
    assert_eq!(
        ha.operation_state(&mine.operation_id).unwrap(),
        "superseded"
    );
    ha.send(&replacement.operation_id).unwrap();
    assert_eq!(posts.get(), 2);
    ha.pull().unwrap();
    hb.pull().unwrap();
    let final_a = ha.feature(f.layer_id, &f.feature_id).unwrap().unwrap();
    let final_b = hb.feature(f.layer_id, &f.feature_id).unwrap().unwrap();
    assert_eq!(final_a.properties, final_b.properties);
    assert_eq!(final_a.geometry, final_b.geometry);
    assert_eq!(final_a.properties["name"], "native-reviewed-final");
    assert_eq!(final_a.properties["rank"], 14);
    assert_eq!(ha.outbox_status(None, 50).unwrap().len(), 3);
    let immutable = ha.inspect_intent(&mine.operation_id).unwrap();
    assert_eq!(
        immutable["intent"]["operations"][0]["properties"]["name"],
        "native-stale-local"
    );

    // Two open views must share a known denial, including offline reads.
    let path_b = dir.path().join("actor-b.db");
    let mut sibling = pb
        .open(&path_b, Zeroizing::new([72; 32]), &mut b, clock.clone())
        .unwrap();
    let denied_intent = intent(&mut hb, &scope_b, &f, "native-permission-denied", 15);
    hb.enqueue(&denied_intent).unwrap();
    let mut permission = EditorRole::viewer(&f);
    assert_eq!(hb.send(&denied_intent.operation_id), Err(Error::Locked));
    assert!(sibling.feature(f.layer_id, &f.feature_id).is_err());
    assert!(pb.snapshot().is_err());
    assert!(pb
        .open(&path_b, Zeroizing::new([72; 32]), &mut b, clock.clone())
        .is_err());
    permission.restore();
    assert!(
        pb.open(&path_b, Zeroizing::new([72; 32]), &mut b, clock.clone())
            .is_err(),
        "restoring server rights must not revive a known locked package"
    );
    drop(sibling);
    drop(hb);
    b.refresh().unwrap();
    assert!(pb.snapshot().is_err());
    assert!(
        pb.open(&path_b, Zeroizing::new([72; 32]), &mut b, clock.clone())
            .is_err(),
        "new credentials must not revive the old package generation"
    );
    let fresh = b
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let mut hb = fresh
        .open(&path_b, Zeroizing::new([72; 32]), &mut b, clock.clone())
        .unwrap();
    hb.install_signed_snapshot(fresh.snapshot().unwrap())
        .unwrap();
    assert_eq!(
        hb.inspect_intent(&denied_intent.operation_id).unwrap()["intent"]["operations"][0]
            ["properties"]["name"],
        "native-permission-denied",
        "fresh authorization preserves the unsent intent"
    );
    hb.discard(&denied_intent.operation_id).unwrap();
    b.revoke().unwrap();
    assert!(hb.feature(f.layer_id, &f.feature_id).is_err());
    assert!(fresh.snapshot().is_err());
    assert_eq!(hb.pull(), Err(Error::Locked));
    assert!(hb.outbox_status(None, 50).is_err());
    a.revoke().unwrap();
    assert_eq!(ha.pull(), Err(Error::Locked));
    assert!(ha.inspect_intent(&replacement.operation_id).is_err());

    let evidence = serde_json::json!({
        "profile":"desktop-native-core-v1","host":std::env::consts::OS,
        "browser_consent":true,"callback_delivery":"private qualification pipe",
        "pkce_wrong_verifier_denied":true,"code_replay_denied":true,
        "signed_bootstrap_verified":true,"sqlcipher_at_rest":true,
        "two_distinct_human_actors":true,"two_distinct_native_devices":true,
        "lost_real_success_response":true,"same_process_store_reopen":true,
        "original_clock_anchor_reused":true,"receipt_recovery_post_count":1,
        "stale_write_blocked_before_upload":true,"conflict_intent_preserved":true,
        "explicit_replacement_confirmed":true,"refresh_identity_stable":true,"renewal_read_only_preflight":true,"raw_workbench_preserved_across_real_refresh":true,
        "old_access_rejected_after_refresh":true,"revoke_locks_reads_and_outbox":true,
        "old_packages_stay_locked_after_refresh":true,"local_read_locks_without_network":true,
        "known_permission_denial_locks_sibling_and_reopen":true,
        "restored_permission_cannot_revive_old_package":true,
        "fresh_signed_bootstrap_preserves_locked_intent":true,
        "final_feature_count":1,"geometry":final_a.geometry,"properties":final_a.properties,
        "native_a_commit_requests":posts.get(),"layer_id":f.layer_id,"source_id":f.source_id,
        "operation_ids":[first.operation_id,mine.operation_id,theirs.operation_id,replacement.operation_id,denied_intent.operation_id],
        "os_process_restart_qualified":false,"packaged_desktop_qualified":false
    });
    fs::create_dir_all(&f.evidence_dir).unwrap();
    fs::write(
        f.evidence_dir.join("native-core.json"),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
}

/// Real two-session acceptance of the narrow historical proof route.
/// The old mutation is performed once; a different native session receives
/// only a receipt, and its archive is reconciled without a second commit.
#[test]
#[ignore = "requires isolated real API/PostGIS, loopback TLS and browser consent"]
fn desktop_historical_receipt_same_actor_across_native_sessions() {
    use ovg_managed_mobile::store::Store;
    let f = fixture();
    let trust = ServerTrust::new(&f.origin, &f.key_id, public_key(&f.public_key_hex)).unwrap();
    let clock = ClockRef(Rc::new(ProcessClock::new().unwrap()));
    let mut old = sign_in(&f, 0, f.device_a, false);
    let package = old
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let scope = package.scope().clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("recovery.db");
    let key = [81u8; 32];
    let posts = Rc::new(Cell::new(0));
    let mut host = observed(
        &package,
        &path,
        key,
        &mut old,
        clock.clone(),
        posts.clone(),
        true,
    );
    host.install_signed_snapshot(package.snapshot().unwrap())
        .unwrap();
    let accepted = intent(&mut host, &scope, &f, "historical-accepted-once", 21);
    host.enqueue(&accepted).unwrap();
    assert_eq!(host.send(&accepted.operation_id), Err(Error::Unknown));
    assert_eq!(posts.get(), 1);
    let never_sent = intent(&mut host, &scope, &f, "historical-never-sent", 22);
    host.enqueue(&never_sent).unwrap();
    drop(host);
    // Revoke the previous native credentials, not the synthetic web account.
    old.revoke().unwrap();
    let mut fresh = sign_in(&f, 0, f.device_a, false);
    assert_ne!(fresh.identity().session, old.identity().session);
    let package2 = fresh
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let next = package2.scope().clone();
    assert_ne!(next.session, scope.session);
    assert_eq!(next.subject, scope.subject);
    Store::recover_session(
        &path,
        Zeroizing::new(key),
        &scope,
        &next,
        &package2.lease().unwrap(),
        &clock.now().unwrap(),
        package2.snapshot().unwrap(),
    )
    .unwrap();
    let mut restored = observed(
        &package2,
        &path,
        key,
        &mut fresh,
        clock.clone(),
        posts.clone(),
        false,
    );
    assert_eq!(
        restored.recovery_inspect(&accepted.operation_id).unwrap()["state"],
        "unknown"
    );
    assert_eq!(
        restored.recovery_inspect(&never_sent.operation_id).unwrap()["state"],
        "queued"
    );
    // Direct endpoint verification under the fresh identity: exact digest,
    // original source and session are required; no replay or commit route.
    let mut transport = fresh.transport(&next).unwrap();
    let check = |t: &mut NativeHttps, c: &Commit| {
        t.request(
            &Route::HistoricalReceipt,
            Some(&serde_json::to_vec(c).unwrap()),
        )
        .unwrap()
    };
    let body = check(&mut transport, &accepted);
    assert_eq!(body.status, 200);
    let original: ovg_managed_mobile::sync::Receipt = serde_json::from_slice(&body.bytes).unwrap();
    assert_eq!(original.operation_id, accepted.operation_id);
    let mut tampered = accepted.clone();
    tampered.operations[0]["properties"]["name"] = serde_json::json!("not-the-original-content");
    assert_eq!(check(&mut transport, &tampered).status, 404);
    assert_eq!(check(&mut transport, &never_sent).status, 404);
    let mut wrong_source = accepted.clone();
    wrong_source.source_id = Uuid::new_v4();
    assert_eq!(check(&mut transport, &wrong_source).status, 404);
    // The old ordinary receipt route remains scoped to the current session.
    assert_eq!(
        transport
            .request(&Route::Receipt(accepted.operation_id.clone()), None)
            .unwrap()
            .status,
        404
    );
    let mut other = sign_in(&f, 1, f.device_b, false);
    let other_package = other
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let mut other_transport = other.transport(other_package.scope()).unwrap();
    assert_eq!(check(&mut other_transport, &accepted).status, 404);
    assert_eq!(
        restored.reconcile_historical(&never_sent.operation_id),
        Err(Error::Unknown)
    );
    assert_eq!(
        restored.recovery_inspect(&never_sent.operation_id).unwrap()["state"],
        "queued"
    );
    restored
        .reconcile_historical(&accepted.operation_id)
        .unwrap();
    restored
        .reconcile_historical(&accepted.operation_id)
        .unwrap();
    assert_eq!(
        restored.recovery_inspect(&accepted.operation_id).unwrap()["state"],
        "acknowledged"
    );
    assert_eq!(
        restored.recovery_inspect(&accepted.operation_id).unwrap()["intent"],
        serde_json::to_value(&accepted).unwrap()
    );
    assert_eq!(posts.get(), 1);
    assert_eq!(
        restored
            .feature(f.layer_id, &f.feature_id)
            .unwrap()
            .unwrap()
            .properties["name"],
        "historical-accepted-once"
    );
    drop(restored);
    drop(transport);
    drop(other_transport);
    let mut reopened = observed(
        &package2,
        &path,
        key,
        &mut fresh,
        clock.clone(),
        posts.clone(),
        false,
    );
    assert_eq!(
        reopened.recovery_inspect(&accepted.operation_id).unwrap()["state"],
        "acknowledged"
    );
    assert!(reopened.outbox_status(None, 100).unwrap().is_empty());
    drop(reopened);
    fresh.revoke().unwrap();
    other.revoke().unwrap();
    fs::create_dir_all(&f.evidence_dir).unwrap();
    fs::write(f.evidence_dir.join("historical-receipt.json"),serde_json::to_vec_pretty(&serde_json::json!({
        "status":"passed","old_session":scope.session,"new_session":next.session,
        "same_actor":true,"different_native_sessions":true,"wrong_actor_denied":true,
        "tampered_payload_denied":true,"wrong_source_denied":true,"missing_receipt_kept":true,
        "old_normal_receipt_route_denied":true,"archive_reconciled_after_reopen":true,
        "accepted_operation_id":accepted.operation_id,"missing_operation_id":never_sent.operation_id,
        "changeset_id":original.changeset_id,"commit_requests":posts.get()
    })).unwrap()).unwrap();
}

/// Fresh native authority cannot declare absence while an old commit may
/// still arrive. The explicit server fence retires the old managed project
/// session under the same lock used for commits, then review can create one
/// new local intent. The old native OAuth token is intentionally still live.
#[test]
#[ignore = "requires isolated real API/PostGIS, loopback TLS and browser consent"]
fn desktop_historical_fence_and_reviewed_replacement() {
    use ovg_managed_mobile::{store::Store, sync::HistoricalFence};
    let f = fixture();
    let trust = ServerTrust::new(&f.origin, &f.key_id, public_key(&f.public_key_hex)).unwrap();
    let clock = ClockRef(Rc::new(ProcessClock::new().unwrap()));
    let mut old = sign_in(&f, 0, f.device_a, false);
    let package = old
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let scope = package.scope().clone();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fence.db");
    let key = [82u8; 32];
    let posts = Rc::new(Cell::new(0));
    let mut host = observed(
        &package,
        &path,
        key,
        &mut old,
        clock.clone(),
        posts.clone(),
        true,
    );
    host.install_signed_snapshot(package.snapshot().unwrap())
        .unwrap();
    let accepted = intent(&mut host, &scope, &f, "fence-original-accepted", 31);
    host.enqueue(&accepted).unwrap();
    assert_eq!(host.send(&accepted.operation_id), Err(Error::Unknown));
    let absent = intent(&mut host, &scope, &f, "fence-original-absent", 32);
    host.enqueue(&absent).unwrap();
    drop(host);
    let mut old_transport = old.transport(&scope).unwrap();
    assert_eq!(
        old_transport.request(&Route::Session, None).unwrap().status,
        200
    );
    let old_access = old.access.as_ref().unwrap().clone();
    let mut fresh = sign_in(&f, 0, f.device_a, false);
    let next_package = fresh
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let next = next_package.scope().clone();
    assert_ne!(scope.session, next.session);
    assert_eq!(scope.subject, next.subject);
    Store::recover_session(
        &path,
        Zeroizing::new(key),
        &scope,
        &next,
        &next_package.lease().unwrap(),
        &clock.now().unwrap(),
        next_package.snapshot().unwrap(),
    )
    .unwrap();
    let mut restored = observed(
        &next_package,
        &path,
        key,
        &mut fresh,
        clock.clone(),
        posts.clone(),
        false,
    );
    let mut other = sign_in(&f, 1, f.device_b, false);
    let other_package = other
        .bootstrap(
            f.organization_id,
            f.project_id,
            &[f.layer_id],
            true,
            &trust,
            &clock,
        )
        .unwrap();
    let mut other_transport = other.transport(other_package.scope()).unwrap();
    let prepare = |t: &mut NativeHttps, c: &Commit| {
        t.request(
            &Route::HistoricalPrepare,
            Some(&serde_json::to_vec(c).unwrap()),
        )
        .unwrap()
    };
    assert_eq!(prepare(&mut other_transport, &absent).status, 404);
    let mut new_transport = fresh.transport(&next).unwrap();
    let mut tampered = accepted.clone();
    tampered.operations[0]["properties"]["name"] = serde_json::json!("wrong-payload");
    assert_eq!(prepare(&mut new_transport, &tampered).status, 404);
    assert_eq!(
        old_transport.request(&Route::Session, None).unwrap().status,
        200,
        "wrong proof must not retire old session"
    );
    restored.prepare_historical(&accepted.operation_id).unwrap();
    assert_eq!(
        restored.recovery_inspect(&accepted.operation_id).unwrap()["state"],
        "acknowledged"
    );
    assert_eq!(
        old_transport.request(&Route::Session, None).unwrap().status,
        200,
        "accepted receipt does not retire old session"
    );
    let replacement = intent(&mut restored, &next, &f, "fence-reviewed-replacement", 33);
    assert_eq!(
        restored.replace_historical(&absent.operation_id, &replacement),
        Err(Error::Unknown)
    );
    assert!(restored.outbox_status(None, 100).unwrap().is_empty());
    assert_eq!(
        restored.reconcile_historical(&absent.operation_id),
        Err(Error::Unknown)
    );
    restored.prepare_historical(&absent.operation_id).unwrap();
    restored.prepare_historical(&absent.operation_id).unwrap();
    assert_eq!(
        restored.recovery_inspect(&absent.operation_id).unwrap()["state"],
        "not_applied"
    );
    let proof = prepare(&mut new_transport, &absent);
    assert_eq!(proof.status, 200);
    let proof: HistoricalFence = serde_json::from_slice(&proof.bytes).unwrap();
    assert_eq!(proof.status, "not_applied");
    assert_eq!(proof.previous_session, scope.session);
    // The native credential remains valid, but the old managed session may
    // neither commit nor bootstrap itself again. Use the archived ID with
    // current revision as well, so a stale base cannot mask the protection.
    let mut bypass = absent.clone();
    bypass.base_content_revision = replacement.base_content_revision.clone();
    bypass.base_schema_revision = replacement.base_schema_revision.clone();
    let denied = json_request(
        &test_agent(&f),
        Route::Commit.url(&scope).unwrap(),
        Some(authorization(&old_access).unwrap()),
        Some(&serde_json::to_vec(&bypass).unwrap()),
        AUTH_LIMIT,
    )
    .unwrap();
    assert_eq!(denied.status, 403);
    let bootstrap = checked_origin(&f.origin)
        .unwrap()
        .join(&format!(
            "/api/v1/desktop/organizations/{}/projects/{}/managed/bootstrap",
            f.organization_id, f.project_id
        ))
        .unwrap();
    let refused=json_request(&test_agent(&f),bootstrap,Some(authorization(&old_access).unwrap()),
        Some(&serde_json::to_vec(&serde_json::json!({"layers":[f.layer_id],"challenge":Uuid::new_v4().simple().to_string(),"consent":true,"request_edit":true})).unwrap()),AUTH_LIMIT).unwrap();
    assert_eq!(refused.status, 403);
    // The generic Web route cannot reuse this exact reserved namespace even
    // with the authenticated same human and up-to-date source pins.
    let mut child = Command::new("/opt/toolchains/node26/bin/node")
        .arg(
            f.repo_root
                .join("tests/desktop-server/historical-fence-web.mjs"),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(child.stdin.take().unwrap(), &bypass).unwrap();
    let outcome = child.wait_with_output().unwrap();
    assert!(
        outcome.status.success(),
        "reserved namespace Web guard failed"
    );
    assert_eq!(
        String::from_utf8(outcome.stdout).unwrap().trim(),
        "WEB_NAMESPACE_FENCE_PASS"
    );
    let mut stale = replacement.clone();
    stale.base_content_revision = absent.base_content_revision.clone();
    assert_ne!(
        stale.base_content_revision,
        replacement.base_content_revision
    );
    assert_eq!(
        restored.replace_historical(&absent.operation_id, &stale),
        Err(Error::Conflict)
    );
    let mut retarget = replacement.clone();
    retarget.operations[0]["feature_id"] = serde_json::json!("other-feature");
    assert_eq!(
        restored.replace_historical(&absent.operation_id, &retarget),
        Err(Error::Conflict)
    );
    restored
        .replace_historical(&absent.operation_id, &replacement)
        .unwrap();
    restored
        .replace_historical(&absent.operation_id, &replacement)
        .unwrap();
    let mut duplicate = replacement.clone();
    duplicate.operation_id = operation_id(&next);
    assert_eq!(
        restored.replace_historical(&absent.operation_id, &duplicate),
        Err(Error::Conflict)
    );
    assert_eq!(restored.outbox_status(None, 100).unwrap().len(), 1);
    assert_eq!(
        restored.recovery_inspect(&absent.operation_id).unwrap()["intent"],
        serde_json::to_value(&absent).unwrap()
    );
    assert_eq!(
        restored.recovery_inspect(&absent.operation_id).unwrap()["state"],
        "superseded"
    );
    assert_eq!(
        posts.get(),
        1,
        "preparation and queue do not submit any mutation"
    );
    restored.send(&replacement.operation_id).unwrap();
    assert_eq!(posts.get(), 2);
    assert_eq!(
        restored.operation_state(&replacement.operation_id).unwrap(),
        "acknowledged"
    );
    restored.pull().unwrap();
    assert_eq!(
        restored
            .feature(f.layer_id, &f.feature_id)
            .unwrap()
            .unwrap()
            .properties["name"],
        "fence-reviewed-replacement"
    );
    drop(restored);
    drop(new_transport);
    drop(old_transport);
    drop(other_transport);
    let mut reopened = observed(
        &next_package,
        &path,
        key,
        &mut fresh,
        clock.clone(),
        posts.clone(),
        false,
    );
    assert_eq!(
        reopened.recovery_inspect(&absent.operation_id).unwrap()["state"],
        "superseded"
    );
    assert_eq!(
        reopened.recovery_inspect(&absent.operation_id).unwrap()["intent"],
        serde_json::to_value(&absent).unwrap()
    );
    assert_eq!(
        reopened.operation_state(&replacement.operation_id).unwrap(),
        "acknowledged"
    );
    drop(reopened);
    old.revoke().unwrap();
    fresh.revoke().unwrap();
    other.revoke().unwrap();
    fs::create_dir_all(&f.evidence_dir).unwrap();
    fs::write(f.evidence_dir.join("historical-fence.json"),serde_json::to_vec_pretty(&serde_json::json!({
        "status":"passed","old_session":scope.session,"new_session":next.session,"accepted_id":accepted.operation_id,
        "absent_id":absent.operation_id,"replacement_id":replacement.operation_id,
        "wrong_actor_denied":true,"mismatched_accepted_body_denied":true,"old_session_retired":true,
        "old_token_commit_denied":true,"old_bootstrap_denied":true,"web_namespace_denied":true,
        "stale_revision_denied":true,"retarget_denied":true,"duplicate_replacement_denied":true,
        "archive_reopened":true,"commit_requests":posts.get()
    })).unwrap()).unwrap();
}
