//! SPEC 064/085 collaboration pilot on the native benchmark's disposable loopback fixture.
//! Measures a revision-pinned HTTP feature read on loopback.
//!
//! Run from the repository root after building the exact native API and ovg-migrate:
//! cargo test --locked -p ovg-ops spec064_collaboration_loopback -- --ignored --nocapture --test-threads=1
//! Use the shared fixture's OVG_PARITY_PG_ADMIN_URL, OVG_API_BIN, and OVG_MIGRATE_BIN.
//! OVG_SPEC064_COLLAB_TIER accepts 10k, 30k (default), 100k, or 1m editable points.
//! OVG_SPEC064_COLLAB_EDITS accepts 1–120 measured edits (default 60).
//! Large editable tiers need a separately measured disk/WAL budget.

use super::{
    assert_safe_http_target, connect, jstr, make_session_and_csrf, native_fixture, percentile,
    scale_count, DEFAULT_CSRF_SECRET,
};
use ovg_pyjson::J;
use reqwest::{header, redirect::Policy, Client, RequestBuilder, Response, StatusCode};
use serde_json::{json, Value};
use sqlx::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use uuid::Uuid;

const PARTICIPANTS: usize = 20;
const EDITORS: usize = 4;
const DISCONNECTED: usize = 4;
const DISCONNECTED_EDITS: usize = 10;
const SEED: i64 = 20_261_202;
const EDIT_INTERVAL: Duration = Duration::from_secs(1);
const HTTP_TIMEOUT: Duration = Duration::from_secs(15);
const STREAM_SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_SSE_BYTES: usize = 8192;

#[derive(Clone)]
struct Actor {
    index: usize,
    user: Uuid,
    token: String,
    csrf: String,
    client: Client,
}

impl Actor {
    fn authenticated(&self, request: RequestBuilder) -> RequestBuilder {
        request.header(header::COOKIE, format!("ovg_session={}", self.token))
    }

    fn get(&self, url: &str) -> RequestBuilder {
        self.authenticated(self.client.get(url).timeout(HTTP_TIMEOUT))
    }

    fn post(&self, url: &str, body: &Value) -> RequestBuilder {
        self.authenticated(self.client.post(url).timeout(HTTP_TIMEOUT))
            .header("x-openvietgis-csrf", &self.csrf)
            .json(body)
    }

    fn is_editor(&self) -> bool {
        self.index < EDITORS
    }
}

fn new_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(HTTP_TIMEOUT)
        .no_proxy()
        .redirect(Policy::none())
        .build()
        .map_err(|error| error.to_string())
}

fn require(condition: bool, label: &str) -> Result<(), String> {
    condition.then_some(()).ok_or_else(|| label.to_owned())
}

async fn expect_status(
    request: RequestBuilder,
    status: StatusCode,
    label: &str,
) -> Result<Response, String> {
    let response = request
        .send()
        .await
        .map_err(|error| format!("{label}: {error}"))?;
    if response.status() != status {
        let actual = response.status();
        let detail: String = response
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(240)
            .collect();
        return Err(format!(
            "{label}: HTTP {actual}, expected {status}: {detail}"
        ));
    }
    Ok(response)
}

async fn body(request: RequestBuilder, status: StatusCode, label: &str) -> Result<Value, String> {
    expect_status(request, status, label)
        .await?
        .json()
        .await
        .map_err(|error| format!("{label}: {error}"))
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing text field {key}"))
}

fn cursor(value: &Value, key: &str) -> Result<i64, String> {
    value[key]
        .as_i64()
        .filter(|cursor| *cursor >= 0)
        .ok_or_else(|| format!("missing or invalid cursor field {key}"))
}

struct Routes {
    managed: String,
    features: String,
    layer: String,
    source: String,
    schema: String,
}

impl Routes {
    fn new(origin: &str, fixture: &J) -> Result<Self, String> {
        assert_safe_http_target(origin)?;
        let org = jstr(fixture, &["org_a_id"])?;
        let project = jstr(fixture, &["project_a_id"])?;
        let layer = jstr(fixture, &["layers", "edit_4326", "layer_id"])?.to_owned();
        let project = format!("{origin}/api/v1/organizations/{org}/projects/{project}");
        Ok(Self {
            managed: format!("{project}/integration-hub/managed"),
            features: format!("{project}/layers/{layer}/features"),
            layer,
            source: jstr(fixture, &["layers", "edit_4326", "source_id"])?.to_owned(),
            schema: jstr(fixture, &["layers", "edit_4326", "schema_revision"])?.to_owned(),
        })
    }
}

