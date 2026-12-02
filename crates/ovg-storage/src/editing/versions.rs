//! SPEC 085 §06A stable Feature-level revision, derived read-only from the
//! immutable changeset journal (no second version table). A feature's
//! revision token is the ID of the last changeset that touched it; a delete
//! leaves a tombstone and each (re)create advances the feature generation, so
//! a recreated ID is never mistaken for the same history. Features no
//! journaled changeset touched report a null token (the source baseline).
//! Unrestricted human or credentialed readers only: scoped accounts are
//! denied by the route guard because version metadata could reveal features
//! outside their grants. UNVERIFIED against PostgreSQL.

use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{db_error, domain::validate_feature_id, EditError, EditScope, Permission};

pub const MAX_FEATURES: usize = 500;

impl EditScope<'_> {
    /// The `feature_revision` token of one feature: its latest journaled changeset, by the
    /// same ordering `feature_versions` reports. `None` = never touched since the baseline.
    pub(super) async fn journal_feature_token(
        &mut self,
        source: Uuid,
        feature_id: &str,
    ) -> Result<Option<Uuid>, EditError> {
        sqlx::query_scalar(
            "SELECT c.id FROM editing.changeset_operations o
             JOIN editing.changesets c ON c.organization_id=o.organization_id
                  AND c.project_id=o.project_id AND c.id=o.changeset_id
             WHERE o.organization_id=$1 AND o.project_id=$2 AND c.source_id=$3
               AND o.feature_id=$4
             ORDER BY c.resulting_catalog_revision DESC LIMIT 1",
        )
        .bind(self.tx.organization_id())
        .bind(self.project_id)
        .bind(source)
        .bind(feature_id)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)
    }

    pub async fn feature_versions(
        &mut self,
        source: Uuid,
        feature_ids: &[String],
    ) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        if self.scoped {
            return Err(EditError::forbidden(
                "GIS_SCOPE_DENIED",
                "feature versions require unrestricted project read permission",
            ));
        }
        if feature_ids.is_empty() || feature_ids.len() > MAX_FEATURES {
            return Err(EditError::validation(
                "INVALID_FEATURE_SET",
                format!("request 1..{MAX_FEATURES} feature IDs"),
            ));
        }
        let mut ids = Vec::with_capacity(feature_ids.len());
        for raw in feature_ids {
            let id = validate_feature_id(raw)?;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let (organization, project) = (self.tx.organization_id(), self.project_id);
        let source_row: Option<(String, String)> = sqlx::query_as(
            "SELECT content_revision, schema_revision FROM spatial.data_sources
             WHERE organization_id=$1 AND project_id=$2 AND id=$3",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .fetch_optional(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let (content, schema) =
            source_row.ok_or_else(|| EditError::not_found("data source not found"))?;
        let journal = sqlx::query(
            "SELECT o.feature_id,
                    (array_agg(o.op_type ORDER BY c.resulting_catalog_revision DESC))[1] AS last_op,
                    (array_agg(c.id ORDER BY c.resulting_catalog_revision DESC))[1] AS changeset_id,
                    (array_agg(c.resulting_content_revision
                               ORDER BY c.resulting_catalog_revision DESC))[1] AS content_revision,
                    count(*) FILTER (WHERE o.op_type = 'create') AS generation
             FROM editing.changeset_operations o
             JOIN editing.changesets c ON c.organization_id=o.organization_id
                  AND c.project_id=o.project_id AND c.id=o.changeset_id
             WHERE o.organization_id=$1 AND o.project_id=$2 AND c.source_id=$3
               AND o.feature_id = ANY($4)
             GROUP BY o.feature_id",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .bind(&ids)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let live: Vec<String> = sqlx::query_scalar(
            "SELECT feature_id FROM spatial.reference_features
             WHERE organization_id=$1 AND project_id=$2 AND source_id=$3 AND feature_id = ANY($4)",
        )
        .bind(organization)
        .bind(project)
        .bind(source)
        .bind(&ids)
        .fetch_all(&mut **self.tx.tx_mut())
        .await
        .map_err(db_error)?;
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let exists = live.contains(id);
            let entry = journal
                .iter()
                .find(|r| r.try_get::<String, _>("feature_id").is_ok_and(|f| &f == id));
            let (token, last_op, at_revision, generation) = match entry {
                Some(r) => (
                    Some(r.try_get::<Uuid, _>("changeset_id").map_err(db_error)?),
                    Some(r.try_get::<String, _>("last_op").map_err(db_error)?),
                    Some(
                        r.try_get::<String, _>("content_revision")
                            .map_err(db_error)?,
                    ),
                    r.try_get::<i64, _>("generation").map_err(db_error)?,
                ),
                None => (None, None, None, 0),
            };
            items.push(json!({
                "feature_id": id,
                "exists": exists,
                "tombstone": !exists && last_op.as_deref() == Some("delete"),
                "feature_revision": token,
                "last_op": last_op,
                "content_revision_at_change": at_revision,
                "created_generation": generation,
            }));
        }
        Ok(json!({"source_id": source, "content_revision": content,
                  "schema_revision": schema, "items": items}))
    }
}
