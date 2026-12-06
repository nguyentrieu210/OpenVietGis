//! SPEC 092 data rules on real PostGIS: domains, subtypes, calculation and constraint rules
//! are enforced inside the commit (not only in the browser form), the rules document is
//! versioned and validated, and existing violations can be listed.
//!
//! Self-seeding (a fresh user, organization, project and manual Polygon layer per test), but it
//! writes, so it needs a disposable migrated database (never live data):
//! OVG085_TEST_ISOLATED=1 OVG085_TEST_RUNTIME_URL=postgres://openvietgis_runtime@...
//! cargo test -p ovg-storage --test spec092_data_rules -- --ignored
use ovg_storage::catalog::{ManualFieldInput, ProjectRead};
use ovg_storage::editing::field_calc::FieldCalculation;
use ovg_storage::editing::rules::RulesUpdate;
use ovg_storage::editing::{CommitRequest, EditError, EditScope, Guard, Permission};
use ovg_storage::identity::{complete_oidc_login, ExternalIdentityClaims};
use ovg_storage::tenancy::TenantTx;
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::{json, Value};
use uuid::Uuid;

fn env(name: &str) -> String {
    assert_eq!(
        std::env::var("OVG085_TEST_ISOLATED").as_deref(),
        Ok("1"),
        "never run against production data"
    );
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

struct Fixture {
    pool: DbPool,
    actor: Uuid,
    session: Uuid,
    org: Uuid,
    project: Uuid,
    source: Uuid,
}

async fn fixture() -> Fixture {
    let pool = DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
        .await
        .unwrap();
    let tag = Uuid::new_v4().simple().to_string()[..12].to_owned();
    let claims = ExternalIdentityClaims {
        issuer: format!("https://idm.spec092.test/{tag}"),
        subject: "land-officer".into(),
        display_name: "SPEC092 cán bộ địa chính".into(),
        email: None,
        email_verified: false,
    };
    let Ok(login) = complete_oidc_login(&pool, &claims, 3600, true).await else {
        panic!("login failed");
    };
    let (actor, session) = (login.user_id, login.session_id);
    let mut tx = TenantTx::begin(&pool, actor, session, "SPEC092")
        .await
        .unwrap();
    let (org, _) = tx
        .create_organization("SPEC092 Địa chính", &format!("spec092-{tag}"))
        .await
        .unwrap();
    let project = tx
        .create_project(org.id, None, "Thửa đất", &format!("thua-{tag}"))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut read = ProjectRead::begin_edit(&pool, org.id, project.id, actor, session)
        .await
        .unwrap();
    let field = |id: &str, field_type: &str| ManualFieldInput {
        field_id: id.into(),
        name: id.into(),
        field_type: field_type.into(),
        nullable: true,
    };
    let created = read
        .create_manual_layer(
            Uuid::new_v4(),
            "Thửa đất",
            "Polygon",
            &[
                field("nhom", "text"),
                field("loai_dat", "text"),
                field("so_to", "integer"),
                field("dien_tich", "decimal"),
                field("ghi_chu", "text"),
            ],
            "SPEC092",
        )
        .await
        .unwrap();
    read.commit().await.unwrap();
    let source = created["source_id"].as_str().unwrap().parse().unwrap();
    Fixture {
        pool,
        actor,
        session,
        org: org.id,
        project: project.id,
        source,
    }
}

fn code(error: &EditError) -> &str {
    match error {
        EditError::Platform { code, .. } => code,
        other => panic!("unexpected error class: {other:?}"),
    }
}

/// Rule ids of a DATA_RULE_VIOLATION, in report order.
fn violated(error: &EditError) -> Vec<String> {
    match error {
        EditError::Platform {
            code: "DATA_RULE_VIOLATION",
            details: Some(details),
            ..
        } => {
            assert_eq!(details["draft_preserved"], true);
            details["violations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["rule"].as_str().unwrap().to_owned())
                .collect()
        }
        other => panic!("DATA_RULE_VIOLATION expected: {other:?}"),
    }
}

/// Square polygon (lon/lat) with its lower-left corner at (x, y).
fn square(x: f64, y: f64, size: f64) -> Value {
    json!({"type": "Polygon", "coordinates": [[
        [x, y], [x + size, y], [x + size, y + size], [x, y + size], [x, y]]]})
}

fn create(feature: &str, size: f64, properties: Value) -> Value {
    json!({"op_type": "create", "feature_id": feature,
           "geometry": square(105.8, 21.0, size), "properties": properties})
}

/// Domains from the land-use code list, a sheet-number range, a subtype and two rules.
fn parcel_rules(source: Uuid, max_sheet: i64) -> Value {
    json!({
        "domains": [
            {"id": "loai_dat", "name": "Loại đất", "field_type": "text", "kind": "coded",
             "codes": [{"code": "ONT", "label": "Đất ở tại nông thôn"},
                       {"code": "ODT", "label": "Đất ở tại đô thị"},
                       {"code": "LUC", "label": "Đất chuyên trồng lúa"},
                       {"code": "CLN", "label": "Đất trồng cây lâu năm"},
                       {"code": "RSX", "label": "Đất rừng sản xuất"}]},
            {"id": "dat_o", "name": "Đất ở", "field_type": "text", "kind": "coded",
             "codes": [{"code": "ONT"}, {"code": "ODT"}]},
            {"id": "to_ban_do", "name": "Tờ bản đồ", "field_type": "integer", "kind": "range",
             "min": 1, "max": max_sheet}
        ],
        "sources": {source.to_string(): {
            "field_domains": {"loai_dat": "loai_dat", "so_to": "to_ban_do"},
            "subtype": {"field": "nhom", "values": [
                {"code": "o", "label": "Đất ở", "defaults": {"loai_dat": "ONT", "so_to": 1},
                 "domains": {"loai_dat": "dat_o"}},
                {"code": "nn", "label": "Nông nghiệp", "defaults": {"loai_dat": "LUC"}}
            ]},
            "attribute_rules": [
                {"id": "dien_tich_tinh", "name": "Diện tích tự tính", "kind": "calculation",
                 "field": "dien_tich", "expression": "round($area, 2)"},
                {"id": "dt_toi_thieu", "name": "Diện tích tối thiểu", "kind": "constraint",
                 "expression": "\"dien_tich\" >= 30",
                 "message": "Thửa đất phải từ 30 m² trở lên"}
            ]
        }}
    })
}

impl Fixture {
    /// An edit scope whose project context is bound (authorize sets the project GUC that RLS
    /// reads), so the test can also query the source and its features directly.
    async fn scope(&self, guard: Guard) -> EditScope<'_> {
        let mut scope = EditScope::begin(
            &self.pool,
            self.org,
            self.project,
            self.actor,
            self.session,
            guard,
        )
        .await
        .unwrap();
        scope.authorize(Permission::Read).await.unwrap();
        scope
    }

    async fn put_rules(&self, base_revision: i32, document: Value) -> Result<Value, EditError> {
        let update: RulesUpdate =
            serde_json::from_value(json!({"base_revision": base_revision, "document": document}))
                .unwrap();
        let mut scope = self.scope(Guard::ScopedDenied).await;
        match scope.put_rules(update).await {
            Ok(value) => {
                scope.commit().await.unwrap();
                Ok(value)
            }
            Err(error) => {
                scope.rollback().await.unwrap();
                Err(error)
            }
        }
    }

    async fn commit(&self, operations: Vec<Value>) -> Result<Value, EditError> {
        self.commit_to(self.source, operations).await
    }

    async fn commit_to(&self, source: Uuid, operations: Vec<Value>) -> Result<Value, EditError> {
        let mut scope = self.scope(Guard::ScopedAllowed).await;
        let (content, schema): (String, String) = sqlx::query_as(
            "SELECT content_revision, schema_revision FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(source)
        .fetch_one(&mut **scope.tx_mut())
        .await
        .unwrap();
        let request: CommitRequest = serde_json::from_value(json!({
            "operation_id": Uuid::new_v4().to_string(), "base_content_revision": content,
            "base_schema_revision": schema, "summary": "SPEC092 data rules",
            "operations": operations,
        }))
        .unwrap();
        match scope.commit_changeset(source, request).await {
            Ok(value) => {
                scope.commit().await.unwrap();
                Ok(value)
            }
            Err(error) => {
                scope.rollback().await.unwrap();
                Err(error)
            }
        }
    }

    /// Stored attributes and the PostGIS ellipsoidal area of one feature, if it exists.
    async fn stored(&self, feature: &str) -> Option<(Value, f64)> {
        let mut scope = self.scope(Guard::Read).await;
        let row: Option<(Value, f64)> = sqlx::query_as(
            "SELECT attributes, ST_Area(geometry::geography) FROM spatial.reference_features
             WHERE organization_id=$1 AND project_id=$2 AND source_id=$3 AND feature_id=$4",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(self.source)
        .bind(feature)
        .fetch_optional(&mut **scope.tx_mut())
        .await
        .unwrap();
        scope.commit().await.unwrap();
        row
    }
}

fn decimal(value: &Value) -> f64 {
    value
        .as_str()
        .expect("decimal is stored as text")
        .parse()
        .unwrap()
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn rules_are_enforced_on_the_server_at_commit() {
    let f = fixture().await;
    // Without rules, anything typed goes through.
    f.commit(vec![create(
        "free",
        0.0001,
        json!({"loai_dat": "XYZ", "so_to": 9999}),
    )])
    .await
    .unwrap();
    let saved = f.put_rules(0, parcel_rules(f.source, 500)).await.unwrap();
    assert_eq!(saved["revision"], 1);

    // Valid parcel: the client's area is replaced by the server's PostGIS area.
    f.commit(vec![create(
        "p1",
        0.0001,
        json!({"nhom": "o", "loai_dat": "ODT", "so_to": 12, "dien_tich": "999"}),
    )])
    .await
    .unwrap();
    let (attrs, area) = f.stored("p1").await.unwrap();
    assert!(area > 30.0, "fixture parcel must pass the minimum: {area}");
    assert!(
        (decimal(&attrs["dien_tich"]) - area).abs() < 0.006,
        "{attrs} vs {area}"
    );
    assert_eq!(attrs["loai_dat"], "ODT");

    // Subtype defaults fill fields the form left out.
    f.commit(vec![create("p2", 0.0001, json!({"nhom": "o"}))])
        .await
        .unwrap();
    let (attrs, _) = f.stored("p2").await.unwrap();
    assert_eq!(attrs["loai_dat"], "ONT");
    assert_eq!(attrs["so_to"], 1);

    // Each broken rule is reported and nothing of the changeset is written.
    let cases = [
        (
            "bad-code",
            0.0001,
            json!({"nhom": "nn", "loai_dat": "XYZ"}),
            "domain:loai_dat",
        ),
        (
            "bad-subtype-code",
            0.0001,
            json!({"nhom": "o", "loai_dat": "LUC"}),
            "domain:dat_o",
        ),
        (
            "bad-range",
            0.0001,
            json!({"nhom": "nn", "loai_dat": "CLN", "so_to": 501}),
            "domain:to_ban_do",
        ),
        (
            "bad-subtype",
            0.0001,
            json!({"nhom": "zz", "loai_dat": "CLN"}),
            "subtype",
        ),
        (
            "too-small",
            0.00003,
            json!({"nhom": "nn", "loai_dat": "LUC"}),
            "dt_toi_thieu",
        ),
    ];
    for (feature, size, properties, rule) in cases {
        let error = f
            .commit(vec![
                create(&format!("{feature}-ok"), 0.0001, json!({"nhom": "nn"})),
                create(feature, size, properties),
            ])
            .await
            .unwrap_err();
        assert_eq!(violated(&error), [rule], "{feature}");
        assert!(f.stored(feature).await.is_none(), "{feature}");
        assert!(
            f.stored(&format!("{feature}-ok")).await.is_none(),
            "{feature}"
        );
    }

    // Updates are checked too, and a geometry edit recalculates the area.
    let error = f
        .commit(vec![json!({"op_type": "update", "feature_id": "p1",
                             "properties": {"so_to": 0}})])
        .await
        .unwrap_err();
    assert_eq!(violated(&error), ["domain:to_ban_do"]);
    f.commit(vec![json!({"op_type": "update", "feature_id": "p1",
                         "geometry": square(105.8, 21.0, 0.0002)})])
        .await
        .unwrap();
    let (attrs, area) = f.stored("p1").await.unwrap();
    assert!((decimal(&attrs["dien_tich"]) - area).abs() < 0.006);
    assert!(decimal(&attrs["dien_tich"]) > 300.0);
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn rules_document_is_versioned_validated_and_audited() {
    let f = fixture().await;
    f.put_rules(0, parcel_rules(f.source, 500)).await.unwrap();
    f.commit(vec![create(
        "p1",
        0.0001,
        json!({"nhom": "nn", "loai_dat": "LUC", "so_to": 12}),
    )])
    .await
    .unwrap();

    // A stale base revision and invalid definitions are refused; the saved rules stay.
    let error = f
        .put_rules(0, parcel_rules(f.source, 10))
        .await
        .unwrap_err();
    assert_eq!(code(&error), "RULES_REVISION_CONFLICT");
    let mut unknown_field = parcel_rules(f.source, 500);
    unknown_field["sources"][f.source.to_string()]["field_domains"]["khong_co"] = json!("loai_dat");
    let mut wrong_type = parcel_rules(f.source, 500);
    wrong_type["sources"][f.source.to_string()]["field_domains"]["so_to"] = json!("loai_dat");
    let mut bad_expression = parcel_rules(f.source, 500);
    bad_expression["sources"][f.source.to_string()]["attribute_rules"][1]["expression"] =
        json!("\"dien_tich\" >=");
    let mut unknown_source = parcel_rules(f.source, 500);
    unknown_source["sources"][Uuid::new_v4().to_string()] = json!({});
    for document in [unknown_field, wrong_type, bad_expression, unknown_source] {
        let error = f.put_rules(1, document).await.unwrap_err();
        assert_eq!(code(&error), "INVALID_DATA_RULES");
    }
    let mut scope = f.scope(Guard::Read).await;
    let current = scope.get_rules().await.unwrap();
    assert_eq!(current["revision"], 1);
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit.audit_events
         WHERE organization_id=$1 AND action='editing.rules.update' AND resource_id=$2",
    )
    .bind(f.org)
    .bind(f.project)
    .fetch_one(&mut **scope.tx_mut())
    .await
    .unwrap();
    scope.commit().await.unwrap();
    assert_eq!(audited, 1);

    // Tightening the sheet range lists the parcel that no longer fits, without changing it.
    f.put_rules(1, parcel_rules(f.source, 10)).await.unwrap();
    let mut scope = f.scope(Guard::Read).await;
    let report = scope.rule_violations(f.source).await.unwrap();
    scope.commit().await.unwrap();
    assert_eq!(report["scanned"], 1);
    assert_eq!(report["truncated"], false);
    let items = report["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{report}");
    assert_eq!(items[0]["feature_id"], "p1");
    assert_eq!(items[0]["rule"], "domain:to_ban_do");
    assert_eq!(items[0]["field"], "so_to");
    let (attrs, _) = f.stored("p1").await.unwrap();
    assert_eq!(attrs["so_to"], 12);
}

impl Fixture {
    /// Server-side field calculation against the current revisions; rolls back on error or
    /// dry run, like the API route.
    async fn calculate(&self, body: Value) -> Result<Value, EditError> {
        let mut scope = self.scope(Guard::ScopedDenied).await;
        let (content, schema): (String, String) = sqlx::query_as(
            "SELECT content_revision, schema_revision FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(self.source)
        .fetch_one(&mut **scope.tx_mut())
        .await
        .unwrap();
        let mut request = json!({"operation_id": Uuid::new_v4().to_string(),
            "base_content_revision": content, "base_schema_revision": schema});
        for (key, value) in body.as_object().unwrap() {
            request[key] = value.clone();
        }
        let dry_run = request["dry_run"] == true;
        let request: FieldCalculation = serde_json::from_value(request).unwrap();
        match scope.calculate_field(self.source, request).await {
            Ok(value) if !dry_run => {
                scope.commit().await.unwrap();
                Ok(value)
            }
            other => {
                scope.rollback().await.unwrap();
                other
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn field_calculation_runs_on_the_server_in_chunked_changesets() {
    let f = fixture().await;
    // 2 050 parcels: more than one changeset's worth, so the calculation needs two.
    for (from, to) in [(0, 2000), (2000, 2050)] {
        let operations = (from..to)
            .map(|i| {
                let size = 0.0001 + f64::from(i % 7) * 0.00001;
                json!({"op_type": "create", "feature_id": format!("t{i:05}"),
                       "geometry": square(105.0 + f64::from(i) * 0.001, 20.0, size),
                       "properties": {"so_to": i % 40 + 1, "loai_dat": "lua"}})
            })
            .collect();
        f.commit(operations).await.unwrap();
    }

    // Dry run: preview only, nothing written.
    let preview = f
        .calculate(json!({"field": "dien_tich", "expression": "round($area, 2)", "dry_run": true}))
        .await
        .unwrap();
    assert_eq!(preview["scanned"], 2050);
    assert_eq!(preview["changed"], 2050);
    assert_eq!(preview["failed"], 0);
    assert_eq!(preview["preview"].as_array().unwrap().len(), 50);
    assert!(f.stored("t00000").await.unwrap().0["dien_tich"].is_null());

    let done = f
        .calculate(json!({"field": "dien_tich", "expression": "round($area, 2)"}))
        .await
        .unwrap();
    assert_eq!(done["changed"], 2050);
    assert_eq!(done["changesets"].as_array().unwrap().len(), 2, "{done}");
    for feature in ["t00000", "t01999", "t02049"] {
        let (attrs, area) = f.stored(feature).await.unwrap();
        assert!(
            (decimal(&attrs["dien_tich"]) - area).abs() < 0.006,
            "{feature}"
        );
    }

    // String functions on a subset; unchanged rows are not rewritten.
    let subset = f
        .calculate(
            json!({"field": "ghi_chu", "feature_ids": ["t00001", "t00002"],
            "expression": "concat('Tờ ', to_string(\"so_to\"), ' · ', upper(\"loai_dat\"))"}),
        )
        .await
        .unwrap();
    assert_eq!(subset["changed"], 2);
    assert_eq!(f.stored("t00002").await.unwrap().0["ghi_chu"], "Tờ 3 · LUA");
    assert!(f.stored("t00003").await.unwrap().0["ghi_chu"].is_null());

    // A value that does not fit the field fails the whole run before anything is written.
    let error = f
        .calculate(
            json!({"field": "so_to", "expression": "CASE WHEN \"so_to\" = 1 THEN 'x' ELSE 2 END"}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "FIELD_CALCULATION_FAILED");
    assert_eq!(f.stored("t00002").await.unwrap().0["so_to"], 3);

    // Data rules still apply to calculated values: an out-of-range sheet number is refused.
    f.put_rules(0, parcel_rules(f.source, 500)).await.unwrap();
    let error = f
        .calculate(
            json!({"field": "so_to", "feature_ids": ["t00005"], "expression": "\"so_to\" + 1000"}),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&error), "DATA_RULE_VIOLATION");
    assert_eq!(f.stored("t00005").await.unwrap().0["so_to"], 6);

    // A field a calculation rule owns is refused, preview included: the commit would store the
    // rule's values, not the previewed ones.
    for dry_run in [true, false] {
        let error = f
            .calculate(json!({"field": "dien_tich", "expression": "1", "dry_run": dry_run}))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "FIELD_CALCULATED_BY_RULE");
    }
    let (attrs, area) = f.stored("t00000").await.unwrap();
    assert!((decimal(&attrs["dien_tich"]) - area).abs() < 0.006);
}

impl Fixture {
    /// A second manual Polygon layer in the same project (a commune boundary).
    async fn boundary_layer(&self) -> Uuid {
        let mut read =
            ProjectRead::begin_edit(&self.pool, self.org, self.project, self.actor, self.session)
                .await
                .unwrap();
        let created = read
            .create_manual_layer(Uuid::new_v4(), "Ranh giới xã", "Polygon", &[], "SPEC092")
            .await
            .unwrap();
        read.commit().await.unwrap();
        created["source_id"].as_str().unwrap().parse().unwrap()
    }

    async fn topology(&self) -> Value {
        let mut scope = self.scope(Guard::Read).await;
        let report = scope.topology_errors(self.source).await.unwrap();
        scope.commit().await.unwrap();
        report
    }

    /// Deletes a layer the way the catalog does: retires its layer, then its source.
    async fn retire(&self, source: Uuid) {
        let mut scope = self.scope(Guard::Read).await;
        let (layer, layer_revision, source_revision): (Uuid, i64, i64) = sqlx::query_as(
            "SELECT l.id, l.layer_revision, s.catalog_revision FROM spatial.layers l
             JOIN spatial.data_sources s
               ON (s.organization_id,s.project_id,s.id)=(l.organization_id,l.project_id,l.source_id)
             WHERE l.organization_id=$1 AND l.project_id=$2 AND l.source_id=$3",
        )
        .bind(self.org)
        .bind(self.project)
        .bind(source)
        .fetch_one(&mut **scope.tx_mut())
        .await
        .unwrap();
        scope.commit().await.unwrap();
        let mut read =
            ProjectRead::begin_edit(&self.pool, self.org, self.project, self.actor, self.session)
                .await
                .unwrap();
        read.retire_layer(layer, layer_revision, "SPEC092")
            .await
            .unwrap();
        read.retire_source(source, source_revision, "SPEC092")
            .await
            .unwrap();
        read.commit().await.unwrap();
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Value {
    json!({"type": "Polygon", "coordinates": [[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]]})
}

fn parcel(feature: &str, geometry: Value) -> Value {
    json!({"op_type": "create", "feature_id": feature, "geometry": geometry, "properties": {}})
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn topology_rules_check_on_demand_and_at_commit_with_safe_fixes() {
    let f = fixture().await;
    let boundary = f.boundary_layer().await;
    f.commit_to(
        boundary,
        vec![parcel("xa", rect(105.8, 21.0, 105.801, 21.001))],
    )
    .await
    .unwrap();
    // p2 overlaps p1 by a strip and leaves a gap in the boundary's top-right corner.
    f.commit(vec![
        parcel("p1", rect(105.8, 21.0, 105.8006, 21.001)),
        parcel("p2", rect(105.8005, 21.0, 105.801, 21.0008)),
    ])
    .await
    .unwrap();
    let document = json!({"sources": {f.source.to_string(): {"topology_rules": [
        {"id": "khong_chong", "kind": "must_not_overlap", "at_commit": true},
        {"id": "trong_ranh", "kind": "must_be_covered_by", "reference_source_id": boundary,
         "at_commit": true},
        {"id": "khong_ho", "kind": "must_not_have_gaps", "reference_source_id": boundary}
    ]}}});
    let mut gaps_at_commit = document.clone();
    gaps_at_commit["sources"][f.source.to_string()]["topology_rules"][2]["at_commit"] = json!(true);
    assert_eq!(
        code(&f.put_rules(0, gaps_at_commit).await.unwrap_err()),
        "INVALID_DATA_RULES"
    );
    f.put_rules(0, document).await.unwrap();

    let report = f.topology().await;
    let items = report["items"].as_array().unwrap();
    let overlap = items.iter().find(|i| i["rule"] == "khong_chong").unwrap();
    assert_eq!(
        (&overlap["feature_id"], &overlap["other"]),
        (&json!("p1"), &json!("p2"))
    );
    assert_eq!(overlap["fix"]["feature_id"], "p2");
    assert_eq!(overlap["fix"]["geometry"]["type"], "Polygon");
    let gap = items.iter().find(|i| i["rule"] == "khong_ho").unwrap();
    assert_eq!(gap["fix"]["feature_id"], "p2", "{report}");
    assert!(!items.iter().any(|i| i["rule"] == "trong_ranh"), "{report}");

    // At commit: a new overlap and a parcel outside the boundary are refused.
    let error = f
        .commit(vec![parcel(
            "p3",
            rect(105.8001, 21.0001, 105.8002, 21.0002),
        )])
        .await
        .unwrap_err();
    assert_eq!(violated(&error), ["topology:khong_chong"]);
    let error = f
        .commit(vec![parcel("p4", rect(105.802, 21.0, 105.8021, 21.0001))])
        .await
        .unwrap_err();
    assert_eq!(violated(&error), ["topology:trong_ranh"]);

    // The proposed fixes go through the ordinary commit path and clear both errors.
    let update = |fix: &Value| json!({"op_type": "update", "feature_id": fix["feature_id"], "geometry": fix["geometry"]});
    f.commit(vec![update(&overlap["fix"])]).await.unwrap();
    let report = f.topology().await;
    let items = report["items"].as_array().unwrap();
    assert!(
        !items.iter().any(|i| i["rule"] == "khong_chong"),
        "{report}"
    );
    let gap = items.iter().find(|i| i["rule"] == "khong_ho").unwrap();
    f.commit(vec![update(&gap["fix"])]).await.unwrap();
    let report = f.topology().await;
    assert_eq!(report["items"], json!([]), "{report}");
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn a_deleted_layer_never_locks_the_rules_document() {
    let f = fixture().await;
    let other = f.boundary_layer().await;
    let mut document = parcel_rules(f.source, 500);
    document["sources"][other.to_string()] =
        json!({"topology_rules": [{"id": "khong_chong", "kind": "must_not_overlap"}]});
    f.put_rules(0, document.clone()).await.unwrap();
    f.retire(other).await;

    // The panel sends the whole document back, the deleted layer's section included: the save
    // goes through and that section is dropped.
    let saved = f.put_rules(1, document.clone()).await.unwrap();
    assert_eq!(saved["revision"], 2);
    let sources = saved["document"]["sources"].as_object().unwrap();
    assert!(!sources.contains_key(&other.to_string()), "{saved}");
    assert!(sources.contains_key(&f.source.to_string()), "{saved}");

    // An unknown layer is still refused.
    document["sources"][Uuid::new_v4().to_string()] = json!({});
    assert_eq!(
        code(&f.put_rules(2, document).await.unwrap_err()),
        "INVALID_DATA_RULES"
    );
}

#[tokio::test]
#[ignore = "requires an isolated migrated PostgreSQL database"]
async fn a_deleted_reference_layer_is_reported_by_rule_and_can_be_removed() {
    let f = fixture().await;
    let boundary = f.boundary_layer().await;
    f.commit_to(
        boundary,
        vec![parcel("xa", rect(105.8, 21.0, 105.801, 21.001))],
    )
    .await
    .unwrap();
    let covered = json!({"sources": {f.source.to_string(): {"topology_rules": [
        {"id": "trong_ranh", "kind": "must_be_covered_by", "reference_source_id": boundary,
         "at_commit": true}
    ]}}});
    f.put_rules(0, covered.clone()).await.unwrap();
    f.commit(vec![parcel("p1", rect(105.8, 21.0, 105.8005, 21.0005))])
        .await
        .unwrap();
    f.retire(boundary).await;

    // A geometry edit names the stale rule instead of being checked against a deleted layer;
    // attribute edits are not blocked.
    let moved = json!({"op_type": "update", "feature_id": "p1",
                       "geometry": rect(105.8, 21.0, 105.8004, 21.0004)});
    let error = f.commit(vec![moved.clone()]).await.unwrap_err();
    assert_eq!(code(&error), "DATA_RULES_STALE");
    f.commit(vec![json!({"op_type": "update", "feature_id": "p1",
                         "properties": {"ghi_chu": "ranh giới đã xóa"}})])
        .await
        .unwrap();
    let mut scope = f.scope(Guard::Read).await;
    let error = scope.topology_errors(f.source).await.unwrap_err();
    scope.rollback().await.unwrap();
    assert_eq!(code(&error), "DATA_RULES_STALE");

    // The rule cannot be saved again as is; removing it from the panel works and unblocks edits.
    assert_eq!(
        code(&f.put_rules(1, covered).await.unwrap_err()),
        "INVALID_DATA_RULES"
    );
    f.put_rules(1, json!({"sources": {f.source.to_string(): {}}}))
        .await
        .unwrap();
    f.commit(vec![moved]).await.unwrap();
}