// Mirror the E11 editor fixture: provision disposable identities and hashed web
// sessions through the owner connection, then use the normal owner grants API.
async fn actors(origin: &str, owner: &str, fixture: &J) -> Result<Vec<Actor>, String> {
    let org = jstr(fixture, &["org_a_id"])?;
    let project = jstr(fixture, &["project_a_id"])?;
    let mut conn = connect(owner).await?;
    let mut tx = conn.begin().await.map_err(|error| error.to_string())?;
    let mut participants = Vec::with_capacity(PARTICIPANTS);
    for index in 0..PARTICIPANTS {
        let user = Uuid::new_v4();
        let link = Uuid::new_v4();
        let session = Uuid::new_v4();
        let member = Uuid::new_v4();
        let name = format!("SPEC 064 collaboration fixture {index}");
        let email = format!("spec064-{index}@fixture.example.test");
        let subject = user.to_string();
        let (token, hash, csrf) = make_session_and_csrf(&session.to_string(), DEFAULT_CSRF_SECRET)?;
        sqlx::query(
            "INSERT INTO identity.users (id, display_name, email_snapshot, status, created_at, updated_at)
             VALUES ($1::uuid, $2, $3, 'active', now(), now())",
        )
        .bind(user.to_string()).bind(&name).bind(&email)
        .execute(&mut *tx).await.map_err(|error| error.to_string())?;
        sqlx::query(
            "INSERT INTO identity.identity_links (id, user_id, issuer, subject, email_snapshot,
                 email_verified, display_name_snapshot, created_at)
             VALUES ($1::uuid, $2::uuid, 'https://parity-issuer.example', $3, $4, true, $5, now())",
        )
        .bind(link.to_string())
        .bind(user.to_string())
        .bind(&subject)
        .bind(&email)
        .bind(&name)
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;
        sqlx::query(
            "INSERT INTO identity.web_sessions (id, user_id, identity_link_id, secret_hash, issued_at, expires_at)
             VALUES ($1::uuid, $2::uuid, $3::uuid, $4, now(), now() + interval '1 hour')",
        )
        .bind(session.to_string()).bind(user.to_string()).bind(link.to_string()).bind(hash)
        .execute(&mut *tx).await.map_err(|error| error.to_string())?;
        sqlx::query(
            "INSERT INTO org.organization_memberships
                 (id, organization_id, user_id, role, status, created_at, activated_at)
             VALUES ($1::uuid, $2::uuid, $3::uuid, 'member', 'active', now(), now())",
        )
        .bind(member.to_string())
        .bind(org.as_str())
        .bind(user.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|error| error.to_string())?;
        participants.push((
            member,
            Actor {
                index,
                user,
                token,
                csrf,
                client: new_client()?,
            },
        ));
    }
    tx.commit().await.map_err(|error| error.to_string())?;
    drop(conn);

    let grants = format!("{origin}/api/v1/organizations/{org}/grants");
    let client = new_client()?;
    let cookie = format!("ovg_session={}", jstr(fixture, &["session_a_token"])?);
    let csrf = jstr(fixture, &["csrf_a_token"])?;
    let mut result = Vec::with_capacity(PARTICIPANTS);
    for (member, actor) in participants {
        let role = if actor.is_editor() {
            "editor"
        } else {
            "viewer"
        };
        expect_status(
            client
                .post(&grants)
                .timeout(HTTP_TIMEOUT)
                .header(header::COOKIE, &cookie)
                .header("x-openvietgis-csrf", csrf.as_str())
                .json(&json!({
                    "subject_kind": "membership", "subject_id": member, "scope_kind": "project",
                    "project_id": project, "role": role
                })),
            StatusCode::CREATED,
            "grant independent project participant",
        )
        .await?;
        result.push(actor);
    }
    Ok(result)
}

struct Feed {
    response: Response,
    pending: Vec<u8>,
}

