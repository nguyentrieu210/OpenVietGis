//! SPEC 092 saved topology rules: on-demand validation of a whole layer with safe fix
//! proposals, and the at-commit check of the features a changeset changed. Fixes are only
//! proposals: the client applies them as an ordinary changeset, so history, data rules and
//! these same checks run again.

use serde_json::{json, Value};
use uuid::Uuid;

use super::domain::EditError;
use super::rules::{violation_error, Compiled, TopologyRule, Violation, REFERENCE_SQL};
use super::{db_error, get, gis_denied, EditScope, Permission};

/// Errors listed per rule by the on-demand check.
const LISTED: i64 = 200;
/// Largest layer the on-demand check unions (gaps, coverage).
pub const TOPOLOGY_MAX_FEATURES: i64 = 20_000;

const FEATURES: &str = "spatial.reference_features";
/// `$1` organization, `$2` project, `$3` source, `$4` changed feature IDs, `$5` reference.
const SAME: &str = "b.organization_id=a.organization_id AND b.project_id=a.project_id \
                    AND b.source_id=a.source_id AND b.feature_id<>a.feature_id";
const TOUCHED: &str = "a.organization_id=$1 AND a.project_id=$2 AND a.source_id=$3 \
                       AND a.feature_id=ANY(CAST($4 AS varchar[])) AND a.geometry IS NOT NULL";

fn reference_union(alias: &str) -> String {
    format!(
        "(SELECT ST_UnaryUnion(ST_Collect(r.geometry)) FROM {FEATURES} r
          WHERE r.organization_id=$1 AND r.project_id=$2 AND r.source_id=$5
            AND r.geometry IS NOT NULL AND r.geometry && {alias}.geometry)"
    )
}

/// Changed features breaking one at-commit rule: (feature_id, other feature).
fn at_commit_sql(kind: &str) -> Option<String> {
    Some(match kind {
        "must_not_overlap" => format!(
            "SELECT a.feature_id::text, min(b.feature_id)::text AS other FROM {FEATURES} a
             JOIN {FEATURES} b ON {SAME} AND a.geometry && b.geometry
             WHERE {TOUCHED} AND ST_Relate(a.geometry,b.geometry,'2********')
             GROUP BY a.feature_id ORDER BY 1 LIMIT 50"
        ),
        "must_be_covered_by" => format!(
            "SELECT a.feature_id::text, NULL::text AS other FROM {FEATURES} a
             WHERE {TOUCHED} AND NOT COALESCE(ST_CoveredBy(a.geometry, {}), false)
             ORDER BY 1 LIMIT 50",
            reference_union("a")
        ),
        "endpoints_must_be_snapped" => format!(
            "WITH e AS (
               SELECT a.feature_id, ST_StartPoint(a.geometry) AS p FROM {FEATURES} a
                WHERE {TOUCHED} AND NOT ST_IsClosed(a.geometry)
               UNION ALL
               SELECT a.feature_id, ST_EndPoint(a.geometry) FROM {FEATURES} a
                WHERE {TOUCHED} AND NOT ST_IsClosed(a.geometry))
             SELECT DISTINCT e.feature_id::text, NULL::text AS other FROM e
             WHERE NOT EXISTS (SELECT 1 FROM {FEATURES} b
                WHERE b.organization_id=$1 AND b.project_id=$2 AND b.source_id=$3
                  AND b.feature_id<>e.feature_id AND b.geometry && e.p
                  AND ST_Intersects(b.geometry, e.p))
             ORDER BY 1 LIMIT 50"
        ),
        _ => return None,
    })
}

fn message(kind: &str, other: Option<&str>) -> String {
    match (kind, other) {
        ("must_not_overlap", Some(other)) => format!("chồng lấn với {other}"),
        ("must_be_covered_by", _) => "nằm ngoài lớp tham chiếu".to_owned(),
        ("endpoints_must_be_snapped", _) => "đầu mút không bắt dính đối tượng khác".to_owned(),
        _ => "vi phạm topology".to_owned(),
    }
}

