//! R048 derived and native XY draft export using the reviewed placement.
use super::{native_draft, placement};
use crate::{
    cad_dxf::{self, Profile},
    connectors::transfer_worker::WorkerError,
    transfers::codec::{fingerprint, Geom},
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::{self, Write};
use uuid::Uuid;
const LIMIT: usize = 25 * 1024 * 1024;

#[derive(Deserialize)]
pub(crate) struct Draft {
    document_id: Uuid,
    version: i32,
    document_sha256: String,
    conversion_id: Uuid,
    source_id: Uuid,
    layer_id: Uuid,
    content_revision: String,
    schema_revision: String,
    layer_name: String,
    entity_summary: Value,
    features: Vec<Value>,
    profile: String,
}

struct BoundedOutput {
    bytes: Vec<u8>,
    exceeded: bool,
}
impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > LIMIT.saturating_sub(self.bytes.len()) {
            self.exceeded = true;
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "Derived DXF exceeds 25 MiB",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Draft {
    pub(crate) fn run(&self, original: &[u8]) -> Result<(Value, Vec<u8>), WorkerError> {
        let native = self.profile == "native-xy-dxf-v1";
        if !native && self.profile != "derived-local-dxf-v1" {
            return Err(WorkerError::invalid("Unsupported derived CAD profile"));
        }
        if original.is_empty() || original.len() > LIMIT {
            return Err(WorkerError::coded(
                "CAD_FILE_LIMIT",
                "CAD upload size unsupported",
            ));
        }
        if hex::encode(Sha256::digest(original)) != self.document_sha256 {
            let mut e = WorkerError::coded("STALE_CAD_REVISION", "CAD blob digest changed");
            e.status = axum::http::StatusCode::CONFLICT;
            return Err(e);
        }
        let placement = placement::reviewed(&self.entity_summary, self.document_id, self.version)?;
        if !(1..=10_000).contains(&self.features.len()) {
            return Err(placement::georef(
                "Inverse preview requires 1–10000 features",
            ));
        }
        if !placement.receipt_compatible_profile() {
            return Ok((json!({"requires_format_adapter":true}), Vec::new()));
        }
        let mut local = Vec::with_capacity(self.features.len());
        let mut total = 0;
        for feature in &self.features {
            let raw = &feature["geometry"];
            if !matches!(
                raw["type"].as_str(),
                Some("Point" | "LineString" | "Polygon")
            ) {
                return Err(placement::georef("Unsupported inverse geometry type"));
            }
            let shape: Geom = serde_json::from_value(raw.clone())
                .map_err(|_| WorkerError::coded("INVALID_GEOMETRY", "Invalid inverse geometry"))?;
            placement::validate(&shape)?;
            let count = shape.positions().count();
            total += count;
            if count > 4096 || total > 200_000 {
                return Err(placement::georef("Inverse preview position limit exceeded"));
            }
            let shape = placement::transform(shape, |p| {
                placement.local_point(p).map_err(placement::georef)
            })?;
            let mut f = feature.clone();
            f["geometry"] = serde_json::to_value(&shape)?;
            local.push(f);
        }
        let (payload, changed_handles, loss) = if native {
            let Some((bytes, handles)) = native_draft::rewrite(
                original,
                &self.entity_summary["entity_mapping"],
                &self.features,
                &local,
                &placement,
            )?
            else {
                return Ok((json!({"requires_format_adapter":true}), Vec::new()));
            };
            (
                bytes,
                handles,
                json!({
                    "derived_document":true,"original_document_unchanged":true,"attributes_omitted":true,
                    "native_handles_not_preserved":false,"qualified_entity_properties_preserved":true,
                    "other_native_metadata_not_certified":true,"geometry_only":true,
                    "all_current_source_features_included":true,"survey_grade":false,"requires_acknowledgement":true
                }),
            )
        } else {
            let mut output = BoundedOutput {
                bytes: Vec::new(),
                exceeded: false,
            };
            let result = cad_dxf::write(
                &mut output,
                &self.layer_name,
                &local,
                Profile::Cad(placement::unit(placement.unit())),
            );
            if output.exceeded {
                return Err(WorkerError::invalid("Derived DXF exceeds 25 MiB"));
            }
            result?;
            (
                output.bytes,
                Vec::<String>::new(),
                json!({
                    "derived_document":true,"original_document_unchanged":true,"attributes_omitted":true,
                    "native_handles_not_preserved":true,"native_styles_layers_curves_blocks_text_and_unlinked_entities_not_preserved":true,
                    "all_current_source_features_included":true,"survey_grade":false,"requires_acknowledgement":true
                }),
            )
        };
        let preview = json!({
            "document_id":self.document_id,
            "version":self.version,
            "document_sha256":self.document_sha256,
            "conversion_id":self.conversion_id,
            "source_id":self.source_id,
            "layer_id":self.layer_id,
            "content_revision":self.content_revision,
            "schema_revision":self.schema_revision,
            "format":"dxf",
            "units":placement.unit(),
            "feature_count":self.features.len(),
            "loss_report":loss,
            "published":false,
            "profile":self.profile,
            "changed_handles":changed_handles
        });
        let digest = fingerprint(&json!({
            "profile":self.profile,
            "preview":preview,
            "placement":placement.metadata(self.document_id,self.version),
            "features":self.features,
            "layer_name":self.layer_name,
        }));
        let meta = json!({"ok":true,"preview":preview,"preview_fingerprint":digest,"payload_sha256":hex::encode(Sha256::digest(&payload))});
        Ok((meta, payload))
    }
}