impl Feed {
    async fn frame(&mut self) -> Result<String, String> {
        loop {
            if let Some(offset) = self.pending.windows(2).position(|pair| pair == b"\n\n") {
                let mut frame = self.pending.drain(..offset + 2).collect::<Vec<_>>();
                frame.truncate(offset);
                return String::from_utf8(frame).map_err(|error| error.to_string());
            }
            let chunk = self
                .response
                .chunk()
                .await
                .map_err(|error| format!("SSE response: {error}"))?
                .ok_or_else(|| "managed SSE ended before the expected frame".to_owned())?;
            require(
                self.pending.len() + chunk.len() <= MAX_SSE_BYTES,
                "managed SSE frame overflow",
            )?;
            self.pending.extend_from_slice(&chunk);
        }
    }

    async fn ready(&mut self) -> Result<(), String> {
        tokio::time::timeout(STREAM_SETUP_TIMEOUT, async {
            require(
                self.frame().await? == "retry: 3000",
                "unexpected managed SSE retry frame",
            )?;
            require(
                self.frame().await? == "event: heartbeat\ndata: {\"ok\":true}",
                "managed SSE was unavailable before its first heartbeat",
            )
        })
        .await
        .map_err(|_| "managed SSE setup timed out".to_owned())?
    }

    async fn change(&mut self) -> Result<Instant, String> {
        tokio::time::timeout(HTTP_TIMEOUT, async {
            loop {
                match self.frame().await?.as_str() {
                    "event: spatial_change\ndata: {\"kind\": \"spatial_change\"}" => {
                        return Ok(Instant::now())
                    }
                    "event: heartbeat\ndata: {\"ok\":true}" => {}
                    _ => {
                        return Err(
                            "unexpected frame while waiting for a managed spatial change"
                                .to_owned(),
                        )
                    }
                }
            }
        })
        .await
        .map_err(|_| "managed SSE did not wake for an accepted change".to_owned())?
    }
}

struct Participant {
    actor: Actor,
    session: String,
    cursor: i64,
    feed: Option<Feed>,
    applied: BTreeSet<String>,
}

impl Participant {
    async fn subscribe(&mut self, route: &Routes) -> Result<(), String> {
        let url = format!("{}/events", route.managed);
        let response = tokio::time::timeout(
            HTTP_TIMEOUT,
            expect_status(
                self.actor
                    .authenticated(self.actor.client.get(&url))
                    .query(&[("session_id", &self.session)]),
                StatusCode::OK,
                "open managed SSE",
            ),
        )
        .await
        .map_err(|_| "managed SSE response headers timed out".to_owned())??;
        require(
            response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                == Some("text/event-stream; charset=utf-8"),
            "unexpected managed SSE content type",
        )?;
        let mut feed = Feed {
            response,
            pending: Vec::new(),
        };
        feed.ready().await?;
        self.feed = Some(feed);
        Ok(())
    }

    async fn open(
        actor: Actor,
        route: &Routes,
        count: usize,
        content: &str,
    ) -> Result<Self, String> {
        let created = body(
            actor.post(
                &format!("{}/sessions", route.managed),
                &json!({
                    "device_label": format!("SPEC 064 client {}", actor.index)
                }),
            ),
            StatusCode::CREATED,
            "create managed session",
        )
        .await?;
        require(
            created["actor_id"] == actor.user.to_string(),
            "session actor differs from fixture identity",
        )?;
        require(
            created["capabilities"]["can_edit"] == actor.is_editor(),
            "unexpected managed edit grant",
        )?;
        let session = text(&created, "id")?.to_owned();
        let snapshot = body(
            actor.get(&format!("{}/bootstrap", route.managed)).query(&[
                ("session_id", session.as_str()),
                ("layer_id", route.layer.as_str()),
                ("limit", "1"),
            ]),
            StatusCode::OK,
            "bootstrap managed layer",
        )
        .await?;
        require(
            snapshot["feature_count"].as_u64() == Some(count as u64)
                && snapshot["source_id"] == route.source
                && snapshot["content_revision"] == content
                && snapshot["schema_revision"] == route.schema
                && snapshot["crs_code"] == 4326
                && snapshot["has_more"] == true
                && snapshot["next_offset"] == 1
                && snapshot["features"]
                    .as_array()
                    .is_some_and(|features| features.len() == 1),
            "managed bootstrap did not return the pinned, bounded synthetic layer page",
        )?;
        let mut participant = Self {
            actor,
            session,
            cursor: cursor(&snapshot, "cursor")?,
            feed: None,
            applied: BTreeSet::new(),
        };
        participant.subscribe(route).await?;
        Ok(participant)
    }