/// Whole-layer errors of one rule: feature, other, error geometry and a safe fix, if any.
/// A fix is offered only when the result stays one valid, non-empty Polygon.
fn on_demand_sql(kind: &str) -> Option<String> {
    let src =
        "f.organization_id=$1 AND f.project_id=$2 AND f.source_id=$3 AND f.geometry IS NOT NULL";
    let safe = |g: &str| {
        format!(
            "CASE WHEN GeometryType({g})='POLYGON' AND ST_IsValid({g}) AND NOT ST_IsEmpty({g})
                  THEN ST_AsGeoJSON({g}, 15) END"
        )
    };
    Some(match kind {
        // Trim the overlap from the second feature of the pair.
        "must_not_overlap" => format!(
            "SELECT a.feature_id::text, b.feature_id::text AS other,
                    ST_AsGeoJSON(ST_Intersection(a.geometry,b.geometry), 15) AS geo,
                    b.feature_id::text AS fix_feature, {} AS fix_geo
             FROM {FEATURES} a JOIN {FEATURES} b
               ON b.organization_id=a.organization_id AND b.project_id=a.project_id
              AND b.source_id=a.source_id AND b.feature_id>a.feature_id AND a.geometry && b.geometry
             CROSS JOIN LATERAL (SELECT ST_Difference(b.geometry, a.geometry) AS g) d
             WHERE a.organization_id=$1 AND a.project_id=$2 AND a.source_id=$3
               AND ST_Relate(a.geometry,b.geometry,'2********')
             ORDER BY 1, 2 LIMIT {}",
            safe("d.g"),
            LISTED + 1
        ),
        // Fill each gap into the neighbour sharing the longest boundary with it.
        "must_not_have_gaps" => format!(
            "WITH cover AS (SELECT ST_UnaryUnion(ST_Collect(f.geometry)) AS g FROM {FEATURES} f WHERE {src}),
                  mask AS (SELECT ST_UnaryUnion(ST_Collect(r.geometry)) AS g FROM {FEATURES} r
                           WHERE r.organization_id=$1 AND r.project_id=$2 AND r.source_id=$4
                             AND r.geometry IS NOT NULL),
                  gaps AS (SELECT (ST_Dump(CASE WHEN cover.g IS NULL THEN mask.g
                                             ELSE ST_Difference(mask.g, cover.g) END)).geom AS g
                           FROM mask CROSS JOIN cover WHERE mask.g IS NOT NULL)
             SELECT n.feature_id::text, NULL::text AS other, ST_AsGeoJSON(gaps.g, 15) AS geo,
                    n.feature_id::text AS fix_feature, {} AS fix_geo
             FROM gaps
             LEFT JOIN LATERAL (
               SELECT f.feature_id, f.geometry FROM {FEATURES} f
               WHERE {src} AND f.geometry && gaps.g AND ST_Intersects(f.geometry, gaps.g)
               ORDER BY ST_Length(ST_Intersection(ST_Boundary(f.geometry), ST_Boundary(gaps.g))) DESC,
                        f.feature_id
               LIMIT 1) n ON true
             CROSS JOIN LATERAL (SELECT CASE WHEN n.geometry IS NOT NULL
                                  THEN ST_UnaryUnion(ST_Collect(n.geometry, gaps.g)) END AS g) u
             WHERE NOT ST_IsEmpty(gaps.g) AND ST_Area(gaps.g) > 0
             ORDER BY ST_Area(gaps.g) DESC LIMIT {}",
            safe("u.g"),
            LISTED + 1
        ),
        "must_be_covered_by" => format!(
            "SELECT f.feature_id::text, NULL::text AS other, ST_AsGeoJSON(f.geometry, 15) AS geo,
                    NULL::text AS fix_feature, NULL::text AS fix_geo
             FROM {FEATURES} f
             WHERE {src} AND NOT COALESCE(ST_CoveredBy(f.geometry,
                   (SELECT ST_UnaryUnion(ST_Collect(r.geometry)) FROM {FEATURES} r
                     WHERE r.organization_id=$1 AND r.project_id=$2 AND r.source_id=$4
                       AND r.geometry IS NOT NULL AND r.geometry && f.geometry)), false)
             ORDER BY 1 LIMIT {}",
            LISTED + 1
        ),
        "endpoints_must_be_snapped" => format!(
            "WITH e AS (
               SELECT f.feature_id, ST_StartPoint(f.geometry) AS p FROM {FEATURES} f
                WHERE {src} AND NOT ST_IsClosed(f.geometry)
               UNION ALL
               SELECT f.feature_id, ST_EndPoint(f.geometry) FROM {FEATURES} f
                WHERE {src} AND NOT ST_IsClosed(f.geometry))
             SELECT e.feature_id::text, NULL::text AS other, ST_AsGeoJSON(e.p, 15) AS geo,
                    NULL::text AS fix_feature, NULL::text AS fix_geo
             FROM e WHERE NOT EXISTS (SELECT 1 FROM {FEATURES} b
                WHERE b.organization_id=$1 AND b.project_id=$2 AND b.source_id=$3
                  AND b.feature_id<>e.feature_id AND b.geometry && e.p
                  AND ST_Intersects(b.geometry, e.p))
             ORDER BY 1 LIMIT {}",
            LISTED + 1
        ),
        _ => return None,
    })
}

