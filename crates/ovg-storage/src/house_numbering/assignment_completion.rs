//! Explicit manager-owned evidence and finalization for the opt-in completion candidate.

use ovg_core::{AppError, Timestamp};
use serde_json::{json, Value};
use uuid::Uuid;

use super::field::{record_assignment_event, require_eligible_assignee, AssignmentEvent};
use super::{append_audit, db_error, AuditActor};
use crate::catalog::ProjectRead;

// The current assignee must have submitted the evidence directly in this assignment
// revision. Both the source acceptance and current authoritative building scope are
// checked at linkage and again when the manager completes the assignment.
const ELIGIBLE_EVIDENCE: &str = "
    s.state='accepted' AND s.recorded_by_actor_id=a.assignee_actor_id
    AND s.submitted_by_actor_id=a.assignee_actor_id
    AND s.created_at >= a.updated_at AND s.created_at::date >= a.starts_on
    AND (a.ends_on IS NULL OR s.created_at::date <= a.ends_on)
    AND ((a.scope_kind='route' AND b.route_id=a.scope_id)
      OR (a.scope_kind='area' AND b.area_id=a.scope_id))";

async fn lock_assignment(
    edit: &mut ProjectRead<'_>,
    id: Uuid,
) -> Result<(i64, Uuid, Option<i32>), AppError> {
    sqlx::query_as(
        "SELECT revision,assignee_actor_id,target_count FROM house_numbering.assignments
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)?
    .ok_or_else(|| AppError::not_found("assignment not found"))
}

async fn completion_receipt(
    edit: &mut ProjectRead<'_>,
    id: Uuid,
) -> Result<Option<Value>, AppError> {
    sqlx::query_scalar(
        "SELECT to_jsonb(c) - 'organization_id' - 'project_id'
         FROM house_numbering.assignment_completions c
         WHERE organization_id=$1 AND project_id=$2 AND assignment_id=$3",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)
}

fn checked_target(
    revision: i64,
    expected_revision: i64,
    target: Option<i32>,
) -> Result<i32, AppError> {
    if revision != expected_revision {
        return Err(AppError::conflict(
            "STALE_ASSIGNMENT",
            "assignment revision changed",
        ));
    }
    target.filter(|target| *target > 0).ok_or_else(|| {
        AppError::validation(
            "ASSIGNMENT_TARGET_REQUIRED",
            "assignment needs a positive target count",
        )
    })
}

pub async fn link_assignment_survey(
    edit: &mut ProjectRead<'_>,
    actor: AuditActor<'_>,
    assignment_id: Uuid,
    expected_revision: i64,
    survey_id: Uuid,
) -> Result<bool, AppError> {
    let (revision, assignee, target) = lock_assignment(edit, assignment_id).await?;
    if completion_receipt(edit, assignment_id).await?.is_some() {
        return Err(AppError::conflict(
            "ASSIGNMENT_COMPLETED",
            "assignment is complete",
        ));
    }
    checked_target(revision, expected_revision, target)?;
    require_eligible_assignee(edit, assignee).await?;
    let added = sqlx::query(&format!(
        "INSERT INTO house_numbering.assignment_survey_links (
            organization_id,project_id,assignment_id,assignment_revision,
            survey_id,survey_revision,building_id,assignee_actor_id,linked_by_actor_id
         )
         SELECT a.organization_id,a.project_id,a.id,a.revision,s.id,s.revision,b.id,
                a.assignee_actor_id,$5
         FROM house_numbering.assignments a
         JOIN house_numbering.surveys s
           ON (s.organization_id,s.project_id,s.id)=(a.organization_id,a.project_id,$4)
         JOIN house_numbering.buildings b
           ON (b.organization_id,b.project_id,b.id)=(s.organization_id,s.project_id,s.building_id)
         WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=$3
           AND ({ELIGIBLE_EVIDENCE})
         ON CONFLICT DO NOTHING"
    ))
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(assignment_id)
    .bind(survey_id)
    .bind(actor.id)
    .execute(&mut **edit.transaction())
    .await
    .map_err(db_error)?;

    if added.rows_affected() == 1 {
        append_audit(
            edit,
            actor,
            "house_numbering.assignment.link_survey",
            "house_numbering_assignment",
            assignment_id,
            json!({"survey_id":survey_id,"assignment_revision":revision}),
        )
        .await?;
        return Ok(true);
    }

    let replay: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM house_numbering.assignment_survey_links
         WHERE organization_id=$1 AND project_id=$2 AND assignment_id=$3
           AND survey_id=$4 AND assignment_revision=$5)",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(assignment_id)
    .bind(survey_id)
    .bind(revision)
    .fetch_one(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    if replay {
        return Ok(false);
    }
    Err(AppError::conflict(
        "ASSIGNMENT_EVIDENCE_INVALID",
        "survey is ineligible or conflicts with an existing evidence link",
    ))
}

