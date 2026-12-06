import {useState} from "react";
import {ApiError,loadCsrfToken,projectApiPath,type ApiClient,type SpatialLayer} from "@openvietgis/client-sdk";
import {expressionProblem} from "./data-rules";

type Result={scanned:number;changed:number;failed:number;errors:{feature_id:string;message:string}[];preview:{feature_id:string;old:unknown;new:unknown}[]};
const show=(v:unknown)=>v===null||v===undefined?"NULL":String(v);

/** SPEC 092 field calculation run by the server: every feature of the layer (or the given IDs),
 * geometry variables from PostGIS, written as changesets in one transaction after a preview. */
export function ServerFieldCalculator({client,org,pid,layer,featureIds,done}:{client:ApiClient;org:string;pid:string;layer:SpatialLayer;featureIds?:string[];done:(changed:number)=>void}){
 const fields=layer.source.schema.fields;
 const [field,setField]=useState(""),[expression,setExpression]=useState(""),[busy,setBusy]=useState(false),[error,setError]=useState("");
 const [result,setResult]=useState<{pin:string;value:Result}|null>(null),[operation,setOperation]=useState(()=>crypto.randomUUID());
 const pin=JSON.stringify([layer.source.content_revision,layer.source.schema_revision,field,expression,featureIds??null]);
 const problem=expression?expressionProblem(expression,fields.map(f=>f.field_id)):"";
 async function run(dryRun:boolean){
  setBusy(true);setError("");
  try{
   await loadCsrfToken(client);
   const value=await client.request<Result>(projectApiPath(org,pid)+"/sources/"+encodeURIComponent(layer.source_id)+"/field-calculation",{method:"POST",body:JSON.stringify({operation_id:operation,base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,field,expression,...(featureIds?{feature_ids:featureIds}:{}),dry_run:dryRun})});
   if(dryRun)setResult({pin,value});
   else{setResult(null);setOperation(crypto.randomUUID());done(value.changed)}
  }catch(e){
   if(e instanceof ApiError){const p=await e.readPayload();setError(p.message||p.detail||"API "+e.status)}
   else setError(e instanceof Error?e.message:String(e));
  }finally{setBusy(false)}
 }
 const previewed=result?.pin===pin?result.value:null;
 return <details className="ovg-server-calc"><summary>Tính trên máy chủ (tới 20.000 đối tượng, có $area, $length…)</summary>
  <label>Trường nhận kết quả<select value={field} onChange={e=>setField(e.target.value)}><option value="">Chọn trường</option>{fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name} · {f.type}</option>)}</select></label>
  <label>Biểu thức<input value={expression} maxLength={500} placeholder="round($area, 2)" aria-invalid={!!problem} onChange={e=>setExpression(e.target.value)}/></label>
  {problem&&<small role="alert">{problem}</small>}
  <small>{featureIds?featureIds.length.toLocaleString("vi-VN")+" đối tượng theo điều kiện đang chọn.":"Toàn bộ đối tượng của lớp trên máy chủ, kể cả phần chưa tải."} $area/$length/$perimeter: m² hoặc m trên ellipsoid với EPSG:4326, đơn vị CRS với lớp khác; $area_ellipsoid luôn trên ellipsoid. Hàm chuỗi, số, ngày, CASE, if, coalesce như biểu thức nhãn.</small>
  <button type="button" disabled={busy||!field||!expression||!!problem} onClick={()=>void run(true)}>Xem trước</button>
  {previewed&&<><p role="status">Quét {previewed.scanned.toLocaleString("vi-VN")} · thay đổi {previewed.changed.toLocaleString("vi-VN")} · lỗi {previewed.failed}</p>
   {!!previewed.errors.length&&<ul>{previewed.errors.slice(0,5).map(x=><li key={x.feature_id}>{x.feature_id}: {x.message}</li>)}</ul>}
   {!!previewed.preview.length&&<table><thead><tr><th>FID</th><th>Cũ</th><th>Mới</th></tr></thead><tbody>{previewed.preview.slice(0,5).map(r=><tr key={r.feature_id}><td>{r.feature_id}</td><td>{show(r.old)}</td><td>{show(r.new)}</td></tr>)}</tbody></table>}
   <button type="button" className="primary" disabled={busy||!previewed.changed||previewed.failed>0} onClick={()=>void run(false)}>Ghi {previewed.changed.toLocaleString("vi-VN")} thay đổi</button></>}
  {error&&<p role="alert">{error}</p>}
 </details>;
}
