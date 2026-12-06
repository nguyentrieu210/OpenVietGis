import {useEffect,useState} from "react";
import {ApiError,loadCsrfToken,projectApiPath,type ApiClient,type SpatialLayer} from "@openvietgis/client-sdk";
import {expressionProblem,TOPOLOGY_KINDS,type AttributeRule,type RuleDomain,type RulesDocument,type RuleViolation,type Scalar,type SourceRules,type TopologyReport,type TopologyRule} from "./data-rules";
import {commitVerifiedEdit} from "../platform/web";
import {serverReasons} from "../api-error-message";

const rulesPath=(org:string,pid:string)=>projectApiPath(org,pid)+"/editing/data-rules";
type Loaded={key:string;revision:number;document:RulesDocument|null;error:string};

/** SPEC 092 project data rules; `reload` bumps refetch after a save. */
export function useDataRules(client:ApiClient,org:string,pid:string,enabled:boolean,reload=0):Loaded{
 const key=JSON.stringify([org,pid,enabled,reload]);
 const [state,setState]=useState<Loaded|null>(null);
 useEffect(()=>{
  if(!enabled)return;
  let live=true;
  client.request<{revision:number;document:RulesDocument}>(rulesPath(org,pid)).then(r=>{if(live)setState({key,revision:r.revision,document:r.document,error:""})}).catch(e=>{if(live)setState({key,revision:0,document:null,error:e instanceof Error?e.message:String(e)})});
  return()=>{live=false};
 },[client,key,org,pid,enabled]);
 return enabled&&state?.key===key?state:{key,revision:0,document:null,error:""};
}

async function serverMessage(e:unknown){
 if(e instanceof ApiError){const p=await e.readPayload();return p.message||p.detail||p.validationMessages.join("; ")||"API "+e.status}
 return e instanceof Error?e.message:String(e);
}
/** Typed JSON value for a domain or subtype code typed as text. */
function typed(fieldType:string,raw:string):Scalar{const s=raw.trim();return fieldType==="integer"?Number(s):s}
const lines=(text:string)=>text.split("\n").map(l=>l.trim()).filter(Boolean).map(l=>{const [code,...label]=l.split("|");return {code:code!.trim(),label:label.join("|").trim()}});

