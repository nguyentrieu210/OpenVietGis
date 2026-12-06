use super::transfer_worker::WorkerError;
use crate::transfers::codec::{self, Geom, Mapping};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

use crate::cad_dxf::{self, Profile};
mod sql;

#[derive(Deserialize)]
pub(super) struct Export {
    format: String,
    layer_name: String,
    crs_code: i32,
    geometry_family: String,
    field_mappings: Vec<Mapping>,
    features: Vec<Value>,
}

fn invalid(message: &str) -> WorkerError {
    WorkerError::invalid(message)
}
impl Export {
    pub(super) fn write(mut self, path: &Path) -> Result<(), WorkerError> {
        if !matches!(
            self.geometry_family.as_str(),
            "Point" | "LineString" | "Polygon"
        ) {
            return Err(invalid("Unsupported layer geometry family."));
        }
        if self.format == "geopackage" {
            let maps = self
                .field_mappings
                .iter()
                .map(Mapping::wire)
                .collect::<Vec<_>>();
            for f in &mut self.features {
                let fields = f
                    .as_object_mut()
                    .ok_or_else(|| invalid("Invalid feature."))?;
                let attrs = fields
                    .remove("attributes")
                    .ok_or_else(|| invalid("Missing attributes."))?;
                fields.insert("properties".into(), attrs);
            }
            crate::vector_export::Layer {
                name: &self.layer_name,
                srid: self.crs_code,
                family: &self.geometry_family,
                features: &self.features,
                deadline: None,
            }
            .geopackage_with_limit(path, &maps, super::transfer_worker::PROCESS_BYTES)
            .map_err(|_| WorkerError::internal("Could not write GeoPackage."))?;
            return Ok(());
        }
        let mut out = BufWriter::new(File::create(path)?);
        match self.format.as_str() {
            "geojson" => self.geojson(&mut out)?,
            "postgis_sql" => sql::write(&self, &mut out)?,
            "dxf" => cad_dxf::write(
                &mut out,
                &self.layer_name,
                &self.features,
                Profile::Connector(&self.geometry_family),
            )?,
            "flatgeobuf" | "geoparquet" => {
                let format = if self.format == "flatgeobuf" {
                    ovg_formats::Format::FlatGeobuf
                } else {
                    ovg_formats::Format::GeoParquet
                };
                let bytes =
                    ovg_formats::write(format, &self.layer_name, &self.table()?, self.crs_code)
                        .map_err(|e| invalid(e.message))?;
                out.write_all(&bytes)?;
            }
            _ => return Err(invalid("Unsupported connector export format.")),
        }
        out.flush()?;
        Ok(())
    }
    fn geometry(&self, feature: &Value) -> Result<Geom, WorkerError> {
        let geom = Geom::deserialize(&feature["geometry"])
            .map_err(|_| invalid("Invalid two-dimensional geometry."))?;
        if geom.family() != self.geometry_family {
            return Err(invalid("Geometry disagrees with layer family."));
        }
        Ok(geom)
    }
    /// Mapped attributes plus the feature ID, so files can be matched back to the layer.
    fn table(&self) -> Result<Vec<ovg_formats::Feature>, WorkerError> {
        if self
            .field_mappings
            .iter()
            .any(|m| m.output_name == "ovg_feature_id")
        {
            return Err(invalid(
                "Output field name ovg_feature_id is reserved for the feature ID.",
            ));
        }
        self.features
            .iter()
            .map(|f| {
                self.geometry(f)?;
                let geometry = ovg_formats::Geometry::from_geojson(&f["geometry"])
                    .ok_or_else(|| invalid("Invalid two-dimensional geometry."))?;
                let mut properties = serde_json::Map::new();
                properties.insert("ovg_feature_id".into(), f["feature_id"].clone());
                for m in &self.field_mappings {
                    let value = f["attributes"].get(&m.field_id).cloned();
                    properties.insert(m.output_name.clone(), value.unwrap_or(Value::Null));
                }
                Ok(ovg_formats::Feature {
                    geometry,
                    properties,
                })
            })
            .collect()
    }
    fn geojson(&self, out: &mut impl Write) -> Result<(), WorkerError> {
        out.write_all(codec::GEOJSON_HEAD.as_bytes())?;
        let mut row = String::new();
        for (i, f) in self.features.iter().enumerate() {
            row.clear();
            if i != 0 {
                row.push_str(", ")
            }
            let id = f["feature_id"]
                .as_str()
                .ok_or_else(|| invalid("Missing feature ID."))?;
            codec::push_mapped_feature(
                &mut row,
                id,
                &self.geometry(f)?,
                &self.field_mappings,
                &f["attributes"],
                true,
            )
            .map_err(|_| invalid("Invalid GeoJSON attribute value."))?;
            out.write_all(row.as_bytes())?;
        }
        out.write_all(codec::GEOJSON_TAIL.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn layer(format: &str, geom: Value) -> Export {
        serde_json::from_value(json!({
            "layer_name":"Đình làng", "format":format, "crs_code":5899,
            "geometry_family": geom["type"], "field_mappings": [
                {"field_id":"name", "source_name":"name", "output_name":"geom", "field_type":"text"}
            ], "features":[{"feature_id":"p1", "geometry":geom, "attributes":{"name":"O'Brien"}}]
        }))
        .unwrap()
    }

    #[test]
    fn dxf_rejects_holes_and_unbounded_coordinates() {
        let outer = json!([[0, 0], [0, 4], [4, 4], [4, 0], [0, 0]]);
        let hole = json!([[1, 1], [2, 1], [2, 2], [1, 1]]);
        let polygon = layer("dxf", json!({"type":"Polygon","coordinates":[outer,hole]}));
        let err = cad_dxf::write(
            &mut Vec::new(),
            &polygon.layer_name,
            &polygon.features,
            Profile::Connector(&polygon.geometry_family),
        )
        .unwrap_err();
        assert_eq!(err.code, Some("CAD_GEOMETRY_UNSUPPORTED"));
        let point = layer("dxf", json!({"type":"Point","coordinates":[1000000001,0]}));
        let err = cad_dxf::write(
            &mut Vec::new(),
            &point.layer_name,
            &point.features,
            Profile::Connector(&point.geometry_family),
        )
        .unwrap_err();
        assert_eq!(err.code, Some("CAD_COORDINATE_LIMIT"));
    }

    #[test]
    fn flatgeobuf_keeps_native_crs_and_mapped_attributes() {
        let polygon = json!({"type":"Polygon","coordinates":[[[0,0],[0,4],[4,4],[0,0]]]});
        let dir = std::env::temp_dir().join(format!("ovg-fgb-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("out.fgb");
        layer("flatgeobuf", polygon.clone()).write(&path).unwrap();
        let back = ovg_formats::read(
            ovg_formats::Format::FlatGeobuf,
            &std::fs::read(&path).unwrap(),
            None,
            ovg_formats::Limits::DESKTOP,
        )
        .unwrap();
        // A mapped field may not replace the injected feature ID.
        let mut clash = layer("flatgeobuf", polygon.clone());
        clash.field_mappings[0].output_name = "ovg_feature_id".into();
        assert!(clash
            .write(&dir.join("clash.fgb"))
            .unwrap_err()
            .message
            .contains("reserved"));
        // GeoParquet is WGS 84 only; the route reprojects or refuses before this point.
        let err = layer("geoparquet", polygon)
            .write(&dir.join("out.parquet"))
            .unwrap_err();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(err.message.contains("WGS84"), "{}", err.message);
        assert_eq!(back.epsg, Some(5899));
        let f = &back.features[0];
        assert_eq!(f.geometry.to_geojson()["type"], "Polygon");
        assert_eq!(f.properties["geom"], "O'Brien");
        assert_eq!(f.properties["ovg_feature_id"], "p1");
    }

    #[test]
    fn sql_preserves_holes_reserved_column_names_and_accented_layer_slug() {
        let geom = json!({"type":"Polygon","coordinates":[[[0,0],[0,4],[4,4],[0,0]],[[1,1],[2,1],[2,2],[1,1]]]});
        let mut bytes = Vec::new();
        sql::write(&layer("postgis_sql", geom), &mut bytes).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"dinh_lang\" (fid BIGSERIAL"));
        assert!(text.contains("\"attr_geom\" TEXT"));
        assert!(text.contains("'O''Brien', ST_GeomFromText('POLYGON((0.0 0.0, 0.0 4.0, 4.0 4.0, 0.0 0.0), (1.0 1.0, 2.0 1.0, 2.0 2.0, 1.0 1.0))', 5899)"));
    }
}
