use http::StatusCode;
use openvietgis_api_rust::{build_router, AppConfig, AppState};
use ovg_storage::tenancy::TenantTx;
use serde_json::{json, Value};
use std::{net::SocketAddr, time::Duration};
use url::Url;
use uuid::Uuid;

use crate::assignment_outbox::common;
use crate::numbering_fixture::{expect, setup};
use crate::support::{self, Env, Who};

async fn submit(env: &Env, building: Uuid) -> Uuid {
    let sent = expect(
        env.post(
            Who::Owner,
            &format!("{}/survey/sync", env.hn()),
            json!({"operations":[{
                "client_uuid":Uuid::new_v4(),"building_id":building,
                "x":20,"y":-10,"crs_code":3857,"condition":"house","photo_artifact_ids":[]
            }]}),
        )
        .await,
        StatusCode::OK,
    );
    sent["applied"][0].as_str().unwrap().parse().unwrap()
}

async fn accept(env: &Env, survey: Uuid) {
    expect(
        env.post(
            Who::Owner,
            &format!("{}/surveys/{survey}/review", env.hn()),
            json!({"expected_revision":1,"decision":"accepted"}),
        )
        .await,
        StatusCode::OK,
    );
}

async fn verify_completion_relay_gate(env: &Env) {
    let mut dsn = Url::parse(&std::env::var("OVG_HN_TEST_ADMIN_URL").unwrap()).unwrap();
    assert_eq!(dsn.host_str(), Some("127.0.0.1"));
    assert_eq!(dsn.port(), Some(54330));
    assert_eq!(dsn.path(), "/openvietgis_test");
    let login = format!("hn_complete_{}", Uuid::new_v4().simple());
    let password = Uuid::new_v4().simple().to_string();
    sqlx::raw_sql(&format!(
        "CREATE ROLE {login} LOGIN PASSWORD '{password}' NOSUPERUSER NOBYPASSRLS NOINHERIT;
         GRANT USAGE ON SCHEMA house_numbering TO {login};
         GRANT EXECUTE ON FUNCTION house_numbering.assignment_relay_scope() TO {login};
         GRANT SELECT (kind) ON house_numbering.assignment_outbox TO {login};"
    ))
    .execute(&env.admin)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO house_numbering.assignment_relay_bindings
             (organization_id,login_role,binding_id,enabled)
         VALUES ($1,$2::text::name,'completion-stage',true)",
    )
    .bind(env.org)
    .bind(&login)
    .execute(&env.admin)
    .await
    .unwrap();
    dsn.set_username(&login).unwrap();
    dsn.set_password(Some(&password)).unwrap();
    let relay = sqlx::PgPool::connect(dsn.as_str()).await.unwrap();
    let completions = "SELECT count(kind) FROM house_numbering.assignment_outbox
                       WHERE kind='survey_completed'";
    let hidden: i64 = sqlx::query_scalar(completions)
        .fetch_one(&relay)
        .await
        .unwrap();
    assert_eq!(hidden, 0);
    sqlx::query("UPDATE house_numbering.assignment_relay_bindings SET allow_completion=true WHERE organization_id=$1")
        .bind(env.org)
        .execute(&env.admin)
        .await
        .unwrap();
    let visible: i64 = sqlx::query_scalar(completions)
        .fetch_one(&relay)
        .await
        .unwrap();
    assert_eq!(visible, 1);
}

