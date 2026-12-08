//! Geometry, inspection receipts and loss accounting for projected-grid CAD import.
pub(crate) mod delta;
pub(crate) mod draft;
mod geometry;
mod native_draft;
mod placement;
mod records;
pub(crate) mod reference;
use crate::connectors::transfer_worker::WorkerError;
use crate::transfers::codec::{py_float, Geom};
use ovg_storage::spatial_pins::{schema_revision_digest, FieldSpec};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(super) enum CadError {
    /// A construct outside the native DXF profile; refused with `unsupported_dxf`.
    Compatibility,
    Validation(&'static str, String),
    /// An uncaught reference exception (the worker reports it as HTTP 500).
    Internal(String),
}
impl CadError {
    fn coded(code: &'static str, message: &str) -> Self {
        Self::Validation(code, message.to_owned())
    }
}
type Result<T> = std::result::Result<T, CadError>;

fn unsupported(message: &str) -> WorkerError {
    WorkerError::coded("CAD_NATIVE_UNSUPPORTED", message)
}
fn unsupported_dxf() -> WorkerError {
    unsupported("This DXF uses a construct the native CAD engine does not support")
}

/// The reference decodes the payload with `bytes.decode("utf-8")` and reports a
/// failure as INVALID_DXF with CPython's message, which depends only on the
/// bytes (probed with CPython 3.13.18; legacy ANSI_1258 drawings land here):
/// one bad byte is named with its value, a longer bad or truncated sequence by
/// its position range; a lead byte that cannot start a sequence is "invalid
/// start byte", a truncated tail "unexpected end of data", anything else
/// "invalid continuation byte".
fn utf8_error(bytes: &[u8], err: std::str::Utf8Error) -> CadError {
    let start = err.valid_up_to();
    let (len, reason) = match err.error_len() {
        None => (bytes.len() - start, "unexpected end of data"),
        Some(n) => {
            let lead = bytes[start];
            let reason = if n == 1 && (matches!(lead, 0x80..=0xC1) || lead >= 0xF5) {
                "invalid start byte"
            } else {
                "invalid continuation byte"
            };
            (n, reason)
        }
    };
    let what = if len == 1 {
        format!("byte 0x{:02x} in position {start}", bytes[start])
    } else {
        format!("bytes in position {start}-{}", start + len - 1)
    };
    CadError::Validation(
        "INVALID_DXF",
        format!("invalid DXF document: 'utf-8' codec can't decode {what}: {reason}"),
    )
}

#[derive(Deserialize)]
pub(crate) struct Inspect {
    units: crate::cad_dxf::Unit,
    crs_code: i32,
    curve_tolerance_m: Option<f64>,
}
#[derive(Deserialize)]
pub(crate) struct PlacedInspect {
    #[serde(flatten)]
    inspect: Inspect,
    document_id: uuid::Uuid,
    version: i32,
    georef: placement::Request,
}
impl PlacedInspect {
    pub(crate) fn run(&self, bytes: &[u8]) -> std::result::Result<Value, WorkerError> {
        let fitted = self.georef.fit(self.document_id, self.version)?;
        if self.georef.units
            != match self.inspect.units {
                crate::cad_dxf::Unit::Meter => ovg_core::cad_placement::CadUnit::Meter,
                crate::cad_dxf::Unit::Centimeter => ovg_core::cad_placement::CadUnit::Centimeter,
                crate::cad_dxf::Unit::Millimeter => ovg_core::cad_placement::CadUnit::Millimeter,
            }
            || self.inspect.curve_tolerance_m.is_some()
        {
            return Err(placement::georef(
                "Unsupported control-point placement profile",
            ));
        }
        // The inspection receipt hashes every floating-point fit field; the
        // kernel reproduces the reference's CPython sum/hypot bit for bit.
        let mut report = match self.inspect.inspect(bytes, true) {
            Ok(value) => value,
            Err(CadError::Compatibility) => return Err(unsupported_dxf()),
            Err(CadError::Validation(code, message)) => {
                return Err(WorkerError::coded(code, &message))
            }
            Err(CadError::Internal(message)) => return Err(WorkerError::internal(&message)),
        };
        let mut web_positions = Vec::new();
        let mut native_positions = Vec::new();
        let mut wkts = Vec::new();
        let features = report["features"]
            .as_array_mut()
            .ok_or_else(|| placement::georef("Missing DXF features"))?;
        for feature in features {
            let shape: Geom = serde_json::from_value(feature["geometry"].clone())
                .map_err(|_| placement::georef("Invalid CAD geometry"))?;
            for p in shape.positions() {
                if let Some(native) = fitted.native_point(p).map_err(placement::georef)? {
                    native_positions.push(native);
                }
            }
            let shape =
                placement::transform(shape, |p| fitted.web_point(p).map_err(placement::georef))?;
            web_positions.extend(shape.positions());
            let wkt = shape.wkt();
            feature["wkt"] = json!(wkt);
            feature
                .as_object_mut()
                .ok_or_else(|| placement::georef("Invalid CAD feature"))?
                .remove("geometry");
            wkts.push(wkt);
        }
        let metadata = fitted.metadata(self.document_id, self.version);
        let profile = format!(
            r#"["dxf-2d-bounded-v1", "{}", "{}", 3857, null, {}]"#,
            report["sha256"]
                .as_str()
                .ok_or_else(|| placement::georef("Missing drawing digest"))?,
            metadata["units"]
                .as_str()
                .ok_or_else(|| placement::georef("Missing CAD units"))?,
            placement::ordered_metadata(&metadata)
        );
        report["inspection_fingerprint"] = json!(hex::encode(Sha256::digest(profile.as_bytes())));
        report["crs_code"] = json!(3857);
        report["wkts"] = json!(wkts);
        report["has_placement"] = json!(true);
        let summary = &mut report["entity_summary"];
        summary["spatial_mapping"] = json!("control_point_similarity_grid_metres");
        summary["cad_document_id"] = json!(self.document_id);
        summary["cad_document_version"] = json!(self.version);
        summary["placement"] = metadata;
        if !native_positions.is_empty() {
            summary["native_placed_extent"] = placement::extent(native_positions.into_iter())?;
        }
        summary["placed_extent"] = placement::extent(web_positions.into_iter())?;
        Ok(report)
    }
}

fn increment(counts: &mut BTreeMap<String, usize>, name: &str) {
    *counts.entry(name.to_owned()).or_default() += 1;
}
impl Inspect {
    pub(crate) fn run(&self, bytes: &[u8]) -> std::result::Result<Value, WorkerError> {
        match self.inspect(bytes, false) {
            Ok(v) => Ok(v),
            Err(CadError::Compatibility) => Err(unsupported_dxf()),
            Err(CadError::Validation(code, msg)) => Err(WorkerError::coded(code, &msg)),
            Err(CadError::Internal(msg)) => Err(WorkerError::internal(&msg)),
        }
    }
    fn inspect(&self, bytes: &[u8], include_geometry: bool) -> Result<Value> {
        let tolerance = self.curve_tolerance_m;
        if tolerance.is_some_and(|t| !(1e-6..=1000.).contains(&t)) {
            return Err(CadError::coded(
                "INVALID_CAD_TOLERANCE",
                "curve tolerance must be within [0.000001, 1000] grid metres",
            ));
        }
        if bytes.len() > records::MAX_BYTES {
            return Err(CadError::coded(
                "CAD_FILE_LIMIT",
                "CAD upload size unsupported",
            ));
        }
        let text = std::str::from_utf8(bytes).map_err(|e| utf8_error(bytes, e))?;
        let limits = records::Limits::standard();
        let tags = records::pairs(text, &limits)?;
        let doc = records::read(&tags, &limits)?;
        if !matches!(doc.version, "AC1024" | "AC1027" | "AC1032") {
            return Err(CadError::coded(
                "CAD_VERSION_UNSUPPORTED",
                "supported DXF versions are R2010, R2013 and R2018",
            ));
        }
        use crate::cad_dxf::Unit;
        let (units, declared, scale) = match self.units {
            Unit::Meter => ("meter", 6, 1.0),
            Unit::Centimeter => ("centimeter", 5, 0.01),
            Unit::Millimeter => ("millimeter", 4, 0.001),
        };
        if doc.units != 0 && doc.units != declared {
            return Err(CadError::coded(
                "CAD_UNIT_MISMATCH",
                "DXF declared units do not match the selected supported units",
            ));
        }
        let mut counts = BTreeMap::new();
        let mut layers = BTreeMap::new();
        let mut unsupported = BTreeMap::new();
        let mut approximations = std::collections::BTreeSet::new();
        let mut curves = Vec::new();
        let mut mapping = Vec::new();
        let mut buckets: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        let mut total = 0usize;
        for (i, e) in doc.entities.iter().enumerate() {
            // The reference raises at the 10 001st entity, after the errors of the
            // first 10 000 (version and unit checks above come first as well).
            if i >= records::MAX_ENTITIES {
                return Err(CadError::coded(
                    "CAD_ENTITY_LIMIT",
                    "DXF entity limit exceeded",
                ));
            }
            // The reference reads `ent.dxf.get("layer")` first; a type without a
            // layer attribute raises DXFAttributeError, reported as HTTP 500.
            if e.missing_layer {
                return Err(CadError::Internal(format!(
                    "Invalid DXF attribute \"layer\" for entity {}",
                    e.kind
                )));
            }
            increment(&mut counts, e.kind);
            increment(&mut layers, e.layer);
            let mut row =
                json!({"handle":e.handle,"entity":e.kind,"layer":e.layer,"feature_id":null});
            if let Some(shape) = geometry::convert(e, scale, tolerance)? {
                let id = format!("dxf_{}", i + 1);
                let family = shape.family;
                total += shape.points.len();
                if total > 200_000 {
                    return Err(CadError::coded(
                        "CAD_CURVE_LIMIT",
                        "DXF total position limit exceeded",
                    ));
                }
                let disposition = if let Some(bound) = shape.deviation {
                    approximations.insert(format!("{}_TESSELLATED_BOUNDED", e.kind));
                    curves.push((family,json!({"handle":e.handle,"feature_id":id,"entity":e.kind,"position_count":shape.points.len(),"max_chord_deviation_grid_m":bound})));
                    "approximated"
                } else {
                    "mapped"
                };
                row["family"] = json!(family);
                row["disposition"] = json!(disposition);
                row["feature_id"] = json!(id);
                let ty = if shape.closed_polyline {
                    "LWPOLYLINE_CLOSED"
                } else {
                    e.kind
                };
                let geom = match family {
                    "Point" => Geom::Point(shape.points[0]),
                    "Polygon" => Geom::Polygon(vec![shape.points]),
                    _ => Geom::Line(shape.points),
                };
                let mut feature = json!({"feature_id":id,"attributes":{"cad_layer":e.layer,"cad_entity":ty},"wkt":geom.wkt()});
                // Internal consumers share the exact decoder output; never
                // round-trip WKT or change the public inspect report.
                if include_geometry {
                    feature["geometry"] =
                        serde_json::to_value(&geom).map_err(|_| CadError::Compatibility)?;
                }
                buckets.entry(family).or_default().push(feature);
            } else {
                row["disposition"] = json!("unsupported");
                increment(&mut unsupported, e.kind);
            }
            mapping.push(row);
        }
        // max_by_key picks the last tie. The CAD contract prefers polygon, line, point.
        let family = ["Point", "LineString", "Polygon"]
            .into_iter()
            .max_by_key(|f| buckets.get(f).map_or(0, Vec::len))
            .unwrap();
        let features = buckets.remove(family).ok_or_else(|| {
            CadError::coded(
                "EMPTY_CAD_IMPORT",
                "DXF contains no supported 2D vector entities",
            )
        })?;
        let dropped: BTreeMap<_, _> = buckets.into_iter().map(|(f, b)| (f, b.len())).collect();
        // The reference excludes curve details by HANDLE (dxf_codec.py), so
        // entities that share a handle share the exclusion.
        let mut excluded = std::collections::BTreeSet::new();
        for row in &mut mapping {
            if row["family"].as_str().is_some_and(|f| f != family) {
                row["disposition"] = json!("excluded_secondary_family");
                row["feature_id"] = Value::Null;
                excluded.insert(row["handle"].as_str().unwrap_or("").to_owned());
            }
        }
        let details: Vec<_> = curves
            .into_iter()
            .map(|(_, mut c)| {
                let out = excluded.contains(c["handle"].as_str().unwrap_or(""));
                c["disposition"] = json!(if out {
                    "excluded_secondary_family"
                } else {
                    "approximated"
                });
                if out {
                    c["feature_id"] = Value::Null;
                }
                c
            })
            .collect();
        let fields: Vec<_> = [("cad_layer", "CAD Layer"), ("cad_entity", "CAD Entity")]
            .into_iter()
            .enumerate()
            .map(|(i, (id, name))| FieldSpec {
                field_id: id.into(),
                name: name.into(),
                ordinal: i as i32,
                field_type: "text".into(),
                nullable: false,
                schema_revision: "0".repeat(64),
            })
            .collect();
        let schema = schema_revision_digest(&fields, family, "XY", "known");
        let sha = hex::encode(Sha256::digest(bytes));
        let profile = format!(
            r#"["dxf-2d-bounded-v1", "{sha}", "{units}", {}, {}]"#,
            self.crs_code,
            tolerance.map(py_float).unwrap_or_else(|| "null".into())
        );
        let fingerprint = hex::encode(Sha256::digest(profile.as_bytes()));
        let summary = json!({"dxf_version":doc.version,"profile":"dxf-2d-bounded-v1","scope":"modelspace_only","units":units,"declared_insunits":doc.units,"scale_to_meters":scale,"entity_counts":counts,"layer_counts":layers,"published_family":family,"published_feature_count":features.len(),"entity_mapping":mapping,"spatial_mapping":"caller_asserted_projected_grid_xy_scaled_to_meters"});
        let report = json!({"unsupported_entities":unsupported,"dropped_secondary_families":dropped,"curve_approximations":approximations,"curve_tolerance_grid_m":tolerance,"curve_details":details,"elevation_z_dropped":false,"requires_acknowledgement":!unsupported.is_empty()||!dropped.is_empty()||!approximations.is_empty(),"silent_loss":false,"survey_grade":false});
        let wkts: Vec<_> = features.iter().map(|f| &f["wkt"]).collect();
        Ok(
            json!({"ok":true,"family":family,"crs_code":self.crs_code,"sha256":sha,"inspection_fingerprint":fingerprint,"schema_rev":schema,"entity_summary":summary,"loss_report":report,"wkts":wkts,"features":features,"has_placement":false}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(entities: &str, tolerance: Option<f64>) -> Result<Value> {
        let text = format!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n0\nENDSEC\n\
             0\nSECTION\n2\nTABLES\n0\nBLOCK_RECORD\n5\n1F\n2\n*Model_Space\n\
             0\nBLOCK_RECORD\n5\n1B\n2\n*Paper_Space\n0\nENDSEC\n\
             0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
        );
        Inspect {
            units: crate::cad_dxf::Unit::Meter,
            crs_code: 3857,
            curve_tolerance_m: tolerance,
        }
        .inspect(text.as_bytes(), false)
    }
    fn code(result: Result<Value>) -> &'static str {
        match result {
            Err(CadError::Validation(code, _)) => code,
            other => panic!("{other:?}"),
        }
    }
    const LINE: &str = "0\nLINE\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                        10\n0\n20\n0\n11\n1\n21\n1\n";

    /// UNVERIFIED (not run). Reference probe (dxf_codec.py, ezdxf 1.4.5): the
    /// CIRCLE keeps its row but its curve detail is excluded because another
    /// excluded row (the LINE) shares handle B1 and exclusion is keyed by handle.
    #[test]
    fn curve_details_are_excluded_by_handle_like_the_reference() {
        let circle = "0\nCIRCLE\n5\nB1\n330\n1F\n100\nAcDbEntity\n8\nC\n100\nAcDbCircle\n\
                      10\n0\n20\n0\n40\n5\n";
        let ring = "0\nLWPOLYLINE\n5\nB2\n330\n1F\n100\nAcDbEntity\n8\nP\n100\nAcDbPolyline\n\
                    90\n4\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n10\n0\n20\n10\n";
        let line = "0\nLINE\n5\nB1\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                    10\n0\n20\n0\n11\n1\n21\n1\n";
        let report = inspect(&format!("{circle}{ring}{line}"), Some(0.01)).unwrap();
        let rows = &report["entity_summary"]["entity_mapping"];
        assert_eq!(rows[0]["disposition"], "approximated");
        assert_eq!(rows[2]["disposition"], "excluded_secondary_family");
        let detail = &report["loss_report"]["curve_details"][0];
        assert_eq!(detail["handle"], "B1");
        assert_eq!(detail["disposition"], "excluded_secondary_family");
        assert!(detail["feature_id"].is_null());
        // Without the clashing handle the detail stays approximated.
        let line = line.replace("B1", "B3");
        let report = inspect(&format!("{circle}{ring}{line}"), Some(0.01)).unwrap();
        let detail = &report["loss_report"]["curve_details"][0];
        assert_eq!(detail["disposition"], "approximated");
        assert_eq!(detail["feature_id"], "dxf_1");
    }

    /// UNVERIFIED (not run). Expected messages are CPython 3.13.18 `bytes.decode`
    /// probes; the reference wraps them as INVALID_DXF (legacy code-page files).
    #[test]
    fn non_utf8_payloads_get_the_reference_decode_message() {
        let cases: [(&[u8], &str); 12] = [
            (b"ab\xff", "byte 0xff in position 2: invalid start byte"),
            (
                b"ab\xe1\x80Ac",
                "bytes in position 2-3: invalid continuation byte",
            ),
            (b"\xe1\x80", "bytes in position 0-1: unexpected end of data"),
            (b"x\xc3", "byte 0xc3 in position 1: unexpected end of data"),
            (b"\xc0\x80", "byte 0xc0 in position 0: invalid start byte"),
            (
                b"\xed\xa0\x80",
                "byte 0xed in position 0: invalid continuation byte",
            ),
            (
                b"\xf0\x9f\x98",
                "bytes in position 0-2: unexpected end of data",
            ),
            (b"\xf5abc", "byte 0xf5 in position 0: invalid start byte"),
            (b"\x80", "byte 0x80 in position 0: invalid start byte"),
            (
                b"abc\xf0\x90\x80A",
                "bytes in position 3-5: invalid continuation byte",
            ),
            (
                b"\xe0\x80\x80",
                "byte 0xe0 in position 0: invalid continuation byte",
            ),
            (
                b"\xc3(",
                "byte 0xc3 in position 0: invalid continuation byte",
            ),
        ];
        for (bytes, tail) in cases {
            let err = std::str::from_utf8(bytes).unwrap_err();
            match utf8_error(bytes, err) {
                CadError::Validation(code, message) => {
                    assert_eq!(code, "INVALID_DXF");
                    assert_eq!(
                        message,
                        format!("invalid DXF document: 'utf-8' codec can't decode {tail}")
                    );
                }
                other => panic!("{other:?}"),
            }
        }
    }

    /// UNVERIFIED (not run). The reference raises CAD_ENTITY_LIMIT at the 10 001st
    /// entity, after the errors of the earlier ones; oversized files are refused.
    #[test]
    fn limits_are_raised_in_the_reference_order() {
        let many = LINE.repeat(records::MAX_ENTITIES + 1);
        assert_eq!(code(inspect(&many, None)), "CAD_ENTITY_LIMIT");
        let zero = "0\nLINE\n330\n1F\n100\nAcDbEntity\n8\nL\n100\nAcDbLine\n\
                    10\n0\n20\n0\n11\n0\n21\n0\n";
        assert_eq!(code(inspect(&format!("{zero}{many}"), None)), "INVALID_DXF");
        assert!(inspect(&LINE.repeat(records::MAX_ENTITIES), None).is_ok());
    }

    #[test]
    fn oversized_uploads_are_refused_before_parsing() {
        let big = vec![b' '; records::MAX_BYTES + 1];
        let request = Inspect {
            units: crate::cad_dxf::Unit::Meter,
            crs_code: 3857,
            curve_tolerance_m: None,
        };
        match request.inspect(&big, false) {
            Err(CadError::Validation(code, _)) => assert_eq!(code, "CAD_FILE_LIMIT"),
            other => panic!("{other:?}"),
        }
    }
}
