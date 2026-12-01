//! Real PostGIS qualification of the opt-in attribute rebase profile.
//! Requires a disposable migrated E03 edit_4326 fixture (not a live project)
//! with the standard code/ward/metric_val/active schema and two editors.
use ovg_storage::editing::{CommitRequest, EditError, EditScope, Guard};
use ovg_storage::{DbPool, DbPoolConfig};
use serde_json::{json, Value};
use uuid::Uuid;

struct Fixture {
    pool: DbPool,
    org: Uuid,
    project: Uuid,
    source: Uuid,
    actor_a: Uuid,
    session_a: Uuid,
    actor_b: Uuid,
    session_b: Uuid,
    schema: String,
}

fn env(name: &str) -> String {
    std::env::var(format!("OVG085_TEST_{name}")).expect("isolated fixture variable is required")
}

fn id(name: &str) -> Uuid {
    env(name).parse().unwrap()
}

fn revision(value: &Value) -> String {
    value["resulting_content_revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn code(error: &EditError) -> &str {
    match error {
        EditError::Platform { code, .. } => code,
        _ => panic!("unexpected error class: {error:?}"),
    }
}

impl Fixture {
    async fn commit(
        &self,
        b: bool,
        rebase: bool,
        base: &str,
        op: &str,
        operations: Value,
    ) -> Result<Value, EditError> {
        let request: CommitRequest = serde_json::from_value(json!({
            "operation_id":op, "base_content_revision":base,
            "base_schema_revision":self.schema, "summary":"SPEC085 isolated integration",
            "operations":operations
        }))
        .unwrap();
        let (actor, session) = if b {
            (self.actor_b, self.session_b)
        } else {
            (self.actor_a, self.session_a)
        };
        let mut edit = EditScope::begin(
            &self.pool,
            self.org,
            self.project,
            actor,
            session,
            Guard::ScopedAllowed,
        )
        .await?;
        let result = if rebase {
            edit.commit_changeset_rebase_attributes_v1(self.source, request)
                .await
        } else {
            edit.commit_changeset(self.source, request).await
        };
        match result {
            Ok(value) => {
                edit.commit().await?;
                Ok(value)
            }
            Err(err) => {
                edit.rollback().await?;
                Err(err)
            }
        }
    }
}

#[tokio::test]
#[ignore = "requires explicitly authorized disposable migrated PostGIS fixture with two human editors"]
async fn atomic_attribute_rebase_two_editors_and_receipt() {
    assert_eq!(env("ISOLATED"), "1", "never run against production data");
    let fixture = Fixture {
        pool: DbPool::connect(&env("RUNTIME_URL"), DbPoolConfig::default())
            .await
            .unwrap(),
        org: id("ORG"),
        project: id("PROJECT"),
        source: id("SOURCE"),
        actor_a: id("ACTOR_A"),
        session_a: id("SESSION_A"),
        actor_b: id("ACTOR_B"),
        session_b: id("SESSION_B"),
        schema: env("SCHEMA"),
    };
    assert_ne!(fixture.actor_a, fixture.actor_b);
    let prefix = format!("r085-{}", Uuid::new_v4().simple());
    let f1 = format!("{prefix}-a");
    let f2 = format!("{prefix}-b");
    let op = |suffix: &str| format!("{prefix}-{suffix}");
    let attrs = |code: &str, ward: &str, metric: i64| json!({"code":code,"ward":ward,"metric_val":metric,"active":true});
    let update = |fid: &str, properties: Value| json!({"op_type":"update","feature_id":fid,"properties":properties});
    let create = |fid: &str| {
        json!({
            "op_type":"create","feature_id":fid,"properties":attrs("base","W1",1),
            "geometry":{"type":"Point","coordinates":[105.84,21.02]}
        })
    };
    let seeded = fixture
        .commit(
            false,
            false,
            &env("BASE"),
            &op("seed"),
            json!([create(&f1), create(&f2)]),
        )
        .await
        .unwrap();
    let base = revision(&seeded);
    let a = fixture
        .commit(
            false,
            false,
            &base,
            &op("a"),
            json!([update(&f1, attrs("A", "W1", 1))]),
        )
        .await
        .unwrap();
    let after_a = revision(&a);

    // B starts at the original snapshot. Strict clients still see 409.
    let b_payload = json!([update(&f1, attrs("base", "W2", 1))]);
    let strict = fixture
        .commit(true, false, &base, &op("strict"), b_payload.clone())
        .await
        .unwrap_err();
    assert_eq!(code(&strict), "STALE_CONTENT_REVISION");
    let b = fixture
        .commit(true, true, &base, &op("b"), b_payload.clone())
        .await
        .unwrap();
    assert_eq!(b["base_content_revision"], after_a);
    assert_eq!(b["operations"][0]["after_properties"]["code"], "A");
    assert_eq!(b["operations"][0]["after_properties"]["ward"], "W2");
    let after_b = revision(&b);
    assert_eq!(
        fixture
            .commit(true, true, &base, &op("b"), b_payload.clone())
            .await
            .unwrap(),
        b
    );
    let changed_payload = fixture
        .commit(
            true,
            true,
            &base,
            &op("b"),
            json!([update(&f1, attrs("base", "W3", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&changed_payload), "OPERATION_ID_CONFLICT");

    // Unrelated Feature edits rebase over the same source-level revision.
    let distinct = fixture
        .commit(
            true,
            true,
            &base,
            &op("distinct"),
            json!([update(&f2, attrs("B", "W1", 1))]),
        )
        .await
        .unwrap();
    assert_eq!(distinct["base_content_revision"], after_b);
    let after_distinct = revision(&distinct);

    // Conflict in one member of a batch must not apply another member.
    let conflict = fixture
        .commit(
            true,
            true,
            &base,
            &op("conflict"),
            json!([
                update(&f2, attrs("base", "W1", 9)),
                update(&f1, attrs("C", "W1", 1))
            ]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&conflict), "FEATURE_REBASE_CONFLICT");
    let unknown = fixture
        .commit(
            true,
            true,
            &"0".repeat(64),
            &op("unknown"),
            json!([update(&f2, attrs("B", "W3", 1))]),
        )
        .await
        .unwrap_err();
    assert_eq!(code(&unknown), "REBASE_HISTORY_UNAVAILABLE");
    let last = fixture
        .commit(
            false,
            false,
            &after_distinct,
            &op("after"),
            json!([update(&f2, attrs("B", "W4", 1))]),
        )
        .await
        .unwrap();
    assert_eq!(
        last["operations"][0]["before_properties"]["metric_val"],
        seeded["operations"][1]["after_properties"]["metric_val"]
    );
    assert_eq!(last["operations"][0]["before_properties"]["code"], "B");
}