    async fn delta(&self, route: &Routes) -> Result<Value, String> {
        let from_cursor = self.cursor.to_string();
        body(
            self.actor.get(&format!("{}/delta", route.managed)).query(&[
                ("session_id", self.session.as_str()),
                ("cursor", from_cursor.as_str()),
                ("limit", "500"),
            ]),
            StatusCode::OK,
            "fetch durable managed delta",
        )
        .await
    }

    async fn apply(
        &mut self,
        route: &Routes,
        expected: &[Arc<Edit>],
    ) -> Result<(Head, Instant), String> {
        let delta = self.delta(route).await?;
        let read_at = Instant::now();
        let next = cursor(&delta, "next_cursor")?;
        require(
            delta["reset_required"] == false && delta["has_more"] == false && next > self.cursor,
            "managed delta lost cursor continuity or unexpectedly required a reset",
        )?;
        let changes = delta["changes"]
            .as_array()
            .ok_or_else(|| "delta changes missing".to_owned())?;
        require(
            changes.len() == 1,
            "expected one coalesced change for the edited layer",
        )?;
        let change = &changes[0];
        require(
            change["cursor"].as_i64() == Some(next)
                && change["layer_id"] == route.layer
                && change["source_id"] == route.source
                && change["coalesced_changesets"].as_u64() == Some(expected.len() as u64)
                && change["removals"].as_array().is_some_and(Vec::is_empty),
            "unexpected coalesced cursor, layer, count, or removal in managed delta",
        )?;
        let revision = text(change, "content_revision")?.to_owned();
        let upserts = change["upserts"]
            .as_array()
            .ok_or_else(|| "delta upserts missing".to_owned())?;
        require(
            upserts.len() == expected.len(),
            "managed delta changed the expected edit count",
        )?;
        let mut actual = BTreeMap::new();
        for row in upserts {
            let id = text(row, "feature_id")?;
            require(
                actual.insert(id, row).is_none(),
                "managed delta delivered a feature twice",
            )?;
        }
        for edit in expected {
            let row = actual
                .get(edit.feature.as_str())
                .ok_or_else(|| format!("managed delta omitted {}", edit.feature))?;
            require(
                row["properties"] == edit.properties
                    && row["geometry"] == edit.geometry
                    && row["content_revision"] == revision,
                "managed delta changed the committed feature or revision",
            )?;
            let visible = body(
                self.actor
                    .get(&format!("{}/{}", route.features, edit.feature))
                    .query(&[
                        ("content_revision", revision.as_str()),
                        ("schema_revision", route.schema.as_str()),
                    ]),
                StatusCode::OK,
                "read one visible feature with exact catalog revision pins",
            )
            .await?;
            require(
                visible["context"]["source_id"] == route.source
                    && visible["context"]["content_revision"] == revision
                    && visible["context"]["schema_revision"] == route.schema
                    && visible["feature"]["feature_id"] == edit.feature
                    && visible["feature"]["attributes"] == edit.properties
                    && visible["feature"]["geometry"]["type"] == edit.geometry["type"]
                    && visible["feature"]["geometry"]["coordinates"]
                        == edit.geometry["coordinates"]
                    && visible["feature"]["geometry"]["coordinate_reference"]["code"] == 4326,
                "revision-pinned visible feature differs from the committed delta",
            )?;
            require(
                self.applied.insert(edit.feature.clone()),
                "client applied a feature twice",
            )?;
        }
        self.cursor = next;
        Ok((
            Head {
                cursor: next,
                revision,
                changeset: text(change, "changeset_id")?.to_owned(),
            },
            read_at,
        ))
    }

