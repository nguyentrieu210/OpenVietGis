import type {DerivedArtifact, downloadDerivedArtifact, ExportConfirmInput, ImportConfirmInput, ImportDelegationList, ImportInspectionReport, ImportInspectionResponse, TransferJob} from "../../../../../packages/client-sdk/src/transfers";
import {sha256} from "../../../../web-next/src/georeference/georeference-contract.ts";
import type {SpatialLayer} from "../../project-data";

const digest = /^[a-f0-9]{64}$/;
export const transferCrs = [4326, 3857, 4756, 5899] as const;
export const maxUploadBytes = 25 * 1024 * 1024;
export type TransferIntent = {kind:"import"; body:ImportConfirmInput} | {kind:"export"; body:ExportConfirmInput};
type ReceiptPin = {kind:"import" | "export"; op:string; subject:string; fingerprint:string};

/** The two E07 request digests are fixed, flat, ASCII-keyed records. Their
 * wire encoding is defined by transfers/mod.rs and codec::fingerprint. */
export async function reviewedFingerprint(intent:TransferIntent) {
  const codes = (values:string[]) => Array.from(new Set(values)).sort();
  const record = intent.kind === "import" ? {
    approved_conversions:codes(intent.body.approved_conversions), inspection_fingerprint:intent.body.inspection_fingerprint,
    layer_name:intent.body.layer_name, ...(intent.body.scheduled_at ? {scheduled_at:new Date(intent.body.scheduled_at).toISOString().replace(".000Z","Z")} : {}),
    source_name:intent.body.source_name
  } : {approved_disclosures:codes(intent.body.approved_disclosures), preview_fingerprint:intent.body.preview_fingerprint};
  const ascii = JSON.stringify(record).replace(/[\u007f-\uffff]/g,c => "\\u" + c.charCodeAt(0).toString(16).padStart(4,"0"));
  return sha256(new TextEncoder().encode(ascii).buffer);
}

export function validateDelegations(result:ImportDelegationList, job:TransferJob, org:string, pid:string) {
  if (result.execution_supported !== false || result.items.length > 100 ||
    new Set(result.items.map(r => r.grant.grant_id)).size !== result.items.length ||
    !result.items.every(r => {
      const g = r.grant;
      return r.execution_supported === false && g.organization_id === org && g.project_id === pid && g.job_id === job.id &&
        g.operation_id === job.operation_id && g.source_asset_id === job.source_asset_id && g.request_fingerprint === job.request_fingerprint &&
        g.source_sha256 === job.inspection_report?.asset_sha256 && g.inspection_fingerprint === job.inspection_report?.inspection_fingerprint &&
        Date.parse(g.not_before) === Date.parse(job.scheduled_at ?? "");
    })) throw Error("Uỷ quyền sai phạm vi / Staged delegation scope mismatch");
  return result.items;
}

export function exportable(layer:SpatialLayer, org:string, pid:string) {
  return layer.organization_id === org && layer.project_id === pid && layer.source_id === layer.source.id &&
    layer.source.organization_id === org && layer.source.project_id === pid && layer.lifecycle === "active" &&
    layer.source.lifecycle === "active" && layer.source.validation_state === "ready" &&
    layer.capabilities.some(c => c.name === "export" && c.technical_supported && c.available && c.actor_authorized);
}

export async function verifyGeoJsonBytes(artifact:DerivedArtifact, data:Awaited<ReturnType<typeof downloadDerivedArtifact>>) {
  if (data.contentType?.split(";")[0] !== "application/geo+json" || artifact.content_type !== "application/geo+json" ||
    data.bytes.byteLength !== artifact.byte_size || data.sha256 !== artifact.sha256 || await sha256(data.bytes) !== artifact.sha256) {
    throw Error("GeoJSON không khớp biên nhận / GeoJSON receipt mismatch");
  }
  return new Blob([data.bytes],{type:artifact.content_type});
}

export function receiptPin(intent:TransferIntent):ReceiptPin {
  return intent.kind === "import"
    ? {kind:"import", op:intent.body.operation_id, subject:intent.body.source_asset_id, fingerprint:intent.body.inspection_fingerprint}
    : {kind:"export", op:intent.body.operation_id, subject:intent.body.layer_id, fingerprint:intent.body.preview_fingerprint};
}

export function matchesReceipt(job:TransferJob, pin:ReceiptPin, org:string, project:string):boolean {
  if (job.organization_id !== org || job.project_id !== project || job.operation_id !== pin.op || job.kind !== pin.kind) return false;
  if (pin.kind === "import") {
    return job.source_asset_id === pin.subject && job.inspection_report?.inspection_fingerprint === pin.fingerprint &&
      (job.status !== "succeeded" || Boolean(job.target_layer_id && job.target_source_id));
  }
  return job.target_layer_id === pin.subject && job.inspection_report?.preview_fingerprint === pin.fingerprint &&
    (job.status !== "succeeded" || Boolean(job.artifact_id));
}

export function validateInspection(response:ImportInspectionResponse, org:string, project:string, sha:string, size:number) {
  const {asset, inspection} = response;
  if (asset.organization_id !== org || asset.project_id !== project || asset.byte_size !== size ||
      size < 1 || size > maxUploadBytes || !digest.test(sha) || asset.sha256 !== sha || inspection.asset_sha256 !== sha ||
      inspection.detected_format !== asset.detected_format || !digest.test(inspection.inspection_fingerprint)) {
    throw Error("Biên nhận kiểm tra tệp không khớp / Upload inspection mismatch");
  }
  return response;
}

export function canConfirmInspection(i:ImportInspectionReport, approvals:readonly string[]):boolean {
  return i.confirmable && !i.sample_only && !i.requires_crs_resolution && !i.requires_encoding_resolution &&
    !i.requires_member_selection && i.members.some(m => m.eligible && m.name === i.selected_member) &&
    i.resolved_source_crs != null && i.target_crs != null && !i.findings.some(f => f.severity === "error") &&
    i.conversions.every(c => !c.requires_approval || approvals.includes(c.code));
}
