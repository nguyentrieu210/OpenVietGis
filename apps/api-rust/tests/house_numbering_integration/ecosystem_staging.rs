//! GitHub-only GIS stages for the shared OpenViet staging lifecycle.
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use http::{Method, StatusCode};
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use reqwest::{Client, Url};
use serde_json::{json, Value};
use sqlx::PgPool;
use tokio::process::Command;
use uuid::Uuid;

use crate::assignment_outbox::common;
use crate::support::unique;

struct Api {
    client: Client,
    origin: String,
}

struct Session {
    cookie: String,
    csrf: String,
}

impl Api {
    async fn session(&self, token: String) -> Session {
        let cookie = format!("ovg_session={token}");
        let value: Value = self
            .client
            .get(format!("{}/api/v1/auth/csrf", self.origin))
            .header("cookie", cookie.as_str())
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        Session {
            cookie,
            csrf: value["token"].as_str().unwrap().to_owned(),
        }
    }

    async fn call(
        &self,
        session: &Session,
        method: Method,
        path: &str,
        body: Option<Value>,
        expected: StatusCode,
    ) -> Value {
        let mut req = self
            .client
            .request(method, format!("{}{path}", self.origin))
            .header("cookie", session.cookie.as_str());
        if let Some(body) = body {
            req = req
                .header("x-openvietgis-csrf", session.csrf.as_str())
                .json(&body);
        }
        let response = req.send().await.unwrap();
        let status = response.status();
        let payload: Value = response.json().await.unwrap();
        assert_eq!(status, expected, "{path}: {payload}");
        payload
    }

    async fn create(&self, session: &Session, path: &str, body: Value) -> Value {
        self.call(session, Method::POST, path, Some(body), StatusCode::CREATED)
            .await
    }
}

fn isolated_dsn(var: &str, role: &str) -> String {
    let raw = std::env::var(var).unwrap_or_else(|_| panic!("missing {var}"));
    let url = Url::parse(&raw).unwrap_or_else(|_| panic!("invalid {var}"));
    assert!(
        matches!(url.scheme(), "postgres" | "postgresql")
            && url.host_str() == Some("127.0.0.1")
            && url.port() == Some(54330)
            && url.path() == "/openvietgis_test"
            && url.username() == role
            && url.query().is_none()
            && url.fragment().is_none(),
        "{var} must select the disposable PostGIS fixture and expected role"
    );
    raw
}

struct Handoff {
    path: PathBuf,
    hook: Option<PathBuf>,
}

impl Handoff {
    fn new() -> Self {
        let temp = PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap())
            .canonicalize()
            .unwrap();
        let path = PathBuf::from(std::env::var_os("OVG_GIS_STAGING_WITNESS").unwrap());
        assert!(path.is_absolute() && !path.exists());
        let parent = path.parent().unwrap().canonicalize().unwrap();
        assert!(parent.starts_with(temp));
        let hook = std::env::var_os("OVG_GIS_STAGING_HOOK").map(PathBuf::from);
        if let Some(hook) = &hook {
            assert!(hook.is_absolute() && hook.is_file());
        }
        Self {
            path: parent.join(path.file_name().unwrap()),
            hook,
        }
    }

    async fn publish(&self, phase: &str, witness: &mut Value) {
        witness["phase"] = json!(phase);
        let file = self.path.with_extension(Uuid::new_v4().to_string());
        std::fs::write(&file, serde_json::to_string(witness).unwrap()).unwrap();
        std::fs::rename(&file, &self.path).unwrap();
        println!("GIS staging phase {phase}: witness ready");
        if let Some(hook) = &self.hook {
            let mut command = Command::new("bash");
            command
                .kill_on_drop(true)
                .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
                .arg(hook)
                .arg(phase)
                .arg(&self.path);
            let result = tokio::time::timeout(Duration::from_secs(300), command.status())
                .await
                .expect("staging hook timed out")
                .expect("could not start staging hook");
            assert!(result.success(), "staging hook failed at {phase}");
        }
    }
}

fn uuid(value: &Value) -> Uuid {
    value.as_str().unwrap().parse().unwrap()
}