#[tokio::test]
#[ignore = "requires a disposable migrated PostGIS fixture"]
async fn survey_completion_is_explicit_scoped_revision_bound_and_idempotent() {
    let seed = common::seed().await;
    let admin = sqlx::PgPool::connect(&std::env::var("OVG_HN_TEST_ADMIN_URL").unwrap())
        .await
        .unwrap();
    let (owner, editor) = (seed.a.0, seed.b.0);
    let [owner_cookie, editor_cookie] = seed.tokens.map(|token| format!("ovg_session={token}"));
    let http_cookie = owner_cookie.clone();
    let mut env = support::from_fixture_parts(
        seed.pool.clone(),
        admin,
        seed.org,
        seed.project,
        [owner_cookie, editor_cookie, String::new()],
        None,
    );
    expect(
        env.post(
            Who::Owner,
            &format!("{}/assignments/{}/complete", env.hn(), Uuid::new_v4()),
            json!({"expected_revision":1,"request_id":Uuid::new_v4(),"confirmed":true}),
        )
        .await,
        StatusCode::NOT_FOUND,
    );
    env.app = build_router(
        AppState::new(
            AppConfig {
                api_public_base_url: "https://gis.example.invalid".into(),
                session_cookie_secure: true,
                csrf_secret: Some("fixture-csrf-secret".into()),
                house_numbering_completion_candidate: true,
                ..AppConfig::default()
            },
            Some(seed.pool.clone()),
        )
        .unwrap(),
    );
    let world = setup(&env).await;
    let assigned = expect(
        env.post(
            Who::Owner,
            &format!("{}/assignments", world.base),
            json!({"scope_kind":"route","scope_id":world.route,"assignee_actor_id":owner,
                   "starts_on":"2020-01-01","target_count":1}),
        )
        .await,
        StatusCode::CREATED,
    );
    let id: Uuid = assigned["id"].as_str().unwrap().parse().unwrap();
    let path = format!("{}/assignments/{id}", world.base);
    let completed = format!("{path}/complete");
    let link = format!("{path}/survey-links");
    let close = |revision, request_id| json!({"expected_revision":revision,"request_id":request_id,"confirmed":true});
    let link_body =
        |revision, survey_id| json!({"expected_revision":revision,"survey_id":survey_id});
    expect(
        env.post(Who::Member, &completed, close(1, Uuid::new_v4()))
            .await,
        StatusCode::FORBIDDEN,
    );
    let without_target = expect(
        env.post(
            Who::Owner,
            &format!("{}/assignments", world.base),
            json!({"scope_kind":"route","scope_id":world.route,"assignee_actor_id":owner,
                   "starts_on":"2020-01-01"}),
        )
        .await,
        StatusCode::CREATED,
    );
    expect(
        env.post(
            Who::Owner,
            &format!(
                "{}/assignments/{}/complete",
                world.base,
                without_target["id"].as_str().unwrap()
            ),
            close(1, Uuid::new_v4()),
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    expect(
        env.post(Who::Owner, &completed, close(1, Uuid::new_v4()))
            .await,
        StatusCode::CONFLICT,
    );

    let survey = submit(&env, world.building).await;
    expect(
        env.post(Who::Owner, &link, link_body(1, survey)).await,
        StatusCode::CONFLICT,
    );
    accept(&env, survey).await;
    expect(
        env.post(Who::Owner, &link, link_body(1, survey)).await,
        StatusCode::CREATED,
    );
    expect(
        env.post(Who::Owner, &link, link_body(1, survey)).await,
        StatusCode::OK,
    );

    // The shared fixture doesn't enable installation-wide self-service creation.
    // Seed the second tenant through the same authenticated TenantTx as the first.
    let mut tenant = TenantTx::begin(&seed.pool, owner, seed.a.1, "Survey QA owner")
        .await
        .unwrap();
    let slug = support::unique("completion-foreign");
    let (foreign, _) = tenant
        .create_organization("Foreign completion scope", &slug)
        .await
        .unwrap();
    let foreign_project = tenant
        .create_project(foreign.id, None, "Foreign completion project", &slug)
        .await
        .unwrap();
    tenant.commit().await.unwrap();
    let foreign_org = format!("/api/v1/organizations/{}", foreign.id);
    let foreign_project = format!("{foreign_org}/projects/{}", foreign_project.id);
    let other_manifest = expect(
        env.post(
            Who::Owner,
            &format!("{foreign_org}/extensions/official/house_numbering/register"),
            json!({}),
        )
        .await,
        StatusCode::CREATED,
    );
    expect(
        env.post(
            Who::Owner,
            &format!("{foreign_project}/extensions/activations"),
            json!({"manifest_id":other_manifest["id"]}),
        )
        .await,
        StatusCode::CREATED,
    );
    expect(
        env.post(
            Who::Owner,
            &format!("{foreign_project}/modules/house-numbering/assignments/{id}/complete"),
            close(1, Uuid::new_v4()),
        )
        .await,
        StatusCode::NOT_FOUND,
    );

    for (revision, assignee) in [(1, editor), (2, owner)] {
        expect(
            env.patch(
                Who::Owner,
                &path,
                json!({"expected_revision":revision,"assignee_actor_id":assignee}),
            )
            .await,
            StatusCode::OK,
        );
    }
    expect(
        env.post(Who::Owner, &link, link_body(3, survey)).await,
        StatusCode::CONFLICT,
    );
    expect(
        env.post(Who::Owner, &completed, close(3, Uuid::new_v4()))
            .await,
        StatusCode::CONFLICT,
    );

    let source = env
        .seed_source(
            "Point",
            "completion-new-building",
            "POINT(21 -10)",
            json!({"min_x":21,"min_y":-10,"max_x":21,"max_y":-10,"crs_code":3857}),
        )
        .await;
    let building = expect(
        env.post(
            Who::Owner,
            &format!("{}/buildings", world.base),
            json!({"route_id":world.route,"source_id":source,"feature_id":"completion-new-building",
                   "eligibility":"eligible"}),
        )
        .await,
        StatusCode::CREATED,
    );
    let building: Uuid = building["id"].as_str().unwrap().parse().unwrap();
    let current = submit(&env, building).await;
    accept(&env, current).await;
    expect(
        env.post(Who::Owner, &link, link_body(3, current)).await,
        StatusCode::CREATED,
    );

    let reserved: Uuid = sqlx::query_scalar(
        "INSERT INTO house_numbering.assignment_outbox (
            organization_id,project_id,assignment_id,assignment_revision,occurred_at
         ) VALUES ($1,$2,$3,4,now()) RETURNING id",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    let request = Uuid::new_v4();
    expect(
        env.post(
            Who::Owner,
            &completed,
            json!({"expected_revision":3,"request_id":request,"confirmed":false}),
        )
        .await,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    expect(
        env.post(Who::Owner, &completed, close(3, request)).await,
        StatusCode::INTERNAL_SERVER_ERROR,
    );
    let state: (i64, bool) = sqlx::query_as(
        "SELECT a.revision, EXISTS(SELECT 1 FROM house_numbering.assignment_completions c
         WHERE c.assignment_id=a.id) FROM house_numbering.assignments a WHERE a.id=$1",
    )
    .bind(id)
    .fetch_one(&env.admin)
    .await
    .unwrap();
    assert_eq!(state, (3, false));
    sqlx::query("DELETE FROM house_numbering.assignment_outbox WHERE id=$1")
        .bind(reserved)
        .execute(&env.admin)
        .await
        .unwrap();

    // Produce the actual completion through the GIS HTTP listener before wire delivery.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let router = env.app.clone();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .unwrap();
    let csrf: Value = client
        .get(format!("{origin}/api/v1/auth/csrf"))
        .header("cookie", http_cookie.as_str())
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut receipts = Vec::new();
    for expected_status in [StatusCode::CREATED, StatusCode::OK] {
        let response = client
            .post(format!("{origin}{completed}"))
            .header("cookie", http_cookie.as_str())
            .header("x-openvietgis-csrf", csrf["token"].as_str().unwrap())
            .json(&close(3, request))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), expected_status);
        receipts.push(response.json::<Value>().await.unwrap());
    }
    server.abort();
    let [receipt, replay]: [Value; 2] = receipts.try_into().unwrap();
    assert_eq!(receipt, replay);
    assert_eq!(receipt["completion_revision"], 4);
    assert_eq!(receipt["accepted_buildings"], 1);
    expect(
        env.post(Who::Owner, &completed, close(3, Uuid::new_v4()))
            .await,
        StatusCode::CONFLICT,
    );
    expect(
        env.patch(
            Who::Owner,
            &path,
            json!({"expected_revision":4,"assignee_actor_id":editor}),
        )
        .await,
        StatusCode::CONFLICT,
    );

    let events: Vec<(i64, String)> = sqlx::query_as(
        "SELECT assignment_revision,kind FROM house_numbering.assignment_outbox
         WHERE organization_id=$1 AND project_id=$2 AND assignment_id=$3
         ORDER BY assignment_revision",
    )
    .bind(env.org)
    .bind(env.project)
    .bind(id)
    .fetch_all(&env.admin)
    .await
    .unwrap();
    assert_eq!(
        events,
        vec![
            (1, "survey_assigned".into()),
            (2, "survey_assigned".into()),
            (3, "survey_assigned".into()),
            (4, "survey_completed".into())
        ]
    );
    verify_completion_relay_gate(&env).await;
}
