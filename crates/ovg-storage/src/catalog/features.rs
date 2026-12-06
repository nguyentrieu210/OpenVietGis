//! Pinned feature reads (`pageSpatialFeatures`, `getSpatialFeature`).
//!
//! Response CRS copies run the registry's fixed `ST_TransformPipeline` steps in
//! PostGIS, as the Python reference does; never a bare `ST_Transform`.

use std::collections::HashSet;

use ovg_core::crs::{
    native_storage_coordinate_wire, reference_transformation, CoordinateBounds, FixtureRequirement,
    TransformationProfile,
};
use ovg_core::AppError;
use ovg_spatial::{parse_wkb, to_geojson, ValidationLimits};
use serde_json::{json, Value};
use sqlx::Row;
use uuid::Uuid;

use super::{db_error, resource_not_found, ProjectRead};

/// One validated feature read request.
pub struct FeatureRequest<'r> {
    pub layer_id: Uuid,
    pub content_revision: &'r str,
    pub schema_revision: &'r str,
    pub include_geometry: bool,
    pub response_crs: Option<u32>,
}

/// SPEC 090 OGC window: an optional bbox and offset paging over the same pinned read.
pub struct FeatureWindow {
    /// `[min_x, min_y, max_x, max_y]`, in the native CRS when `bbox_native`, else in the
    /// response CRS.
    pub bbox: Option<[f64; 4]>,
    pub bbox_native: bool,
    pub offset: i64,
    pub limit: usize,
}

