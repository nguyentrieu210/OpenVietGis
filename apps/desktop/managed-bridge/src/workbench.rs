//! Shared native/renderer wire contract for the local Workbench checkpoint.
//! Raw input is intentionally not parsed until explicit submission. A partial
//! number or invalid JSON is recoverable data, not a valid server mutation.
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_REVISION: u64 = (1u64 << 53) - 1;
pub const MAX_STATE: usize = 48 * 1024;
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub longitude: f64,
    pub latitude: f64,
    pub zoom: f64,
    pub bearing: f64,
    pub pitch: f64,
}
impl Viewport {
    pub fn valid(&self) -> bool {
        (-180.0..=180.0).contains(&self.longitude)
            && (-85.051129..=85.051129).contains(&self.latitude)
            && (0.0..=24.0).contains(&self.zoom)
            && (-180.0..=180.0).contains(&self.bearing)
            && (0.0..=85.0).contains(&self.pitch)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RawForm {
    pub operation: Uuid,
    pub attributes: String,
    pub longitude: String,
    pub latitude: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceState {
    pub version: u8,
    pub layer: Uuid,
    pub source: Uuid,
    pub selected_feature: Option<String>,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub viewport: Viewport,
    pub form: Option<RawForm>,
}
impl WorkspaceState {
    pub fn valid(&self) -> bool {
        self.version == 1
            && !self.layer.is_nil()
            && !self.source.is_nil()
            && self
                .selected_feature
                .as_deref()
                .is_none_or(super::valid_feature_id)
            && super::revision(&self.base_content_revision)
            && super::revision(&self.base_schema_revision)
            && self.viewport.valid()
            && self.form.as_ref().is_none_or(|form| {
                self.selected_feature.is_some()
                    && !form.operation.is_nil()
                    && form.attributes.len() <= 24 * 1024
                    && form.longitude.len() <= 128
                    && form.latitude.len() <= 128
            })
            && serde_json::to_vec(self).is_ok_and(|bytes| bytes.len() <= MAX_STATE)
    }
}
/// A separate, bounded checkpoint for one historical replacement editor.
/// Confirmation is intentionally NOT persisted. Raw JSON may be incomplete.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecoveryDraft {
    pub version: u8,
    pub old_id: String,
    pub operation: Uuid,
    pub layer: Uuid,
    pub source: Uuid,
    pub base_content_revision: String,
    pub base_schema_revision: String,
    pub raw_edits: String,
}
impl RecoveryDraft {
    pub fn valid(&self) -> bool {
        self.version == 1
            && super::historical_operation(&self.old_id)
            && !self.operation.is_nil()
            && !self.layer.is_nil()
            && !self.source.is_nil()
            && super::revision(&self.base_content_revision)
            && super::revision(&self.base_schema_revision)
            && self.raw_edits.len() <= 32 * 1024
            && serde_json::to_vec(self).is_ok_and(|b| b.len() <= MAX_STATE)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_input_roundtrip_and_bounds() {
        let mut state = WorkspaceState {
            version: 1,
            layer: Uuid::from_u128(1),
            source: Uuid::from_u128(3),
            selected_feature: Some("f1".into()),
            base_content_revision: "a".repeat(64),
            base_schema_revision: "b".repeat(64),
            viewport: Viewport {
                longitude: 106.65,
                latitude: 10.75,
                zoom: 12.0,
                bearing: 8.0,
                pitch: 0.0,
            },
            form: Some(RawForm {
                operation: Uuid::from_u128(2),
                attributes: "{\"name\":".into(),
                longitude: "-".into(),
                latitude: "10.".into(),
            }),
        };
        assert!(state.valid());
        assert_eq!(
            serde_json::from_slice::<WorkspaceState>(&serde_json::to_vec(&state).unwrap()).unwrap(),
            state
        );
        state.viewport.latitude = 90.0;
        assert!(!state.valid());
        state.viewport.latitude = 10.75;
        state.selected_feature = None;
        assert!(!state.valid());
        state.selected_feature = Some("f1".into());
        state.form.as_mut().unwrap().attributes = "a".repeat(24 * 1024 + 1);
        assert!(!state.valid());
    }
}
