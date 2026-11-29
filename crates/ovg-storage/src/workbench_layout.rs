//! One private layout snapshot per human and project, with compare-and-swap.
use serde_json::{json, Value};
use sqlx::Row;

use crate::editing::EditScope;

pub async fn read(scope: &mut EditScope<'_>) -> Result<Value, sqlx::Error> {
    let (org, project, user) = (
        scope.organization_id(),
        scope.project_id(),
        scope.actor_id(),
    );
    let row = sqlx::query(
        "SELECT revision,layout FROM workspace.personal_workbench_layouts
         WHERE organization_id=$1 AND project_id=$2 AND user_id=$3",
    )
    .bind(org)
    .bind(project)
    .bind(user)
    .fetch_optional(&mut **scope.tx_mut())
    .await?;
    match row {
        Some(row) => Ok(json!({
            "revision": row.try_get::<i32, _>("revision")?,
            "layout": row.try_get::<Value, _>("layout")?
        })),
        None => Ok(json!({"revision": 0, "layout": null})),
    }
}

pub async fn write(
    scope: &mut EditScope<'_>,
    expected: i32,
    layout: Value,
) -> Result<Option<i32>, sqlx::Error> {
    let (org, project, user) = (
        scope.organization_id(),
        scope.project_id(),
        scope.actor_id(),
    );
    let row = if expected == 0 {
        sqlx::query(
            "INSERT INTO workspace.personal_workbench_layouts
             (organization_id,project_id,user_id,revision,layout)
             VALUES ($1,$2,$3,1,$4)
             ON CONFLICT (organization_id,project_id,user_id) DO NOTHING
             RETURNING revision",
        )
        .bind(org)
        .bind(project)
        .bind(user)
        .bind(layout)
        .fetch_optional(&mut **scope.tx_mut())
        .await?
    } else {
        sqlx::query(
            "UPDATE workspace.personal_workbench_layouts
             SET revision=revision+1,layout=$4
             WHERE organization_id=$1 AND project_id=$2 AND user_id=$3 AND revision=$5
             RETURNING revision",
        )
        .bind(org)
        .bind(project)
        .bind(user)
        .bind(layout)
        .bind(expected)
        .fetch_optional(&mut **scope.tx_mut())
        .await?
    };
    row.map(|r| r.try_get::<i32, _>("revision")).transpose()
}