impl EditScope<'_> {
    /// The reference layer of a saved rule. A reference deleted (or no longer a same-CRS polygon
    /// layer) since the rule was saved is refused by name: checking against it would pass or
    /// fail features against a layer nobody can edit any more.
    async fn reference(&mut self, source_id: Uuid, rule: &TopologyRule) -> Result<Uuid, EditError> {
        let reference = rule.reference_source_id.unwrap_or_default();
        let usable: bool = sqlx::query_scalar(REFERENCE_SQL)
            .bind(self.organization_id())
            .bind(self.project_id())
            .bind(reference)
            .bind(source_id)
            .fetch_one(&mut **self.tx_mut())
            .await
            .map_err(db_error)?;
        if usable {
            return Ok(reference);
        }
        Err(EditError::conflict(
            "DATA_RULES_STALE",
            format!(
                "Quy tắc topology '{}' tham chiếu lớp {reference} đã bị xóa hoặc không còn là lớp vùng cùng CRS. Người quản lý cần sửa hoặc bỏ quy tắc này.",
                rule.id
            ),
        )
        .with_details(json!({"draft_preserved": true})))
    }

    /// Commit hook: at-commit topology rules over the features whose geometry changed.
    pub(super) async fn enforce_topology(
        &mut self,
        source_id: Uuid,
        rules: &Compiled,
        changed: &[String],
    ) -> Result<(), EditError> {
        if changed.is_empty() {
            return Ok(());
        }
        let mut violations = Vec::new();
        for rule in rules.topology.iter().filter(|r| r.at_commit) {
            let Some(sql) = at_commit_sql(&rule.kind) else {
                continue;
            };
            let mut query = sqlx::query_as::<_, (String, Option<String>)>(&sql)
                .bind(self.organization_id())
                .bind(self.project_id())
                .bind(source_id)
                .bind(changed);
            if rule.kind == "must_be_covered_by" {
                query = query.bind(self.reference(source_id, rule).await?);
            }
            let rows = query
                .fetch_all(&mut **self.tx_mut())
                .await
                .map_err(db_error)?;
            for (feature_id, other) in rows {
                violations.push(Violation {
                    message: message(&rule.kind, other.as_deref()),
                    feature_id,
                    rule: format!("topology:{}", rule.id),
                    field: None,
                });
            }
        }
        if violations.is_empty() {
            Ok(())
        } else {
            Err(violation_error(violations))
        }
    }

    /// On-demand check of every saved topology rule of a layer, with safe fix proposals.
    pub async fn topology_errors(&mut self, source_id: Uuid) -> Result<Value, EditError> {
        self.authorize(Permission::Read).await?;
        if self.scoped {
            return Err(gis_denied());
        }
        let fields = self.load_fields(source_id).await?;
        let topology: Vec<TopologyRule> = match self.source_rules(source_id, &fields).await? {
            Some(compiled) => compiled.topology,
            None => Vec::new(),
        };
        let (content_revision, count): (String, i64) = sqlx::query_as(
            "SELECT s.content_revision,
                    (SELECT count(*) FROM spatial.reference_features f
                      WHERE f.organization_id=s.organization_id AND f.project_id=s.project_id
                        AND f.source_id=s.id)
             FROM spatial.data_sources s
             WHERE s.organization_id=$1 AND s.project_id=$2 AND s.id=$3",
        )
        .bind(self.organization_id())
        .bind(self.project_id())
        .bind(source_id)
        .fetch_optional(&mut **self.tx_mut())
        .await
        .map_err(db_error)?
        .ok_or_else(|| EditError::not_found("data source not found"))?;
        if count > TOPOLOGY_MAX_FEATURES {
            return Err(EditError::validation(
                "TOPOLOGY_LIMIT",
                format!("kiểm tra topology theo yêu cầu hỗ trợ tối đa {TOPOLOGY_MAX_FEATURES} đối tượng mỗi lớp"),
            ));
        }
        sqlx::query("SET LOCAL statement_timeout = '30s'")
            .execute(&mut **self.tx_mut())
            .await
            .map_err(db_error)?;
        let mut summary = Vec::new();
        let mut items = Vec::new();
        for rule in &topology {
            let Some(sql) = on_demand_sql(&rule.kind) else {
                continue;
            };
            let mut query = sqlx::query(&sql)
                .bind(self.organization_id())
                .bind(self.project_id())
                .bind(source_id);
            if matches!(
                rule.kind.as_str(),
                "must_not_have_gaps" | "must_be_covered_by"
            ) {
                query = query.bind(self.reference(source_id, rule).await?);
            }
            let rows = query
                .fetch_all(&mut **self.tx_mut())
                .await
                .map_err(db_error)?;
            let listed = rows.len().min(LISTED as usize);
            summary.push(
                json!({"id": rule.id, "kind": rule.kind, "at_commit": rule.at_commit,
                                "count": listed, "truncated": rows.len() > listed}),
            );
            for row in rows.iter().take(listed) {
                let parse = |text: Option<String>| -> Result<Value, EditError> {
                    text.map_or(Ok(Value::Null), |t| {
                        serde_json::from_str(&t)
                            .map_err(|_| EditError::Internal("topology GeoJSON".into()))
                    })
                };
                let fix_feature: Option<String> = get(row, "fix_feature")?;
                let fix_geometry = parse(get(row, "fix_geo")?)?;
                let other: Option<String> = get(row, "other")?;
                let feature_id: Option<String> = get(row, "feature_id")?;
                items.push(json!({
                    "rule": rule.id, "kind": rule.kind,
                    "feature_id": feature_id, "other": other,
                    "message": message(&rule.kind, other.as_deref()),
                    "geometry": parse(get(row, "geo")?)?,
                    "fix": match (fix_feature, fix_geometry) {
                        (Some(feature_id), geometry) if !geometry.is_null() =>
                            json!({"feature_id": feature_id, "geometry": geometry}),
                        _ => Value::Null,
                    },
                }));
            }
        }
        Ok(json!({
            "source_id": source_id, "content_revision": content_revision,
            "rules": summary, "items": items,
        }))
    }
}