enum Selection<'r> {
    Page {
        after: Option<&'r str>,
        limit: usize,
    },
    One(&'r str),
    Window(&'r FeatureWindow),
}

struct Snapshot {
    context: Value,
    source_id: Uuid,
    native: u32,
    family: String,
    fields: HashSet<String>,
    target: Option<(u32, Value)>,
    edge: Option<&'static TransformationProfile>,
    native_projection: Option<crate::native_projection::NativeProjection>,
    datum_read: Option<super::regional_crs::VerifiedDatumRead>,
}

impl ProjectRead<'_> {
    pub async fn feature_page(
        &mut self,
        request: &FeatureRequest<'_>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<Value, AppError> {
        let snapshot = self.feature_snapshot(request).await?;
        if !(1..=1000).contains(&limit) {
            return Err(invalid_request("feature page limit out of bounds"));
        }
        if let Some(after) = after {
            let pins: Option<(String, String)> = sqlx::query_as(
                "SELECT content_revision, schema_revision FROM spatial.reference_features
                 WHERE organization_id = $1 AND project_id = $2 AND source_id = $3
                   AND feature_id = $4",
            )
            .bind(self.tx.organization_id())
            .bind(self.project_id)
            .bind(snapshot.source_id)
            .bind(after)
            .fetch_optional(&mut **self.tx.tx_mut())
            .await
            .map_err(db_error)?;
            // A cursor hidden by object RLS is indistinguishable from a missing one.
            let (content, schema) = pins.ok_or_else(AppError::invalid_cursor)?;
            if (content.as_str(), schema.as_str())
                != (request.content_revision, request.schema_revision)
            {
                return Err(AppError::internal("stored cursor pins disagree"));
            }
        }
        let mut items = self
            .feature_rows(&snapshot, request, Selection::Page { after, limit })
            .await?;
        let next = (items.len() > limit).then(|| {
            items.truncate(limit);
            items[limit - 1]["feature_id"].clone()
        });
        Ok(json!({
            "context": snapshot.context,
            "items": items,
            "next_after_feature_id": next,
        }))
    }

    /// Features in key order after `window.offset`; at most `window.limit + 1` items, so the
    /// caller sees whether a next page exists.
    pub async fn feature_window(
        &mut self,
        request: &FeatureRequest<'_>,
        window: &FeatureWindow,
    ) -> Result<Value, AppError> {
        if !(1..=5000).contains(&window.limit) || !(0..=1_000_000).contains(&window.offset) {
            return Err(invalid_request("feature window out of bounds"));
        }
        if window
            .bbox
            .is_some_and(|b| b.iter().any(|v| !v.is_finite()) || b[0] >= b[2] || b[1] >= b[3])
        {
            return Err(invalid_request("invalid bbox"));
        }
        let snapshot = self.feature_snapshot(request).await?;
        if window.bbox.is_some() && snapshot.target.is_none() {
            return Err(invalid_request("bbox requires geometry"));
        }
        let items = self
            .feature_rows(&snapshot, request, Selection::Window(window))
            .await?;
        Ok(json!({ "context": snapshot.context, "items": items }))
    }

    pub async fn feature_detail(
        &mut self,
        request: &FeatureRequest<'_>,
        feature_id: &str,
    ) -> Result<Value, AppError> {
        let snapshot = self.feature_snapshot(request).await?;
        let feature = self
            .feature_rows(&snapshot, request, Selection::One(feature_id))
            .await?
            .pop()
            .ok_or_else(resource_not_found)?;
        Ok(json!({ "context": snapshot.context, "feature": feature }))
    }

    async fn feature_snapshot(
        &mut self,
        request: &FeatureRequest<'_>,
    ) -> Result<Snapshot, AppError> {
        let layer = self
            .layer_rows(Some(request.layer_id), None, 1)
            .await?
            .pop()
            .ok_or_else(resource_not_found)?;
        let source_id: Uuid = layer.try_get("source_id").map_err(db_error)?;
        let record = self.get_source_record(source_id).await?;
        if !record.ready {
            return Err(AppError::conflict(
                "SOURCE_NOT_READY",
                "The source is not ready.",
            ));
        }
        let wire = record.wire;
        let content = wire["content_revision"].as_str().unwrap_or_default();
        let schema = wire["schema_revision"].as_str().unwrap_or_default();
        if (content, schema) != (request.content_revision, request.schema_revision) {
            return Err(AppError::conflict(
                "STALE_READ_PIN",
                "Read pins changed; reload the source and start a new traversal.",
            ));
        }
        let native = wire["stored_crs"]["code"]
            .as_u64()
            .and_then(|code| u32::try_from(code).ok())
            .ok_or_else(|| AppError::internal("ready source requires native CRS"))?;
        let mut target = None;
        let mut edge = None;
        let mut native_projection = None;
        let mut datum_read = None;
        if request.include_geometry {
            let code = request.response_crs.unwrap_or(native);
            let reference = native_storage_coordinate_wire(code)
                .ok_or_else(|| AppError::unsupported_crs(code))?;
            if code == 4326 && ovg_core::crs::is_extended_native_vn2000(native) {
                if self.gis_scoped {
                    return Err(out_of_area());
                }
                let org = self.tx.organization_id();
                datum_read = Some(
                    super::regional_crs::verify_extended_datum_read(
                        self.tx.tx_mut(),
                        org,
                        self.project_id,
                        source_id,
                        native,
                        "f.geometry",
                    )
                    .await?,
                );
            } else if code != native && crate::native_projection::is_native_pair(native, code) {
                if self.gis_scoped {
                    return Err(out_of_area());
                }
                let projection = crate::native_projection::NativeProjection::new(native, code)?;
                let org = self.tx.organization_id();
                projection
                    .verify_source(self.tx.tx_mut(), org, self.project_id, source_id)
                    .await?;
                native_projection = Some(projection);
            } else if code != native {
                edge = Some(
                    reference_transformation(native, code)
                        .ok_or_else(|| AppError::unsupported_transformation(native, code))?,
                );
            }
            target = Some((code, reference));
        } else if request.response_crs.is_some() {
            return Err(invalid_request("response CRS requires geometry"));
        }
        if let Some(candidate) = edge.filter(|e| e.fixture_requirement != FixtureRequirement::None)
        {
            if self.gis_scoped {
                return Err(out_of_area());
            }
            let org = self.tx.organization_id();
            edge = Some(
                super::regional_crs::verify_regional_read(
                    self.tx.tx_mut(),
                    org,
                    self.project_id,
                    source_id,
                    candidate,
                )
                .await?,
            );
        }
        let fields = wire["schema"]["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|field| field["field_id"].as_str().map(str::to_owned))
            .collect();
        let context = json!({
            "organization_id": self.tx.organization_id(),
            "project_id": self.project_id,
            "layer_id": request.layer_id,
            "source_id": source_id,
            "content_revision": content,
            "schema_revision": schema,
            "geometry_included": request.include_geometry,
            "response_crs": target.as_ref().map(|(_, reference)| reference.clone()),
            "transformation": edge.map(TransformationProfile::to_wire).or_else(||native_projection.as_ref().map(|p|p.wire())).or_else(||datum_read.as_ref().map(|r|r.wire.clone())),
        });
        Ok(Snapshot {
            context,
            source_id,
            native,
            family: wire["schema"]["geometry_family"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            fields,
            target,
            edge,
            native_projection,
            datum_read,
        })
    }

    async fn feature_rows(
        &mut self,
        snapshot: &Snapshot,
        request: &FeatureRequest<'_>,
        selection: Selection<'_>,
    ) -> Result<Vec<Value>, AppError> {
        let steps = snapshot.edge.map_or(&[][..], |edge| edge.steps);
        let mut response = if steps.is_empty() {
            "NULL::geometry".to_owned()
        } else {
            "f.geometry".to_owned()
        };
        for (index, step) in steps.iter().enumerate() {
            // Function and SRID come from the static registry; pipelines are bound.
            let function = if step.inverse {
                "ST_InverseTransformPipeline"
            } else {
                "ST_TransformPipeline"
            };
            response = format!(
                "{function}({response}, ${}, {})",
                index + 6,
                step.target_code
            );
        }
        if let Some(edge) = snapshot.edge {
            response = super::regional_crs::guard_national_edge(edge, "f.geometry", response);
        }
        if let Some(projection) = &snapshot.native_projection {
            response = projection.expression("f.geometry");
        }
        if let Some(datum) = &snapshot.datum_read {
            response = datum.expression.clone();
        }
        // Bound after the pipelines: the offset, then the bbox envelopes, each with its SRID.
        let extra = steps.len() + 6;
        let transformed = !steps.is_empty()
            || snapshot.native_projection.is_some()
            || snapshot.datum_read.is_some();
        let (filter, key, maximum, offset, envelopes) = match selection {
            Selection::Page { after, limit } => (
                r#"($4::text IS NULL OR f.feature_id COLLATE "C" > $4)"#.to_owned(),
                after,
                limit as i64 + 1,
                0_i64,
                Vec::new(),
            ),
            Selection::One(feature_id) => (
                "f.feature_id = $4".to_owned(),
                Some(feature_id),
                1,
                0,
                Vec::new(),
            ),
            Selection::Window(window) => {
                // The native column keeps its spatial index (an untransformed response has the
                // native coordinates); a transformed response-CRS bbox filters the same
                // geometry the client receives.
                let native = window.bbox_native || !transformed;
                let (geometry, srid) = if native {
                    ("f.geometry", snapshot.native)
                } else {
                    let code = snapshot
                        .target
                        .as_ref()
                        .map_or(snapshot.native, |(code, _)| *code);
                    ("t.geometry", code)
                };
                let envelope = |index: usize| {
                    let n = extra + 5 * index;
                    format!(
                        "ST_MakeEnvelope(${}, ${}, ${}, ${}, ${})",
                        n + 1,
                        n + 2,
                        n + 3,
                        n + 4,
                        n + 5
                    )
                };
                let mut filter = "$4::text IS NULL".to_owned();
                let mut envelopes = Vec::new();
                if let Some(bbox) = window.bbox {
                    // The partial GiST index covers present rows only, and a ready source holds
                    // nothing else (any other row fails the pinned-source check below).
                    filter.push_str(" AND f.geometry_state = 'present'");
                    // A transformed exact test transforms each row it sees, so the indexed
                    // native column narrows the rows first. No candidate can fail that
                    // transform: the snapshot verified every feature of the pinned source under
                    // this same pipeline (the unverified Web Mercator inverse is total).
                    let prefilter = if native {
                        None
                    } else {
                        native_prefilter(srid, snapshot.native, bbox)
                    };
                    if let Some(native_box) = prefilter {
                        filter.push_str(&format!(" AND f.geometry && {}", envelope(0)));
                        envelopes.push((native_box, snapshot.native));
                    }
                    filter.push_str(&format!(
                        " AND ST_Intersects({geometry}, {})",
                        envelope(envelopes.len())
                    ));
                    envelopes.push((bbox, srid));
                }
                (
                    filter,
                    None,
                    window.limit as i64 + 1,
                    window.offset,
                    envelopes,
                )
            }
        };
        let sql = format!(
            r#"SELECT f.feature_id, f.attributes, f.geometry_state, f.content_revision,
                      f.schema_revision, ST_SRID(f.geometry) AS native_srid,
                      CASE WHEN ST_Zmflag(f.geometry) = 0
                                AND ST_NPoints(f.geometry) BETWEEN 1 AND 4096
                                AND NOT ST_IsEmpty(f.geometry)
                           THEN ST_IsValid(f.geometry) ELSE false END AS valid_geometry,
                      CASE WHEN ST_Zmflag(f.geometry) = 0
                                AND ST_NPoints(f.geometry) BETWEEN 1 AND 4096
                                AND NOT ST_IsEmpty(f.geometry)
                           THEN ST_AsBinary(f.geometry, 'NDR') END AS native_wkb,
                      ST_SRID(t.geometry) AS response_srid,
                      COALESCE(ST_IsValid(t.geometry), false) AS response_valid,
                      ST_AsBinary(t.geometry, 'NDR') AS response_wkb
               FROM spatial.reference_features AS f
               CROSS JOIN LATERAL (SELECT {response} AS geometry) AS t
               WHERE f.organization_id = $1 AND f.project_id = $2 AND f.source_id = $3
                 AND {filter}
               ORDER BY f.feature_id COLLATE "C" LIMIT $5 OFFSET ${extra}"#
        );
        let mut query = sqlx::query(&sql)
            .bind(self.tx.organization_id())
            .bind(self.project_id)
            .bind(snapshot.source_id)
            .bind(key)
            .bind(maximum);
        for step in steps {
            query = query.bind(step.pipeline);
        }
        query = query.bind(offset);
        for (bbox, srid) in envelopes {
            query = query
                .bind(bbox[0])
                .bind(bbox[1])
                .bind(bbox[2])
                .bind(bbox[3])
                .bind(i32::try_from(srid).unwrap_or_default());
        }
        let rows = query
            .fetch_all(&mut **self.tx.tx_mut())
            .await
            .map_err(|error| {
                if steps.is_empty()
                    && snapshot.native_projection.is_none()
                    && snapshot.datum_read.is_none()
                {
                    db_error(error)
                } else {
                    transformation_unavailable()
                }
            })?;

        let mut items = Vec::with_capacity(rows.len());
        for row in &rows {
            let feature_id: String = row.try_get("feature_id").map_err(db_error)?;
            let attributes: Value = row.try_get("attributes").map_err(db_error)?;
            let state: String = row.try_get("geometry_state").map_err(db_error)?;
            let content: String = row.try_get("content_revision").map_err(db_error)?;
            let schema: String = row.try_get("schema_revision").map_err(db_error)?;
            let srid: Option<i32> = row.try_get("native_srid").map_err(db_error)?;
            let valid: bool = row.try_get("valid_geometry").map_err(db_error)?;
            let wkb: Option<Vec<u8>> = row.try_get("native_wkb").map_err(db_error)?;
            let schema_matches = attributes.as_object().is_some_and(|object| {
                object.len() == snapshot.fields.len()
                    && object.keys().all(|key| snapshot.fields.contains(key))
            });
            if state != "present"
                || !valid
                || (content.as_str(), schema.as_str())
                    != (request.content_revision, request.schema_revision)
                || srid != i32::try_from(snapshot.native).ok()
                || !schema_matches
            {
                return Err(AppError::internal(
                    "stored feature disagrees with its pinned source",
                ));
            }
            let mut item = json!({
                "feature_id": feature_id,
                "attributes": attributes,
                "geometry_state": "present",
            });
            let native = geometry(wkb.as_deref(), &snapshot.family)
                .ok_or_else(|| AppError::internal("ready feature has invalid geometry"))?;
            if let Some((code, reference)) = &snapshot.target {
                let mut output = native;
                if let Some(edge) = snapshot.edge {
                    let bounds = &edge.geographic_bounds;
                    if matches!(snapshot.native, 4326 | 4756)
                        && !within(&output["coordinates"], bounds)
                    {
                        return Err(out_of_area());
                    }
                    let response_srid: Option<i32> =
                        row.try_get("response_srid").map_err(db_error)?;
                    let response_valid: bool = row.try_get("response_valid").map_err(db_error)?;
                    let response: Option<Vec<u8>> =
                        row.try_get("response_wkb").map_err(db_error)?;
                    // A valid feature reads as NULL only when the national guard refused it.
                    if response.is_none() {
                        return Err(out_of_area());
                    }
                    if !response_valid || response_srid != i32::try_from(*code).ok() {
                        return Err(transformation_unavailable());
                    }
                    output = geometry(response.as_deref(), &snapshot.family)
                        .ok_or_else(transformation_unavailable)?;
                    if matches!(*code, 4326 | 4756) && !within(&output["coordinates"], bounds) {
                        return Err(out_of_area());
                    }
                }
                if snapshot.native_projection.is_some() || snapshot.datum_read.is_some() {
                    let response_srid: Option<i32> =
                        row.try_get("response_srid").map_err(db_error)?;
                    let valid: bool = row.try_get("response_valid").map_err(db_error)?;
                    let wkb: Option<Vec<u8>> = row.try_get("response_wkb").map_err(db_error)?;
                    if wkb.is_none() && snapshot.datum_read.is_some() {
                        return Err(out_of_area());
                    }
                    if !valid || response_srid != i32::try_from(*code).ok() {
                        return Err(transformation_unavailable());
                    }
                    output = geometry(wkb.as_deref(), &snapshot.family)
                        .ok_or_else(transformation_unavailable)?;
                    if let Some(datum) = &snapshot.datum_read {
                        if !within(&output["coordinates"], &datum.bounds) {
                            return Err(out_of_area());
                        }
                    }
                }
                output["coordinate_reference"] = reference.clone();
                item["geometry"] = output;
            }
            items.push(item);
        }
        Ok(items)
    }
}

/// Decode a 2D Point/LineString/Polygon of the source family into GeoJSON.
fn geometry(wkb: Option<&[u8]>, family: &str) -> Option<Value> {
    let parsed = parse_wkb(wkb?, &ValidationLimits::default()).ok()?;
    let value = to_geojson(&parsed.geometry);
    (value["type"] == family).then_some(value)
}

/// A native-CRS box around every feature whose WGS 84 response geometry can meet lon/lat
/// `bbox`, for an index prefilter (`None`: keep the exact test alone). A transformed read only
/// serves geometry inside its route's area (each read checks it), so the bbox is clamped to
/// that area, shrunk where a datum shift could push a node outside; its densified boundary is
/// projected once with the portable national route, then widened by a margin covering the
/// shrink, regional-versus-national datum differences and chord error.
fn native_prefilter(response: u32, native: u32, bbox: [f64; 4]) -> Option<[f64; 4]> {
    const STEPS: u32 = 32;
    if response != 4326 {
        return None;
    }
    let area = ovg_core::crs::crs_route(4326, native)?
        .profile
        .geographic_bounds;
    // The EPSG:6960 shift is under 0.003 degrees; Web Mercator has none.
    let shrink = if ovg_core::crs::is_native_vn2000(native) {
        0.005
    } else {
        0.0
    };
    let x = |v: f64| v.max(area.min_x + shrink).min(area.max_x - shrink);
    let y = |v: f64| v.max(area.min_y + shrink).min(area.max_y - shrink);
    let [w, s, e, n] = [x(bbox[0]), y(bbox[1]), x(bbox[2]), y(bbox[3])];
    let mut out = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for i in 0..=STEPS {
        let t = f64::from(i) / f64::from(STEPS);
        let (lon, lat) = (x(w + (e - w) * t), y(s + (n - s) * t));
        for (px, py) in [(lon, s), (lon, n), (w, lat), (e, lat)] {
            let p =
                ovg_spatial::transform_national(4326, native, ovg_spatial::Coord2D::new(px, py))
                    .ok()?;
            out = [
                out[0].min(p.x),
                out[1].min(p.y),
                out[2].max(p.x),
                out[3].max(p.y),
            ];
        }
    }
    let margin = if matches!(native, 4326 | 4756) {
        0.02
    } else {
        2_000.0
    };
    Some([
        out[0] - margin,
        out[1] - margin,
        out[2] + margin,
        out[3] + margin,
    ])
}

fn within(coordinates: &Value, bounds: &CoordinateBounds) -> bool {
    let Some(items) = coordinates.as_array() else {
        return false;
    };
    match (
        items.first().and_then(Value::as_f64),
        items.get(1).and_then(Value::as_f64),
    ) {
        (Some(x), Some(y)) => items.len() == 2 && bounds.contains(x, y, 0.0),
        _ => !items.is_empty() && items.iter().all(|item| within(item, bounds)),
    }
}

fn invalid_request(message: &'static str) -> AppError {
    AppError::validation("INVALID_FEATURE_REQUEST", message)
}

fn out_of_area() -> AppError {
    AppError::validation(
        "TRANSFORMATION_OUT_OF_AREA",
        "The source is outside the approved operation area or evidence.",
    )
}

fn transformation_unavailable() -> AppError {
    AppError::validation(
        "TRANSFORMATION_UNAVAILABLE",
        "The requested operation is unavailable.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_check_walks_every_vertex() {
        let bounds = CoordinateBounds::new(-180.0, -85.0, 180.0, 85.0);
        assert!(within(&json!([105.0, 21.0]), &bounds));
        assert!(within(
            &json!([[[0.0, 0.0], [1.0, 1.0], [0.0, 0.0]]]),
            &bounds
        ));
        assert!(!within(&json!([[0.0, 0.0], [1.0, 86.0]]), &bounds));
        assert!(!within(&json!([]), &bounds));
        assert!(!within(&json!("x"), &bounds));
    }

    #[test]
    fn native_prefilter_covers_the_window_and_stays_bounded() {
        let native = |code, lon, lat| {
            ovg_spatial::transform_national(4326, code, ovg_spatial::Coord2D::new(lon, lat))
                .unwrap()
        };
        let inside = |b: [f64; 4], p: ovg_spatial::Coord2D| {
            b[0] <= p.x && p.x <= b[2] && b[1] <= p.y && p.y <= b[3]
        };
        // A WGS 84 tile over a VN-2000 TM-3 layer: a small native box around the tile.
        let tile = [106.0, 16.0, 106.01, 16.01];
        let b = native_prefilter(4326, 9210, tile).expect("VN-2000 route");
        for (lon, lat) in [
            (106.0, 16.0),
            (106.01, 16.01),
            (106.005, 16.0),
            (106.0, 16.005),
        ] {
            assert!(inside(b, native(9210, lon, lat)), "{lon},{lat}");
        }
        assert!(b[2] - b[0] < 6_000.0 && b[3] - b[1] < 6_000.0);
        // A world request (QGIS zoomed out) is clamped to the route's area, never diverging.
        let world = native_prefilter(4326, 9210, [-180.0, -90.0, 180.0, 90.0]).expect("world");
        assert!(world.iter().all(|v| v.is_finite()));
        assert!(inside(world, native(9210, 105.8, 21.0)));
        assert!(world[2] - world[0] < 2_000_000.0 && world[3] - world[1] < 2_000_000.0);
        // Outside the area: a sliver at its edge, so the exact test sees few rows.
        let away = native_prefilter(4326, 9210, [0.0, 0.0, 1.0, 1.0]).expect("edge");
        assert!(away[2] - away[0] <= 4_001.0 && away[3] - away[1] <= 4_001.0);
        // Web Mercator up to its latitude limit; geographic VN-2000 widens in degrees.
        let web = native_prefilter(4326, 3857, [-180.0, -90.0, 180.0, 90.0]).expect("web");
        assert!(inside(web, native(3857, 180.0, 85.0)));
        let geo = native_prefilter(4326, 4756, tile).expect("geographic");
        assert!(inside(geo, native(4756, 106.0, 16.0)) && geo[2] - geo[0] < 0.1);
        // Only a WGS 84 response has a portable inverse here.
        assert!(native_prefilter(9210, 4326, tile).is_none());
    }
}
