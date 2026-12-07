//! A processing job is claimed in its own short transaction and its CPU work runs outside any
//! transaction (ADR-011). Only the execution that still owns the claim may publish: a cancel or
//! retry in the meantime wins. Self-seeding on the SPEC 085 fixture database (see common/mod.rs).
mod common;

use common::Seeded;
use ovg_storage::editing::{CommitRequest, EditScope, Guard, Permission};
use ovg_storage::processing_jobs::{self as jobs, ExecutionLockState};
use serde_json::{json, Value};
use uuid::Uuid;

async fn begin(s: &Seeded) -> EditScope<'_> {
    let mut scope = EditScope::begin(&s.pool, s.org, s.project, s.a.0, s.a.1, Guard::ScopedDenied)
        .await
        .unwrap();
    scope.authorize(Permission::Edit).await.unwrap();
    scope
}

async fn submit(s: &Seeded, operation: &str) -> Uuid {
    let mut scope = begin(s).await;
    let params = json!({"distance_meters": 5.0, "quad_segs": 8});
    let job = jobs::submit_job(
        &mut scope, "buffer", s.layer, None, params, operation, operation,
    )
    .await
    .unwrap();
    scope.commit().await.unwrap();
    job.wire["id"].as_str().unwrap().parse().unwrap()
}

async fn claim(s: &Seeded, job: Uuid) -> ExecutionLockState {
    let mut scope = begin(s).await;
    let claimed = jobs::lock_and_prepare_execution(&mut scope, job)
        .await
        .unwrap();
    scope.commit().await.unwrap();
    claimed
}

fn ready(state: ExecutionLockState) -> jobs::ExecutionInputs {
    match state {
        ExecutionLockState::Ready(inputs) => inputs,
        ExecutionLockState::Terminal(wire) => panic!("not claimed: {wire}"),
    }
}

fn current(state: ExecutionLockState) -> Value {
    match state {
        ExecutionLockState::Terminal(wire) => wire,
        ExecutionLockState::Ready(_) => panic!("claimed a job another execution owns"),
    }
}

#[tokio::test]
#[ignore = "requires the isolated SPEC 085 fixture database"]
async fn only_the_claiming_execution_publishes() {
    let s = common::seed().await;
    let mut scope = begin(&s).await;
    let base = scope
        .feature_versions(s.source, &["claim-p1".to_owned()])
        .await
        .unwrap()["content_revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let request: CommitRequest = serde_json::from_value(json!({
        "operation_id": "claim-seed", "base_content_revision": base,
        "base_schema_revision": s.schema, "summary": "processing claim fixture",
        "operations": [{"op_type": "create", "feature_id": "claim-p1",
            "properties": {"code": "p1", "ward": "W1", "metric_val": 1, "active": true},
            "geometry": {"type": "Point", "coordinates": [105.85, 21.03]}}]
    }))
    .unwrap();
    scope.commit_changeset(s.source, request).await.unwrap();
    scope.commit().await.unwrap();

    // The claim is committed before the CPU work; a second execution or a retry sees it
    // running instead of starting the work again.
    let job = submit(&s, "claim-owner").await;
    let inputs = ready(claim(&s, job).await);
    assert_eq!(current(claim(&s, job).await)["status"], "running");
    let mut scope = begin(&s).await;
    let retried = jobs::retry_job_prepare(&mut scope, job).await.unwrap();
    scope.commit().await.unwrap();
    assert_eq!(
        retried.expect("live claim is not retried")["status"],
        "running"
    );

    let output = jobs::validate_and_hash_cpu(&inputs, &|| false).unwrap();
    let mut scope = begin(&s).await;
    assert!(jobs::reclaim_execution(&mut scope, &inputs)
        .await
        .unwrap()
        .is_none());
    let done = jobs::publish_execution(&mut scope, &inputs, &output)
        .await
        .unwrap();
    scope.commit().await.unwrap();
    assert_eq!(done["status"], "succeeded", "{done}");
    assert!(done["output_layer_id"].is_string());

    // A cancel while the CPU work runs takes effect at once (nothing holds the job row) and
    // the execution then returns the cancelled job without publishing.
    let job = submit(&s, "claim-cancelled").await;
    let inputs = ready(claim(&s, job).await);
    let mut scope = begin(&s).await;
    jobs::cancel_job_scoped(&mut scope, job).await.unwrap();
    scope.commit().await.unwrap();
    let mut scope = begin(&s).await;
    let after = jobs::reclaim_execution(&mut scope, &inputs)
        .await
        .unwrap()
        .expect("cancel replaced the claim");
    scope.commit().await.unwrap();
    assert_eq!(after["status"], "cancelled");
    assert!(after["output_layer_id"].is_null());
}
