import {acquireFeatureSetLease,releaseFeatureSetLease,getFeatureVersions,getEditingCapabilities} from "../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {getSpatialLayer,type SpatialLayer} from "../../../../../packages/client-sdk/src/spatial";
import {ApiError,type ApiClient} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../../../../packages/client-sdk/src/auth";
import {commitChangeset,listChangesets} from "../../../../../packages/client-sdk/src/platform";
import {sameEditPin,verifyEditReceipt,definitiveFirstRejection,type EditBody} from "../../../../web-next/src/editing/edit-transaction";
import {beginJournal,finishJournal,journalEntries,matchJournalReceipt,type JournalScope} from "../../../../web-next/src/editing/transaction-journal";
import {loadProcessingAccess} from "../processing/processing-access";
import {versionOperations,type EditOperation} from "./edit-set";

export async function reconcileSourceEdits(client:ApiClient,scope:JournalScope,source:string) {
  const entries=journalEntries(localStorage,scope).filter(e=>e.source===source);
  if(!entries.length)return 0;
  const history=await listChangesets(client,scope.org,scope.project,source,{limit:200});
  for(const entry of entries)if(history.items.some(r=>matchJournalReceipt(entry,r)))finishJournal(localStorage,entry);
  return journalEntries(localStorage,scope).filter(e=>e.source===source).length;
}

/** Hold one atomic lease for existing FIDs. Rust only leases existing features.
 * Creates use a new, never journaled FID plus the authoritative source and per-FID preconditions. */
export async function commitEditSet(client:ApiClient,scope:JournalScope,layer:SpatialLayer,ops:EditOperation[],summary:string,current:()=>boolean) {
  const {org,project,account}=scope;
  const source=layer.source_id;
  if(journalEntries(localStorage,scope).some(e=>e.source===source))throw Error("Còn giao dịch cần đối soát.");
  const [access,fresh,cap]=await Promise.all([loadProcessingAccess(client,org,project,account),getSpatialLayer(client,org,project,layer.id),getEditingCapabilities(client,org,project)]);
  if(!current() || !access.canEdit || !access.unrestricted || fresh.organization_id!==org || fresh.project_id!==project ||
    !sameEditPin(fresh,layer) || fresh.source.id!==source || fresh.source.organization_id!==org || fresh.source.project_id!==project ||
    fresh.source.stored_crs?.authority!=="EPSG" || fresh.source.stored_crs.code!==4326)throw Error("Quyền, lớp hoặc phiên bản đã thay đổi.");
  const ids=ops.map(op=>op.feature_id), existing=ops.filter(op=>op.op_type!=="create").map(op=>op.feature_id);
  const limit=Math.min(100,cap.limits?.max_operations_per_commit,cap.limits?.max_feature_versions_per_request);
  if(!cap.lease_token || !cap.feature_revision_preconditions || !Number.isSafeInteger(limit) || !ids.length ||
    ids.length>limit || new Set(ids).size!==ids.length || (existing.length && !(existing.length<=cap.feature_set_lease?.max_features_per_request)))
    throw Error("Tập đối tượng vượt khả năng ghi an toàn của máy chủ.");
  const token=await loadCsrfToken(client);
  const claim={source_id:source,feature_ids:existing,token:crypto.randomUUID()};
  let held=false;
  try {
    if(!current())throw Error("Bản xem trước đã thay đổi.");
    if(existing.length) {
      const result=await acquireFeatureSetLease(client,org,project,token,claim);
      held=true;
      const byId=new Map(result.items.map(r=>[r.feature_id,r]));
      if(result.items.length!==existing.length || existing.some(id=>{
        const r=byId.get(id);
        return !r || r.source_id!==source || r.actor_id!==account || !(Date.parse(r.expires_at)>Date.now());
      }))throw Error("Khóa không khớp tập đối tượng.");
    }
    const versions=await getFeatureVersions(client,org,project,source,token,ids);
    const operations=versionOperations(layer,ops,versions);
    if(!current() || journalEntries(localStorage,scope).some(e=>e.source===source))throw Error("Bản xem trước đã đổi hoặc còn giao dịch cần đối soát.");
    const body:EditBody={operation_id:crypto.randomUUID(),base_content_revision:layer.source.content_revision,
      base_schema_revision:layer.source.schema_revision,summary,operations,...(held && {lease_token:claim.token})};
    const intent={...scope,source,base:body.base_content_revision,operation:body.operation_id,count:ops.length,saved:Date.now()};
    beginJournal(localStorage,intent);
    try {
      const receipt=verifyEditReceipt(await commitChangeset(client,org,project,source,body,token),source,body);
      if(!matchJournalReceipt(intent,receipt))throw Error("Biên nhận không khớp tài khoản.");
      finishJournal(localStorage,intent);
      return receipt;
    }catch(e){
      if(e instanceof ApiError && definitiveFirstRejection(e.status,false))finishJournal(localStorage,intent);
      throw e;
    }
  }finally{
    // A failed release expires on the server. Preserve the recorded commit outcome.
    if(held)await releaseFeatureSetLease(client,org,project,token,claim).catch(()=>undefined);
  }
}