    async fn quiet(&self, route: &Routes) -> Result<(), String> {
        let delta = self.delta(route).await?;
        require(
            delta["reset_required"] == false
                && cursor(&delta, "next_cursor")? == self.cursor
                && delta["changes"].as_array().is_some_and(Vec::is_empty),
            "retry after the applied cursor was not quiet",
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Head {
    cursor: i64,
    revision: String,
    changeset: String,
}

struct Edit {
    operation: String,
    feature: String,
    properties: Value,
    geometry: Value,
}

impl Edit {
    fn new(index: usize) -> Arc<Self> {
        Arc::new(Self {
            operation: format!("spec064-{}", Uuid::new_v4()),
            feature: format!("spec064-{}", Uuid::new_v4()),
            properties: json!({"code": format!("COLLAB-{index}"), "ward": "W1", "metric_val": 1, "active": true}),
            geometry: json!({"type": "Point", "coordinates": [105.9, 21.1]}),
        })
    }

    fn payload(&self, route: &Routes, session: &str, base: &str) -> Value {
        json!({
            "session_id": session, "source_id": route.source, "base_content_revision": base,
            "base_schema_revision": route.schema, "operation_id": self.operation,
            "operations": [{
                "op_type": "create", "feature_id": self.feature, "geometry": self.geometry,
                "properties": self.properties,
            }],
        })
    }
}

struct Accepted {
    head: Head,
    edit: Arc<Edit>,
    writer: Actor,
    request: Value,
    receipt: Value,
    submitted: Instant,
    acknowledged: Instant,
}

impl Accepted {
    async fn verify_retry(&self, route: &Routes) -> Result<(), String> {
        let path = format!("{}/commits", route.managed);
        let saved = body(
            self.writer.get(&format!("{path}/{}", self.edit.operation)),
            StatusCode::OK,
            "recover original durable commit receipt",
        )
        .await?;
        require(
            saved == self.receipt,
            "lookup changed the immutable commit receipt",
        )?;
        let replay = body(
            self.writer.post(&path, &self.request),
            StatusCode::CREATED,
            "retry original operation",
        )
        .await?;
        require(
            replay == saved,
            "idempotent retry changed the receipt or event cursor",
        )
    }
}

struct Observation {
    index: usize,
    head: Head,
    wake: Instant,
    delta_read: Instant,
    visible: Instant,
}

struct Trial {
    route: Arc<Routes>,
    revision: String,
    cursor: i64,
    last_submit: Option<Instant>,
}

impl Trial {
    async fn edit(
        &mut self,
        participants: &mut Vec<Participant>,
        index: usize,
    ) -> Result<(Accepted, Vec<Observation>), String> {
        if let Some(previous) = self.last_submit {
            tokio::time::sleep_until((previous + EDIT_INTERVAL).into()).await;
        }
        let selected = &participants[index % EDITORS];
        let writer = selected.actor.clone();
        let edit = Edit::new(index);
        let request = edit.payload(&self.route, &selected.session, &self.revision);

        let mut observers = JoinSet::new();
        for mut participant in std::mem::take(participants) {
            let route = self.route.clone();
            let edit = edit.clone();
            observers.spawn(async move {
                let index = participant.actor.index;
                let feed = participant
                    .feed
                    .as_mut()
                    .ok_or_else(|| format!("client {index} has no active stream"))?;
                let wake = feed
                    .change()
                    .await
                    .map_err(|error| format!("client {index}: {error}"))?;
                let (head, delta_read) = participant
                    .apply(&route, &[edit])
                    .await
                    .map_err(|error| format!("client {index}: {error}"))?;
                let sample = Observation {
                    index,
                    head,
                    wake,
                    delta_read,
                    visible: Instant::now(),
                };
                Ok::<_, String>((participant, sample))
            });
        }
        let submitted = Instant::now();
        let receipt = body(
            writer.post(&format!("{}/commits", self.route.managed), &request),
            StatusCode::CREATED,
            "authoritative managed commit",
        )
        .await?;
        let acknowledged = Instant::now();
        self.last_submit = Some(submitted);
        let head = Head {
            cursor: cursor(&receipt, "event_cursor")?,
            revision: text(&receipt, "resulting_content_revision")?.to_owned(),
            changeset: text(&receipt, "changeset_id")?.to_owned(),
        };
        require(
            receipt["status"] == "accepted"
                && receipt["operation_id"] == edit.operation
                && receipt["source_id"] == self.route.source
                && receipt["operation_count"] == 1
                && Uuid::parse_str(text(&receipt, "audit_event_id")?).is_ok()
                && head.cursor > self.cursor
                && head.revision != self.revision,
            "commit receipt lacked an accepted operation, revision, cursor, or audit reference",
        )?;
        let mut samples = Vec::new();
        while let Some(outcome) = observers.join_next().await {
            let (participant, sample) = outcome.map_err(|error| error.to_string())??;
            require(
                sample.head == head,
                "observer delta did not match its authoritative receipt",
            )?;
            require(
                sample.wake >= submitted,
                "observer received an unexpected earlier edit notification",
            )?;
            participants.push(participant);
            samples.push(sample);
        }
        participants.sort_by_key(|participant| participant.actor.index);
        self.cursor = head.cursor;
        self.revision.clone_from(&head.revision);
        Ok((
            Accepted {
                head,
                edit,
                writer,
                request,
                receipt,
                submitted,
                acknowledged,
            },
            samples,
        ))
    }
}

fn stats(mut samples: Vec<f64>) -> Value {
    if samples.is_empty() {
        return Value::Null;
    }
    samples.sort_by(f64::total_cmp);
    json!({
        "samples": samples.len(), "p50_ms": percentile(&samples, 50.0),
        "p95_ms": percentile(&samples, 95.0), "p99_ms": percentile(&samples, 99.0),
    })
}

fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

async fn pilot(
    tier: &str,
    count: usize,
    edits: usize,
    origin: &str,
    owner: &str,
    seed: &J,
) -> Result<(), String> {
    let cold = Instant::now();
    let route = Arc::new(Routes::new(origin, seed)?);
    let initial_revision = jstr(seed, &["layers", "edit_4326", "content_revision"])?.to_owned();
    let mut startup = JoinSet::new();
    for actor in actors(origin, owner, seed).await? {
        let route = route.clone();
        let revision = initial_revision.clone();
        startup.spawn(async move { Participant::open(actor, &route, count, &revision).await });
    }
    let mut participants = Vec::with_capacity(PARTICIPANTS);
    while let Some(result) = startup.join_next().await {
        participants.push(result.map_err(|error| error.to_string())??);
    }
    participants.sort_by_key(|participant| participant.actor.index);
    require(
        participants.len() == PARTICIPANTS
            && participants
                .iter()
                .map(|p| p.actor.user)
                .collect::<BTreeSet<_>>()
                .len()
                == PARTICIPANTS
            && participants
                .iter()
                .map(|p| &p.session)
                .collect::<BTreeSet<_>>()
                .len()
                == PARTICIPANTS,
        "expected twenty distinct identities and managed sessions",
    )?;
    let initial_cursor = participants[0].cursor;
    require(
        participants.iter().all(|p| p.cursor == initial_cursor),
        "initial snapshots did not share a cursor",
    )?;
    let reader = &participants[EDITORS];
    let denied = Edit::new(0).payload(&route, &reader.session, &initial_revision);
    expect_status(
        reader
            .actor
            .post(&format!("{}/commits", route.managed), &denied),
        StatusCode::FORBIDDEN,
        "independent reader cannot commit",
    )
    .await?;
    let startup_ms = milliseconds(cold.elapsed());

    let mut trial = Trial {
        route: route.clone(),
        cursor: initial_cursor,
        revision: initial_revision,
        last_submit: None,
    };
    let (warm, _) = trial.edit(&mut participants, 0).await?;
    let mut acknowledgements = Vec::with_capacity(edits);
    let mut wakes = Vec::new();
    let mut deltas = Vec::new();
    let mut visible = Vec::new();
    let mut intervals = Vec::new();
    let mut previous = warm.submitted;
    for index in 1..=edits {
        let (accepted, observations) = trial.edit(&mut participants, index).await?;
        require(
            observations.len() == PARTICIPANTS,
            "warm edit did not reach all participants",
        )?;
        intervals.push(milliseconds(accepted.submitted.duration_since(previous)));
        previous = accepted.submitted;
        acknowledgements.push(milliseconds(
            accepted.acknowledged.duration_since(accepted.submitted),
        ));
        for observation in observations
            .into_iter()
            .filter(|o| o.index != accepted.writer.index)
        {
            wakes.push(milliseconds(
                observation.wake.duration_since(accepted.submitted),
            ));
            deltas.push(milliseconds(
                observation.delta_read.duration_since(accepted.submitted),
            ));
            visible.push(milliseconds(
                observation.visible.duration_since(accepted.submitted),
            ));
        }
    }
    require(
        visible.len() == edits * (PARTICIPANTS - 1),
        "missing warm peer visibility sample",
    )?;

    let mut disconnected = participants.split_off(PARTICIPANTS - DISCONNECTED);
    let before_cut = trial.cursor;
    for participant in &mut disconnected {
        require(
            participant.cursor == before_cut,
            "client was behind before the disconnect",
        )?;
        participant.feed = None;
    }
    let mut backlog = Vec::with_capacity(DISCONNECTED_EDITS);
    let mut last_accepted = None;
    for index in 1..=DISCONNECTED_EDITS {
        let (accepted, observations) = trial.edit(&mut participants, edits + index).await?;
        require(
            observations.len() == PARTICIPANTS - DISCONNECTED,
            "edit missed a connected client",
        )?;
        backlog.push(accepted.edit.clone());
        last_accepted = Some(accepted);
    }
    let latest = last_accepted.ok_or_else(|| "missing partition receipt".to_owned())?;
    latest.verify_retry(&route).await?;
    let backlog = Arc::new(backlog);
    let mut reconnect = JoinSet::new();
    for mut participant in disconnected {
        let route = route.clone();
        let backlog = backlog.clone();
        reconnect.spawn(async move {
            let start = Instant::now();
            let (head, _) = participant.apply(&route, &backlog).await?;
            let recovered_ms = milliseconds(start.elapsed());
            participant.quiet(&route).await?;
            participant.subscribe(&route).await?;
            Ok::<_, String>((participant, head, recovered_ms))
        });
    }
    let mut recovered = Vec::new();
    while let Some(result) = reconnect.join_next().await {
        let (participant, head, elapsed) = result.map_err(|error| error.to_string())??;
        require(
            head == latest.head,
            "reconnected client replayed a different head",
        )?;
        participants.push(participant);
        recovered.push(elapsed);
    }
    participants.sort_by_key(|participant| participant.actor.index);
    require(recovered.len() == DISCONNECTED, "missing reconnect sample")?;
    let (resumed, observations) = trial
        .edit(&mut participants, edits + DISCONNECTED_EDITS + 1)
        .await?;
    resumed.verify_retry(&route).await?;
    require(
        observations.len() == PARTICIPANTS
            && participants.iter().all(|p| {
                p.cursor == trial.cursor && p.applied.len() == edits + DISCONNECTED_EDITS + 2
            }),
        "reconnected peers lost, duplicated, or missed an edit",
    )?;

    println!(
        "SPEC064_COLLABORATION {}",
        json!({
            "scope": "headless revision-pinned HTTP on local loopback",
            "tier": tier, "initial_editable_features": count, "fixture_seed": SEED,
            "authenticated_clients": PARTICIPANTS, "editors": EDITORS, "readers": PARTICIPANTS - EDITORS,
            "live_sse_sessions": PARTICIPANTS, "warmup_writes": 1,
            "measured_writes": edits, "target_write_interval_ms": 1000, "startup_ms": startup_ms,
            "submit_interval": stats(intervals),
            "submit_to_commit_ack": stats(acknowledgements), "submit_to_peer_sse_wake": stats(wakes),
            "submit_to_peer_delta": stats(deltas), "submit_to_peer_visible_feature": stats(visible),
            "disconnect": {"clients": DISCONNECTED, "accepted_writes": DISCONNECTED_EDITS,
                "reconnect_to_verified_delta_and_visible_features": stats(recovered),
                "post_reconnect_edit_visible_to_all": true},
        })
    );
    Ok(())
}

#[test]
#[ignore = "requires an isolated loopback PostGIS and the exact built Rust API"]
fn spec064_collaboration_loopback() {
    let tier = std::env::var("OVG_SPEC064_COLLAB_TIER").unwrap_or_else(|_| "30k".to_owned());
    assert!(
        matches!(tier.as_str(), "10k" | "30k" | "100k" | "1m"),
        "unsupported collaboration tier"
    );
    let count = scale_count(&tier).expect("known collaboration tier");
    let edits = std::env::var("OVG_SPEC064_COLLAB_EDITS")
        .unwrap_or_else(|_| "60".to_owned())
        .parse::<usize>()
        .expect("OVG_SPEC064_COLLAB_EDITS must be an integer");
    assert!(
        (1..=120).contains(&edits),
        "OVG_SPEC064_COLLAB_EDITS must be in 1..=120"
    );
    native_fixture::run(SEED, &[], count, |rt, fixture| {
        rt.block_on(pilot(
            &tier,
            count,
            edits,
            fixture.origin,
            fixture.owner,
            fixture.seed,
        ))
    });
}