export function DataRulesPanel({client,org,pid,layer,layers,canManage,canEdit,changed}:{client:ApiClient;org:string;pid:string;layer:SpatialLayer;layers:SpatialLayer[];canManage:boolean;canEdit:boolean;changed:()=>void}){
 const [reload,setReload]=useState(0),loaded=useDataRules(client,org,pid,true,reload);
 const [draft,setDraft]=useState<RulesDocument|null>(null),[notice,setNotice]=useState(""),[busy,setBusy]=useState(false);
 const [violations,setViolations]=useState<{items:RuleViolation[];scanned:number;truncated:boolean}|null>(null);
 const doc=draft??loaded.document??{},fields=layer.source.schema.fields,src=layer.source_id,section:SourceRules=doc.sources?.[src]??{};
 const domains=doc.domains??[];
 const setSection=(next:SourceRules)=>{setDraft({...doc,sources:{...doc.sources,[src]:next}});setNotice("")};
 const [domain,setDomain]=useState({id:"",name:"",field_type:"text",kind:"coded" as RuleDomain["kind"],codes:"",min:"",max:""});
 const [rule,setRule]=useState({id:"",name:"",kind:"constraint" as AttributeRule["kind"],field:"",expression:"",message:""});
 const [json,setJson]=useState<string|null>(null);
 const [topoRule,setTopoRule]=useState({id:"",kind:"must_not_overlap",reference:"",at_commit:true});
 const [topology,setTopology]=useState<{pin:string;report:TopologyReport}|null>(null);
 const needsReference=topoRule.kind==="must_not_have_gaps"||topoRule.kind==="must_be_covered_by",family=layer.source.schema.geometry_family;
 const kinds=TOPOLOGY_KINDS.filter(k=>(k.families as readonly string[]).includes(family??""));
 function addTopology(){
  if(!topoRule.id.trim()||needsReference&&!topoRule.reference){setNotice("Nhập mã quy tắc topology và chọn lớp tham chiếu nếu cần.");return}
  const next:TopologyRule={id:topoRule.id.trim(),kind:topoRule.kind,...(needsReference?{reference_source_id:topoRule.reference}:{}),at_commit:topoRule.kind!=="must_not_have_gaps"&&topoRule.at_commit};
  setSection({...section,topology_rules:[...(section.topology_rules??[]).filter(r=>r.id!==next.id),next]});
 }
 async function checkTopology(){
  setBusy(true);setNotice("");
  try{setTopology({pin:layer.source.content_revision,report:await client.request<TopologyReport>(projectApiPath(org,pid)+"/sources/"+encodeURIComponent(src)+"/topology-errors")})}
  catch(e){setNotice(await serverMessage(e))}finally{setBusy(false)}
 }
 const report=topology?.pin===layer.source.content_revision?topology.report:null;
 // One fix per feature: proposals are computed from the current geometry, so the second fix of a feature waits for a new check.
 const fixes=[...new Map((report?.items??[]).filter(i=>i.fix).map(i=>[i.fix!.feature_id,i.fix!] as const)).values()];
 async function applyFixes(){
  setBusy(true);setNotice("");
  try{
   const csrf=await loadCsrfToken(client);
   await commitVerifiedEdit(client,org,pid,src,{operation_id:crypto.randomUUID(),base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,summary:"Sửa topology tự động ("+fixes.length+" đối tượng)",operations:fixes.map(x=>({op_type:"update" as const,feature_id:x.feature_id,geometry:x.geometry}))},csrf);
   setTopology(null);setNotice("Đã áp dụng "+fixes.length+" sửa topology. Kiểm tra lại để xem lỗi còn lại.");changed();
  }catch(e){setNotice(e instanceof ApiError?serverReasons.get(e)??await serverMessage(e):await serverMessage(e))}finally{setBusy(false)}
 }
 const ids=fields.map(f=>f.field_id),ruleError=rule.expression?expressionProblem(rule.expression,ids):"";
 function addDomain(){
  if(!domain.id.trim()||!domain.name.trim()){setNotice("Nhập mã và tên miền.");return}
  const next:RuleDomain={id:domain.id.trim(),name:domain.name.trim(),field_type:domain.field_type,kind:domain.kind};
  if(domain.kind==="coded")next.codes=lines(domain.codes).map(c=>({code:typed(domain.field_type,c.code),...(c.label?{label:c.label}:{})}));
  else{if(domain.min.trim())next.min=typed(domain.field_type,domain.min);if(domain.max.trim())next.max=typed(domain.field_type,domain.max)}
  setDraft({...doc,domains:[...domains.filter(d=>d.id!==next.id),next]});setNotice("Đã thêm miền vào bản nháp; bấm Lưu quy tắc để áp dụng.");
 }
 function addRule(){
  if(!rule.id.trim()||!rule.name.trim()||!rule.expression.trim()||ruleError||rule.kind==="calculation"&&!rule.field){setNotice(ruleError||"Nhập mã, tên, biểu thức (và trường cho quy tắc tính).");return}
  const next:AttributeRule={id:rule.id.trim(),name:rule.name.trim(),kind:rule.kind,expression:rule.expression.trim(),...(rule.kind==="calculation"?{field:rule.field}:{}),...(rule.message.trim()?{message:rule.message.trim()}:{})};
  setSection({...section,attribute_rules:[...(section.attribute_rules??[]).filter(r=>r.id!==next.id),next]});
 }
 function subtypeCodes(text:string){
  const field=fields.find(f=>f.field_id===section.subtype?.field);if(!field||!section.subtype)return;
  const old=section.subtype.values;
  setSection({...section,subtype:{field:field.field_id,values:lines(text).map(c=>{const code=typed(field.type,c.code),prev=old.find(v=>String(v.code)===String(code));return {...prev,code,...(c.label?{label:c.label}:{})}})}});
 }
 async function save(){
  setBusy(true);setNotice("");
  try{
   await loadCsrfToken(client);
   const r=await client.request<{revision:number}>(rulesPath(org,pid),{method:"PUT",body:JSON.stringify({base_revision:loaded.revision,document:doc})});
   setDraft(null);setReload(x=>x+1);setNotice("Đã lưu quy tắc dữ liệu (phiên bản "+r.revision+"). Máy chủ áp dụng cho mọi lần lưu tiếp theo.");
  }catch(e){setNotice(await serverMessage(e))}finally{setBusy(false)}
 }
 async function audit(){
  setBusy(true);setNotice("");
  try{setViolations(await client.request<{items:RuleViolation[];scanned:number;truncated:boolean}>(projectApiPath(org,pid)+"/sources/"+encodeURIComponent(src)+"/rule-violations"))}
  catch(e){setNotice(await serverMessage(e))}finally{setBusy(false)}
 }
 const domainSelect=(fieldType:string,value:string|undefined,change:(id:string)=>void,label:string)=><select aria-label={label} value={value??""} onChange={e=>change(e.target.value)}><option value="">(không)</option>{domains.filter(d=>d.field_type===fieldType).map(d=><option key={d.id} value={d.id}>{d.name}</option>)}</select>;
 if(loaded.error)return <p className="lp-hint">Không tải được quy tắc dữ liệu: {loaded.error}</p>;
 return <details className="ovg-form-designer ovg-data-rules"><summary>Quy tắc dữ liệu (máy chủ kiểm tra khi lưu){draft?" · có thay đổi chưa lưu":""}</summary>
  <p>Miền giá trị, phân loại (subtype) và quy tắc thuộc tính áp dụng cho mọi người sửa dữ liệu lớp này. Changeset vi phạm bị từ chối và giữ nguyên bản nháp.</p>
  <fieldset disabled={!canManage||busy}><legend>Miền giá trị của dự án</legend>
   {domains.map(d=><div key={d.id}><span>{d.name} · {d.id} · {d.field_type} · {d.kind==="coded"?(d.codes??[]).map(c=>c.code).join(", "):(d.min??"…")+" – "+(d.max??"…")}</span> <button type="button" onClick={()=>{setDraft({...doc,domains:domains.filter(x=>x.id!==d.id)});setNotice("")}}>Bỏ</button></div>)}
   <label>Mã miền<input value={domain.id} maxLength={64} placeholder="loai_dat" onChange={e=>setDomain({...domain,id:e.target.value})}/></label>
   <label>Tên miền<input value={domain.name} maxLength={120} placeholder="Loại đất" onChange={e=>setDomain({...domain,name:e.target.value})}/></label>
   <label>Kiểu<select value={domain.field_type} onChange={e=>setDomain({...domain,field_type:e.target.value})}>{["text","integer","decimal","timestamp"].map(t=><option key={t}>{t}</option>)}</select></label>
   <label>Dạng<select value={domain.kind} onChange={e=>setDomain({...domain,kind:e.target.value as RuleDomain["kind"]})}><option value="coded">Danh sách mã</option><option value="range">Khoảng giá trị</option></select></label>
   {domain.kind==="coded"?<label>Mã|Nhãn, mỗi dòng một mã<textarea rows={4} value={domain.codes} placeholder={"ONT|Đất ở tại nông thôn\nODT|Đất ở tại đô thị\nLUC|Đất chuyên trồng lúa"} onChange={e=>setDomain({...domain,codes:e.target.value})}/></label>
    :<><label>Nhỏ nhất<input value={domain.min} onChange={e=>setDomain({...domain,min:e.target.value})}/></label><label>Lớn nhất<input value={domain.max} onChange={e=>setDomain({...domain,max:e.target.value})}/></label></>}
   <button type="button" onClick={addDomain}>Thêm / thay miền</button>
  </fieldset>
  <fieldset disabled={!canManage||busy}><legend>Gán miền cho trường · {layer.name}</legend>
   {fields.filter(f=>f.type!=="boolean").map(f=><label key={f.field_id}>{f.name} · {f.type}{domainSelect(f.type,section.field_domains?.[f.field_id],id=>{const next={...section.field_domains};if(id)next[f.field_id]=id;else delete next[f.field_id];setSection({...section,field_domains:next})},"Miền của "+f.name)}</label>)}
  </fieldset>
  <fieldset disabled={!canManage||busy}><legend>Phân loại (subtype)</legend>
   <label>Trường phân loại<select value={section.subtype?.field??""} onChange={e=>{const field=e.target.value;const {subtype:_old,...rest}=section;setSection(field?{...rest,subtype:{field,values:section.subtype?.values??[]}}:rest)}}><option value="">(không)</option>{fields.filter(f=>f.type==="text"||f.type==="integer").map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>
   {section.subtype&&<label>Mã|Nhãn, mỗi dòng một loại<textarea rows={3} defaultValue={section.subtype.values.map(v=>String(v.code)+(v.label?"|"+v.label:"")).join("\n")} key={section.subtype.field} onBlur={e=>subtypeCodes(e.target.value)}/></label>}
   <small>Giá trị mặc định và miền riêng của từng loại: sửa trong mục JSON nâng cao bên dưới (defaults, domains).</small>
  </fieldset>
  <fieldset disabled={!canManage||busy}><legend>Quy tắc thuộc tính</legend>
   {(section.attribute_rules??[]).map(r=><div key={r.id}><span>{r.kind==="calculation"?"Tính "+r.field+" = ":"Ràng buộc: "}<code>{r.expression}</code> · {r.name}</span> <button type="button" onClick={()=>setSection({...section,attribute_rules:(section.attribute_rules??[]).filter(x=>x.id!==r.id)})}>Bỏ</button></div>)}
   <label>Loại<select value={rule.kind} onChange={e=>setRule({...rule,kind:e.target.value as AttributeRule["kind"]})}><option value="constraint">Ràng buộc (phải đúng)</option><option value="calculation">Tính toán khi lưu</option></select></label>
   <label>Mã quy tắc<input value={rule.id} maxLength={64} placeholder="dien_tich_tinh" onChange={e=>setRule({...rule,id:e.target.value})}/></label>
   <label>Tên<input value={rule.name} maxLength={120} onChange={e=>setRule({...rule,name:e.target.value})}/></label>
   {rule.kind==="calculation"&&<label>Trường nhận kết quả<select value={rule.field} onChange={e=>setRule({...rule,field:e.target.value})}><option value="">Chọn trường</option>{fields.map(f=><option key={f.field_id} value={f.field_id}>{f.name}</option>)}</select></label>}
   <label>Biểu thức<input value={rule.expression} maxLength={500} placeholder={rule.kind==="calculation"?"round($area, 2)":"\"dien_tich\" >= 30"} aria-invalid={!!ruleError} onChange={e=>setRule({...rule,expression:e.target.value})}/></label>
   {ruleError&&<small role="alert">{ruleError}</small>}
   {rule.kind==="constraint"&&<label>Thông báo khi vi phạm<input value={rule.message} maxLength={300} onChange={e=>setRule({...rule,message:e.target.value})}/></label>}
   <small>$area, $length, $perimeter (m/m² trên ellipsoid với EPSG:4326, đơn vị CRS với lớp khác), $x, $y, $centroid_x, $centroid_y, $area_ellipsoid… do máy chủ tính bằng PostGIS.</small>
   <button type="button" onClick={addRule}>Thêm / thay quy tắc</button>
  </fieldset>
  <fieldset disabled={!canManage||busy}><legend>Quy tắc topology</legend>
   {(section.topology_rules??[]).map(r=><div key={r.id}><span>{TOPOLOGY_KINDS.find(k=>k.kind===r.kind)?.label??r.kind}{r.reference_source_id?" · "+(layers.find(l=>l.source_id===r.reference_source_id)?.name??r.reference_source_id):""}{r.at_commit?" · kiểm tra khi lưu":" · theo yêu cầu"} ({r.id})</span> <button type="button" onClick={()=>setSection({...section,topology_rules:(section.topology_rules??[]).filter(x=>x.id!==r.id)})}>Bỏ</button></div>)}
   <label>Mã quy tắc<input value={topoRule.id} maxLength={64} placeholder="khong_chong_lan" onChange={e=>setTopoRule({...topoRule,id:e.target.value})}/></label>
   <label>Loại<select value={topoRule.kind} onChange={e=>setTopoRule({...topoRule,kind:e.target.value})}>{kinds.map(k=><option key={k.kind} value={k.kind}>{k.label}</option>)}</select></label>
   {needsReference&&<label>Lớp tham chiếu (vùng)<select value={topoRule.reference} onChange={e=>setTopoRule({...topoRule,reference:e.target.value})}><option value="">Chọn lớp</option>{layers.filter(l=>l.source_id!==src&&l.source.schema.geometry_family==="Polygon").map(l=><option key={l.source_id} value={l.source_id}>{l.name}</option>)}</select></label>}
   <label><input type="checkbox" checked={topoRule.kind!=="must_not_have_gaps"&&topoRule.at_commit} disabled={topoRule.kind==="must_not_have_gaps"} onChange={e=>setTopoRule({...topoRule,at_commit:e.target.checked})}/> Kiểm tra khi lưu (khe hở chỉ kiểm tra theo yêu cầu)</label>
   <button type="button" disabled={!kinds.some(k=>k.kind===topoRule.kind)} onClick={addTopology}>Thêm / thay quy tắc topology</button>
  </fieldset>
  <details><summary>JSON nâng cao của lớp (defaults, miền theo phân loại, topology)</summary>
   <textarea rows={8} aria-label="JSON quy tắc của lớp" disabled={!canManage||busy} value={json??JSON.stringify(section,null,1)} onChange={e=>setJson(e.target.value)}/>
   <button type="button" disabled={!canManage||busy||json===null} onClick={()=>{try{const v=JSON.parse(json??"{}");if(!v||typeof v!=="object"||Array.isArray(v))throw Error("Cần một đối tượng JSON.");setSection(v as SourceRules);setJson(null)}catch(e){setNotice(e instanceof Error?e.message:String(e))}}}>Áp dụng JSON vào bản nháp</button>
  </details>
  <div><button type="button" className="primary" disabled={!canManage||busy||!draft} onClick={()=>void save()}>Lưu quy tắc</button> <button type="button" disabled={busy||!draft} onClick={()=>{setDraft(null);setJson(null);setNotice("")}}>Bỏ bản nháp</button> <button type="button" disabled={busy} onClick={()=>void audit()}>Kiểm tra dữ liệu hiện có</button> <button type="button" disabled={busy||!section.topology_rules?.length} onClick={()=>void checkTopology()}>Kiểm tra topology</button></div>
  {!canManage&&<small>Cần quyền quản lý dự án để sửa quy tắc.</small>}
  {notice&&<p role="status">{notice}</p>}
  {violations&&<div role="region" aria-label="Vi phạm quy tắc dữ liệu"><p>Đã quét {violations.scanned} đối tượng · {violations.items.length} vi phạm{violations.truncated?" (danh sách bị cắt bớt)":""}.</p>
   {!!violations.items.length&&<table className="lp-fields"><thead><tr><th>Đối tượng</th><th>Quy tắc</th><th>Trường</th><th>Chi tiết</th></tr></thead><tbody>{violations.items.map((v,i)=><tr key={i}><td>{v.feature_id}</td><td>{v.rule}</td><td>{v.field??"—"}</td><td>{v.message}</td></tr>)}</tbody></table>}</div>}
  {report&&<div role="region" aria-label="Lỗi topology"><p>{report.rules.map(r=>(TOPOLOGY_KINDS.find(k=>k.kind===r.kind)?.label??r.kind)+": "+r.count+(r.truncated?"+":"")).join(" · ")||"Chưa có quy tắc topology."}</p>
   {!!report.items.length&&<table className="lp-fields"><thead><tr><th>Quy tắc</th><th>Đối tượng</th><th>Chi tiết</th><th>Sửa an toàn</th></tr></thead><tbody>{report.items.slice(0,200).map((v,i)=><tr key={i}><td>{v.rule}</td><td>{v.feature_id??"—"}{v.other?" · "+v.other:""}</td><td>{v.message}</td><td>{v.fix?"Sửa "+v.fix.feature_id:"—"}</td></tr>)}</tbody></table>}
   {!!fixes.length&&(layer.source.stored_crs?.code===4326?<button type="button" disabled={busy||!canEdit} onClick={()=>void applyFixes()}>Áp dụng {fixes.length} sửa an toàn (một changeset, có thể hoàn tác)</button>:<small>Sửa tự động hiện chỉ hỗ trợ lớp lưu EPSG:4326.</small>)}</div>}
 </details>;
}