pub async fn complete_assignment(
    edit: &mut ProjectRead<'_>,
    actor: AuditActor<'_>,
    id: Uuid,
    expected_revision: i64,
    request_id: Uuid,
) -> Result<(Value, bool), AppError> {
    let (revision, assignee, target) = lock_assignment(edit, id).await?;
    if let Some(receipt) = completion_receipt(edit, id).await? {
        if receipt["request_id"] == json!(request_id)
            && receipt["assignment_revision"] == expected_revision
        {
            return Ok((receipt, false));
        }
        return Err(AppError::conflict(
            "ASSIGNMENT_COMPLETED",
            "assignment is complete",
        ));
    }
    let target = checked_target(revision, expected_revision, target)?;
    require_eligible_assignee(edit, assignee).await?;
    let (linked, accepted): (i64, i64) = sqlx::query_as(&format!(
        "SELECT count(*), count(DISTINCT building_id) FILTER (WHERE eligible)
         FROM (
            SELECT b.id AS building_id,
                s.revision=l.survey_revision AND l.assignee_actor_id=a.assignee_actor_id
                  AND s.building_id=l.building_id
                  AND ({ELIGIBLE_EVIDENCE}) AS eligible
            FROM house_numbering.assignments a
            JOIN house_numbering.assignment_survey_links l
              ON (l.organization_id,l.project_id,l.assignment_id,l.assignment_revision)
                 =(a.organization_id,a.project_id,a.id,a.revision)
            JOIN house_numbering.surveys s
              ON (s.organization_id,s.project_id,s.id)=(l.organization_id,l.project_id,l.survey_id)
            JOIN house_numbering.buildings b
              ON (b.organization_id,b.project_id,b.id)=(l.organization_id,l.project_id,l.building_id)
            WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=$3
            FOR SHARE OF s,b
         ) evidence"
    ))
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .fetch_one(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    if linked != accepted || accepted < i64::from(target) {
        return Err(AppError::conflict(
            "ASSIGNMENT_EVIDENCE_INCOMPLETE",
            "assignment lacks enough distinct accepted buildings with valid evidence",
        ));
    }

    let next = revision.checked_add(1).ok_or_else(|| {
        AppError::conflict("ASSIGNMENT_REVISION_LIMIT", "assignment revision limit")
    })?;
    let now = Timestamp::now();
    let receipt: Value = sqlx::query_scalar(
        "WITH saved AS (
            INSERT INTO house_numbering.assignment_completions (
                organization_id,project_id,assignment_id,request_id,assignment_revision,
                completion_revision,assignee_actor_id,target_count,accepted_buildings,
                completed_by_actor_id,completed_at
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
            ON CONFLICT DO NOTHING RETURNING *
         )
         SELECT to_jsonb(saved) - 'organization_id' - 'project_id' FROM saved",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .bind(request_id)
    .bind(revision)
    .bind(next)
    .bind(assignee)
    .bind(target)
    .bind(accepted)
    .bind(actor.id)
    .bind(now)
    .fetch_optional(&mut **edit.transaction())
    .await
    .map_err(db_error)?
    .ok_or_else(|| {
        AppError::conflict("ASSIGNMENT_REQUEST_REPLAY", "completion request is in use")
    })?;
    let updated = sqlx::query(
        "UPDATE house_numbering.assignments SET revision=$4,updated_at=$5
         WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND revision=$6",
    )
    .bind(edit.organization_id())
    .bind(edit.project_id())
    .bind(id)
    .bind(next)
    .bind(now)
    .bind(revision)
    .execute(&mut **edit.transaction())
    .await
    .map_err(db_error)?;
    if updated.rows_affected() != 1 {
        return Err(AppError::conflict(
            "STALE_ASSIGNMENT",
            "assignment revision changed",
        ));
    }
    record_assignment_event(edit, id, next, now, AssignmentEvent::Completed).await?;
    append_audit(
        edit,
        actor,
        "house_numbering.assignment.complete",
        "house_numbering_assignment",
        id,
        json!({"assignment_revision":next,"accepted_buildings":accepted,"target_count":target}),
    )
    .await?;
    Ok((receipt, true))
}
