import type {OfflinePackage, SpatialLayer} from "@openvietgis/client-sdk";
import type {FormValues} from "../../../attributes/attribute-form-layout";
import {verifyRecord, type PackageRecord} from "./offline-store";

export async function continueOfflineForm(records: PackageRecord[], server: OfflinePackage[] | undefined,
  layer: SpatialLayer, featureId: string, fields: FormValues) {
  const matches: PackageRecord[] = [];
  for (const record of records) {
    if (record.locked || Date.parse(record.expiresAt)<=Date.now()) continue;
    if (server && !server.some(p=>p.id===record.id && !p.revoked_at && p.sha256===record.gpkgSha &&
      p.layer_pins.some(pin=>pin.snapshot_sha256===record.snapshotSha))) continue;
    const snapshot=await verifyRecord(record);
    if (snapshot.layer_id!==layer.id || snapshot.source_id!==layer.source_id ||
        snapshot.content_revision!==layer.source.content_revision || snapshot.schema_revision!==layer.source.schema_revision ||
        !snapshot.features.some(f=>f.feature_id===featureId)) continue;
    if (snapshot.fields.length!==Object.keys(fields).length || !snapshot.fields.every(f=>Object.hasOwn(fields,f.field_id))) continue;
    matches.push(record);
  }
  if (!matches.length) throw new Error("Cần tải gói ngoại tuyến có đối tượng này ở đúng phiên bản lớp trước khi chuyển chế độ.");
  if (matches.some(r=>r.drafts.some(d=>d.feature_id===featureId) || r.workingForms?.some(f=>f.featureId===featureId)))
    throw new Error("Trên thiết bị đã có bản sửa cho đối tượng này. Mở gói để đối chiếu trước khi sửa tiếp.");
  const record=matches.filter(r=>!r.batch?.attempted).sort((a,b)=>Date.parse(b.expiresAt)-Date.parse(a.expiresAt)||a.id.localeCompare(b.id))[0];
  if (!record) throw new Error("Gói đã gửi để đồng bộ. Hãy tải một gói mới.");
  const values=Object.fromEntries(Object.entries(fields).map(([id,f])=>[id,f.raw]));
  const nulls=Object.fromEntries(Object.entries(fields).map(([id,f])=>[id,f.nil]));
  return {...record, workingForms:[...(record.workingForms??[]),{featureId,values,nulls,x:"",y:""}],
    resume:{featureId,savedAt:Date.now()}};
}