async fn event(
    admin: &PgPool,
    org: Uuid,
    project: Uuid,
    assignment: Uuid,
    revision: i64,
    kind: &str,
) -> Uuid {
    sqlx::query_scalar(
        "SELECT id FROM house_numbering.assignment_outbox
         WHERE organization_id=$1 AND project_id=$2 AND assignment_id=$3
           AND assignment_revision=$4 AND kind=$5 AND version=1",
    )
    .bind(org)
    .bind(project)
    .bind(assignment)
    .bind(revision)
    .bind(kind)
    .fetch_one(admin)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires the dedicated GitHub Actions PostGIS fixture"]
async fn gis_survey_lifecycle_for_ecosystem() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("OVG085_TEST_ISOLATED").as_deref(), Ok("1"));
    assert_eq!(std::env::var("OVG_GIS_STAGING_ENV").as_deref(), Ok("qa"));
    let _ = isolated_dsn("OVG085_TEST_RUNTIME_URL", "openvietgis_runtime");
    let admin_dsn = isolated_dsn("OVG_HN_TEST_ADMIN_URL", "openvietgis");
    let handoff = Handoff::new();
    let config = AppConfig {
        api_public_base_url: "https://gis.example.invalid".into(),
        session_cookie_secure: true,
        ..AppConfig::from_env()
    };
    assert!(config.house_numbering_completion_candidate);

    // Existing SPEC 085 fixture creates isolated, scoped sessions through the storage
    // identity/tenant paths. Domain requests below use real HTTP and PostGIS.
    let seed = common::seed().await;
    let admin = PgPool::connect(&admin_dsn).await.unwrap();
    let org = seed.org;
    let field_user = seed.b.0;
    let [manager_token, field_token] = seed.tokens;
    let app = build_router(AppState::new(config, Some(seed.pool)).unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api = Api {
        client: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap(),
        origin: format!("http://{}", listener.local_addr().unwrap()),
    };
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let manager = api.session(manager_token).await;
    let surveyor = api.session(field_token).await;
    let org_base = format!("/api/v1/organizations/{org}");
    let project = uuid(
        &api.create(
            &manager,
            &format!("{org_base}/projects"),
            json!({"name":"OpenViet ecosystem QA survey","slug":unique("ecosystem-survey")}),
        )
        .await["id"],
    );
    let project_base = format!("{org_base}/projects/{project}");
    let membership: Uuid = sqlx::query_scalar(
        "SELECT id FROM org.organization_memberships
         WHERE organization_id=$1 AND user_id=$2 AND status='active'",
    )
    .bind(org)
    .bind(field_user)
    .fetch_one(&admin)
    .await
    .unwrap();
    api.create(
        &manager,
        &format!("{org_base}/grants"),
        json!({"subject_kind":"membership","subject_id":membership,"scope_kind":"project",
               "project_id":project,"role":"editor"}),
    )
    .await;

    let manifest = api
        .create(
            &manager,
            &format!("{org_base}/extensions/official/house_numbering/register"),
            json!({}),
        )
        .await;
    api.create(
        &manager,
        &format!("{project_base}/extensions/activations"),
        json!({"manifest_id":manifest["id"]}),
    )
    .await;

    let spatial = format!("{project_base}/spatial/sources");
    let lines = api
        .create(
            &manager,
            &spatial,
            json!({"reference_key":"reference_lines_4326","name":"Synthetic QA survey lines"}),
        )
        .await;
    let points = api
        .create(
            &manager,
            &spatial,
            json!({"reference_key":"reference_points_4326","name":"Synthetic QA survey points"}),
        )
        .await;
    let layer = api
        .create(
            &manager,
            &format!("{project_base}/layers"),
            json!({"source_id":points["resource_id"],"name":"Synthetic QA survey map"}),
        )
        .await;
    let layer_id = uuid(&layer["resource_id"]);
    let pins = &points["new_revision"];
    let content_pin = pins["content_revision"].as_str().unwrap();
    let schema_pin = pins["schema_revision"].as_str().unwrap();
    let feature = api
        .call(
            &surveyor,
            Method::GET,
            &format!(
                "{project_base}/layers/{layer_id}/features/point-000001?content_revision={content_pin}&schema_revision={schema_pin}&response_crs=4326"
            ),
            None,
            StatusCode::OK,
        )
        .await;
    let geometry = &feature["feature"]["geometry"];
    assert_eq!(geometry["type"], "Point");
    assert_eq!(feature["context"]["response_crs"]["code"], 4326);
    let x = geometry["coordinates"][0].as_f64().unwrap();
    let y = geometry["coordinates"][1].as_f64().unwrap();
    assert!((106.6 - x).abs() < 1e-8 && (10.7 - y).abs() < 1e-8);
    let base = format!("{project_base}/modules/house-numbering");
    let route = api
        .create(
            &manager,
            &format!("{base}/routes"),
            json!({"name":"Synthetic ecosystem QA route","route_type":"street",
                   "source_id":lines["resource_id"],"feature_id":"line-000001",
                   "direction_state":"forward","status":"confirmed","source_label":"QA fixture"}),
        )
        .await;
    let route = uuid(&route["id"]);
    let building = api
        .create(
            &manager,
            &format!("{base}/buildings"),
            json!({"route_id":route,"source_id":points["resource_id"],
                   "feature_id":"point-000001","eligibility":"eligible"}),
        )
        .await;
    let building = uuid(&building["id"]);
    let mut witness = json!({
        "version":1,
        "gis_organization_id":org,
        "gis_project_id":project,
        "gis_route_id":route,
        "gis_building_id":building,
        "gis_map_layer_id":layer_id,
        "coordinate":{"x":x,"y":y,"crs_code":4326}
    });
    handoff.publish("project-ready", &mut witness).await;

    let assignment = api
        .create(
            &manager,
            &format!("{base}/assignments"),
            json!({"scope_kind":"route","scope_id":route,"assignee_actor_id":field_user,
                   "starts_on":"2020-01-01","target_count":1}),
        )
        .await;
    let assignment_id = uuid(&assignment["id"]);
    let assignment_path = format!("{base}/assignments/{assignment_id}");
    let assigned_revision = assignment["revision"].as_i64().unwrap();
    assert_eq!(assigned_revision, 1);
    let assigned_id = event(
        &admin,
        org,
        project,
        assignment_id,
        assigned_revision,
        "survey_assigned",
    )
    .await;
    witness["gis_assignment_id"] = json!(assignment_id);
    witness["assigned_revision"] = json!(assigned_revision);
    witness["assigned_event_id"] = json!(assigned_id);
    handoff.publish("survey-assigned", &mut witness).await;

    let submitted = api
        .call(
            &surveyor,
            Method::POST,
            &format!("{base}/survey/sync"),
            Some(json!({"operations":[{
                "client_uuid":Uuid::new_v4(),"building_id":building,"condition":"house",
                "x":x,"y":y,"crs_code":4326,"gps_accuracy_m":3,"photo_artifact_ids":[]
            }]})),
            StatusCode::OK,
        )
        .await;
    let survey = uuid(&submitted["applied"][0]);
    assert_eq!(submitted["conflicts"], json!([]));
    let review_path = format!("{base}/surveys/{survey}/review");
    let review = json!({"expected_revision":1,"decision":"accepted"});
    api.call(
        &surveyor,
        Method::POST,
        &review_path,
        Some(review.clone()),
        StatusCode::FORBIDDEN,
    )
    .await;
    api.call(
        &manager,
        Method::POST,
        &review_path,
        Some(review),
        StatusCode::OK,
    )
    .await;
    let readback = api
        .call(
            &manager,
            Method::GET,
            &format!("{base}/surveys?state=accepted"),
            None,
            StatusCode::OK,
        )
        .await;
    let record = &readback["items"][0];
    assert_eq!(record["id"], json!(survey));
    assert_eq!(record["building_id"], json!(building));
    assert_eq!(record["recorded_by_actor_id"], json!(field_user));
    assert_eq!(record["submitted_by_actor_id"], json!(field_user));
    assert_eq!(record["crs_code"], 4326);
    assert!((record["point_x"].as_f64().unwrap() - x).abs() < 1e-8);
    assert!((record["point_y"].as_f64().unwrap() - y).abs() < 1e-8);
    assert!(record["gps_deviation_m"].as_f64().unwrap() < 0.01);

    api.create(
        &manager,
        &format!("{assignment_path}/survey-links"),
        json!({"expected_revision":assigned_revision,"survey_id":survey}),
    )
    .await;
    let complete_path = format!("{assignment_path}/complete");
    let close =
        json!({"expected_revision":assigned_revision,"request_id":Uuid::new_v4(),"confirmed":true});
    api.call(
        &surveyor,
        Method::POST,
        &complete_path,
        Some(close.clone()),
        StatusCode::FORBIDDEN,
    )
    .await;
    let receipt = api.create(&manager, &complete_path, close.clone()).await;
    let replay = api
        .call(
            &manager,
            Method::POST,
            &complete_path,
            Some(close),
            StatusCode::OK,
        )
        .await;
    assert_eq!(receipt, replay);
    assert_eq!(receipt["accepted_buildings"], 1);
    let completed_revision = receipt["completion_revision"].as_i64().unwrap();
    assert_eq!(completed_revision, assigned_revision + 1);
    let completed_id = event(
        &admin,
        org,
        project,
        assignment_id,
        completed_revision,
        "survey_completed",
    )
    .await;
    assert_ne!(completed_id, assigned_id);
    witness["gis_survey_id"] = json!(survey);
    witness["completed_revision"] = json!(completed_revision);
    witness["completed_event_id"] = json!(completed_id);
    handoff.publish("survey-completed", &mut witness).await;
    server.abort();
}
