import {useLayoutEffect,useRef,useState} from "react";
import {executeLayerQuery} from "../../../../../packages/client-sdk/src/platform";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken,type SpatialLayer} from "../../project-data";
import {loadProcessingAccess} from "../processing/processing-access";
import {queryRelation,auditRelation,queryableRelationLayer,readRelationSpec,type RelatedRecord,type RelationAudit} from "../../../../web-next/src/attributes/relation-inspector";
import {relationRules,type ProjectRelation} from "../../../../web-next/src/attributes/relation-values";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {useGis,errorText} from "./context";

export function RelatedFeatures({row}:{row:StudioRow}){
  const {client,project,accountId,layers,access,editDraft,editBusy,pick}=useGis();
  const [targetId,setTargetId]=useState(""),[local,setLocal]=useState(""),[remote,setRemote]=useState("");
  const [cardinality,setCardinality]=useState<"one"|"many">("many");
  const [result,setResult]=useState<RelatedRecord[]>([]),[report,setReport]=useState<RelationAudit|null>(null);
  const [message,setMessage]=useState(""),[busy,setBusy]=useState(false);
  const [shared,setShared]=useState<ProjectRelation[]>([]),[manage,setManage]=useState(false);
  const [confirm,setConfirm]=useState<{remove?:string}|null>(null);
  const source=row.layer,target=layers.find(l=>l.id===targetId && queryableRelationLayer(l)),fields=source.source.schema.fields;
  const field=fields.find(f=>f.field_id===local);
  const matching=target?.source.schema.fields.filter(f=>f.type===field?.type)??[];
  const creatable=!!target && matching.some(f=>f.field_id===remote) && !(target.source_id===source.source_id && remote===local);
  const key=JSON.stringify([accountId,project.organization_id,project.id,row.key,source.id,source.source.content_revision,source.source.schema_revision,local,targetId,remote,
    target?.source_id,target?.source.content_revision,target?.source.schema_revision,cardinality,access.full,access.write,editBusy,!!editDraft]);
  const live=useRef<string|null>(null),flight=useRef(0);
  useLayoutEffect(()=>{live.current=key;setResult([]);setReport(null);setMessage("");setBusy(false);setManage(false);setShared([]);setConfirm(null);
    return ()=>{live.current=null;flight.current++;};},[key]);
  const relationPath=projectApiPath(project.organization_id,project.id)+"/editing/relations";
  const readRules=async()=>relationRules(await client.request(relationPath,{cache:"no-store"}),project.organization_id,project.id,source.source_id);
  async function sharedRules(write:boolean) {
    if(!access.full || busy || (write && (!manage || !confirm || !access.write || editBusy || editDraft || project.status!=="active")))return;
    const epoch=++flight.current,current=()=>live.current===key && flight.current===epoch;
    setBusy(true);setMessage("");
    try{
      const [rights,previous]=await Promise.all([loadProcessingAccess(client,project.organization_id,project.id,accountId),readRules()]);
      if(!current())return;
      if(!rights.canRead || !rights.unrestricted)throw Error("Quyền đọc quan hệ đã đổi.");
      setManage(rights.canManage);setShared(previous);
      if(!write || !confirm)return;
      if(!rights.canManage)throw Error("Cần quyền quản lý dự án.");
      const remove=confirm.remove,match=(r:ProjectRelation)=>r.local_field===local && r.target_source_id===target?.source_id && r.target_field===remote && r.cardinality===cardinality;
      if(remove ? previous.some(r=>r.id===remove) : !previous.some(match)){
        if(!remove && !creatable)throw Error("Chọn hai trường khác nhau và cùng kiểu trước khi tạo ràng buộc.");
        const csrf=await loadCsrfToken(client);
        if(!current())return;
        await client.request(remove?relationPath+"/"+encodeURIComponent(remove)+"/delete":relationPath,{method:"POST",headers:{"x-openvietgis-csrf":csrf},
          body:JSON.stringify(remove?{}:{source_id:source.source_id,local_field:local,target_source_id:target!.source_id,target_field:remote,
            cardinality,source_schema_revision:source.source.schema_revision,target_schema_revision:target!.source.schema_revision})});
      }
      const after=await readRules();
      if(!current())return;
      if(remove ? after.some(r=>r.id===remove) : !after.some(match))throw Error("Chưa xác nhận được ràng buộc trên máy chủ.");
      setShared(after);setConfirm(null);setMessage("Đã xác nhận ràng buộc cấp dự án.");
    }catch(e){if(current()){setConfirm(null);setManage(false);setMessage(errorText(e));}}
    finally{if(current())setBusy(false);}
  }
  async function run(audit:boolean){
    if(busy || !target || !access.full || !matching.some(f=>f.field_id===remote))return;
    const spec=readRelationSpec({target:target.id,localField:local,targetField:remote,cardinality});
    if(!spec)return;
    const epoch=++flight.current;
    const current=()=>key===live.current && epoch===flight.current;
    setBusy(true);setResult([]);setReport(null);setMessage("");
    try{
      const token=await loadCsrfToken(client);
      const execute=(layer:SpatialLayer,input:Record<string,unknown>)=>{
        if(!current())throw Error("Phạm vi quan hệ đã đổi.");
        return executeLayerQuery(client,project.organization_id,project.id,layer.id,input,token);
      };
      if(audit){
        const summary=await auditRelation(source,target,spec,execute,current,()=>{});
        if(current())setReport(summary);
      }else{
        const rows=await queryRelation(row,target,spec,body=>execute(target,body),current);
        if(current()){setResult(rows);setMessage(rows.length+" đối tượng khớp.");}
      }
    }catch(e){if(current())setMessage(errorText(e));}finally{if(current())setBusy(false);}
  }
  return <details><summary>Tra cứu và kiểm tra quan hệ thuộc tính</summary><fieldset disabled={busy}>
    <label>Trường liên kết<select value={local} onChange={e=>{setLocal(e.target.value);setRemote("");}}><option value="">—</option>{fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
    <label>Lớp liên kết<select value={targetId} onChange={e=>{setTargetId(e.target.value);setRemote("");}}><option value="">—</option>{layers.filter(queryableRelationLayer).map(l=><option key={l.id} value={l.id}>{l.name}</option>)}</select></label>
    <label>Trường khóa đích<select value={remote} onChange={e=>setRemote(e.target.value)}><option value="">—</option>{matching.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
    <label>Quan hệ<select value={cardinality} onChange={e=>setCardinality(e.target.value==="one"?"one":"many")}><option value="many">Một–nhiều</option><option value="one">Nhiều–một</option></select></label>
    <button disabled={!remote} onClick={()=>void run(false)}>Tra FID liên kết</button><button disabled={!remote || !queryableRelationLayer(source)} onClick={()=>void run(true)}>Kiểm tra khóa toàn nguồn</button>
    </fieldset><details><summary>Ràng buộc ghi cấp dự án</summary>
      <button disabled={busy} onClick={()=>void sharedRules(false)}>Đọc lại ràng buộc và quyền quản lý</button>
      {shared.map(r=><p key={r.id}>{r.local_field} → {layers.find(l=>l.source_id===r.target_source_id)?.name??r.target_source_id} · {r.target_field}
        {manage && <button disabled={busy || editBusy || !!editDraft} onClick={()=>setConfirm({remove:r.id})}>Xóa ràng buộc {r.local_field}</button>}</p>)}
      {manage && <button disabled={busy || !creatable || editBusy || !!editDraft} onClick={()=>setConfirm({})}>Tạo ràng buộc cho hai trường đã chọn</button>}
      {confirm && <p>Áp dụng thay đổi ràng buộc cho toàn dự án?
        <button disabled={busy} onClick={()=>void sharedRules(true)}>Xác nhận {confirm.remove?"xóa":"tạo"} ràng buộc</button>
        <button disabled={busy} onClick={()=>setConfirm(null)}>Giữ nguyên</button></p>}
    </details>{message && <p role="status">{message}</p>}
    {report && <p>Khớp {report.matched} · Thiếu {report.missing} · Không duy nhất {report.ambiguous} · Nhóm khóa đích trùng {report.duplicateTargetKeys}</p>}
    {target && result.map(r=><button key={r.feature_id} disabled={!!editDraft || editBusy} onClick={()=>pick(target.id,r.feature_id)}>{target.name} · {r.feature_id}</button>)}
    </details>;
}
