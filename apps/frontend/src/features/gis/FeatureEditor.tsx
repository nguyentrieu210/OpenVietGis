import {useContext, useEffect, useRef, useState} from "react";
import {getCurrentUser, loadCsrfToken} from "../../../../../packages/client-sdk/src/auth";
import {ApiError} from "../../../../../packages/client-sdk/src/http";
import {acquireFeatureLease, releaseFeatureLease, getFeatureVersions, getEditingCapabilities} from "../../../../../packages/client-sdk/src/collaboration-lifecycle";
import {commitChangeset, listChangesets} from "../../../../../packages/client-sdk/src/platform";
import {getSpatialFeature, type SpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import {validFeatureIdentity, verifyReadContext} from "../../../../web-next/src/spatial-snapshot-guard";
import {beginJournal, finishJournal, journalEntries, matchJournalReceipt, type JournalEntry} from "../../../../web-next/src/editing/transaction-journal";
import {definitiveFirstRejection, verifyEditReceipt, type EditBody} from "../../../../web-next/src/editing/edit-transaction";
import {draftError, parseXY} from "../../../../web-next/src/editing/digitizing";
import {freshHistory} from "../../../../web-next/src/editing/sketch-history";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import {VertexDraft} from "./VertexDraft";
import {GeometryOperations} from "./GeometryOperations";
import {RelatedFeatures} from "./RelatedFeatures";
import {featureKey} from "../../../../web-next/src/studio-contract";
import {LngLatBounds} from "../../../../web-next/src/map-surface";
import {AttributeFormFields} from "../../../../web-next/src/attributes/AttributeFormFields";
import {formValues, validateForm} from "../../../../web-next/src/attributes/attribute-form-layout";
import {useRelationRules} from "../../../../web-next/src/attributes/RelationValuePicker";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {canRead, errorText, pinKey, readPins, useGis, GeometryEditorVisible} from "./context";
import {validAttributeRecord, verifyAttributeContext} from "./attribute-page";

export function FeatureEditor({compact=false}:{compact?:boolean}={}) {
  const {activeLayerId, selectedFeatureId, entries, editDraft, setEditDraft, pick, editBusy} = useGis();
  const visible=useContext(GeometryEditorVisible);
  const entry = entries.get(activeLayerId ?? "");
  const draftReadable=editDraft && canRead(entries.get(editDraft.layer));
  const different = editDraft && (editDraft.layer !== activeLayerId || editDraft.fid !== selectedFeatureId);
  return <>
    {entry && canRead(entry) && <div hidden={compact&&!!editDraft}><GeometryOperations key={pinKey(entry)} entry={entry} compact={compact}/></div>}
    {different && draftReadable && <p role="status">Bản nháp · {editDraft.fid} <button disabled={editBusy}
      onClick={()=>pick(editDraft.layer,editDraft.fid)}>Trở lại bản nháp</button></p>}
    {editDraft && !editBusy && <button onClick={()=>setEditDraft(null)}>Hủy bản nháp {draftReadable ? editDraft.fid : ""}</button>}
    {entry && canRead(entry) && selectedFeatureId && (visible||editDraft) ? <FeatureDetail key={JSON.stringify([pinKey(entry),selectedFeatureId])}
      entry={entry} fid={selectedFeatureId} compact={compact}/> : !compact&&visible?<p>Chọn đối tượng trên bản đồ hoặc trong bảng thuộc tính.</p>:null}
  </>;
}
function FeatureDetail({entry, fid,compact}: {entry: WorkbenchLayer; fid: string;compact:boolean}) {
  const {project:{organization_id:org,id:pid},client,accountId,access,editDraft:d,setEditDraft,editBusy,setEditBusy,layers,refreshLayers,openPanel,surface,editToolRequest,consumeEditToolRequest,setMapToolMode}=useGis();
  const visible=useContext(GeometryEditorVisible);
  const {layer} = entry, source=layer.source;
  const scope={account:accountId,org,project:pid};
  const [feature,setFeature]=useState<SpatialFeature | null>(null);
  const [message,setMessage]=useState("");
  const [pending,setPending]=useState(false);
  const [capable,setCapable]=useState(false);
  const [acknowledgedCrs,setAcknowledgedCrs]=useState<number | null>(null);
  const lock=useRef(false);
  const crs=source.stored_crs?.code;
  const writable=access.write && !entry.view.locked && !!crs && layer.capabilities.some(c=>c.name==="edit" && c.available && c.actor_authorized);
  const active=useRef(false);
  const editing=d?.layer===layer.id && d.source===layer.source_id && d.fid===fid;
  const pinned=editing && d.content===source.content_revision && d.schema===source.schema_revision;
  const relations=useRelationRules(client,org,pid,source.id,!!pinned && access.full);

  useEffect(()=>{
    const abort=new AbortController();
    active.current=true;
    setFeature(null);setMessage("");
    const withGeometry=crs===4326 && entry.canDisplay;
    const pins=withGeometry ? readPins(entry) : {content_revision:source.content_revision,schema_revision:source.schema_revision,include_geometry:false};
    getSpatialFeature(client,org,pid,layer.id,fid,pins,abort.signal).then(r=>{
      if(abort.signal.aborted)return;
      if(withGeometry)verifyReadContext(r.context,layer,org,pid);else verifyAttributeContext(r.context,layer);
      if(r.feature.feature_id!==fid || !(withGeometry?validFeatureIdentity(r.feature):validAttributeRecord(r.feature)))throw Error("Sai định danh đối tượng.");
      setFeature(r.feature);
    }).catch(e=>{if(!abort.signal.aborted)setMessage(errorText(e));});
    return ()=>{active.current=false;abort.abort();};
  },[client,org,pid,layer,fid,crs,entry.canDisplay]);
  useEffect(()=>{
    let live=true;
    setCapable(false);
    if(writable) getEditingCapabilities(client,org,pid).then(c=>{
      if(live)setCapable(c.lease_token===true && c.feature_revision_preconditions===true);
    }).catch(e=>{if(live)setMessage(errorText(e));});
    try {setPending(journalEntries(localStorage,scope).some(e=>e.source===layer.source_id));}
    catch {setPending(true);}
    return ()=>{live=false;};
  },[client,org,pid,accountId,layer.source_id,writable]);

  async function reconcile() {
    if(lock.current || !access.full)return;
    lock.current=true;
    try {
      const unresolved=journalEntries(localStorage,scope).filter(e=>e.source===source.id);
      const history=await listChangesets(client,org,pid,source.id,{limit:200});
      let found=0;
      for(const e of unresolved) if(history.items.some(r=>matchJournalReceipt(e,r))) {finishJournal(localStorage,e);found++;}
      setPending(found!==unresolved.length);
      setMessage("Đã xác minh "+found+" giao dịch. Còn "+(unresolved.length-found)+" giao dịch chưa xác định.");
      if(found)refreshLayers();
    }catch(e){setMessage(errorText(e));}finally{lock.current=false;}
  }

  async function save() {
    if(!feature || !pinned || !d || lock.current || !writable || !capable || pending || editBusy ||
       (crs!==4326 && acknowledgedCrs!==crs))return;
    const changed=source.schema.fields.filter(f=>JSON.stringify(d.values[f.field_id])!==JSON.stringify(d.original[f.field_id]));
    const pointChanged=d.point!==d.originalPoint;
    const shape=d.shape?.present;
    const shapeChanged=shape && shape!==d.originalShape;
    if(!changed.length && !pointChanged && !shapeChanged)return;
    if(shapeChanged && (crs!==4326 || shape.type!==feature.geometry?.type || draftError(shape))){setMessage("Kiểm tra hình học và CRS của bản nháp.");return;}
    const {errors,properties}=validateForm(changed,d.values);
    if(Object.keys(errors).length){setMessage(Object.values(errors).join(" · "));return;}
    const point=pointChanged ? parseXY(d.point) : null;
    if(pointChanged && (!point || feature.geometry?.type!=="Point")){setMessage("Kiểm tra tọa độ điểm EPSG:4326.");return;}
    lock.current=true;setEditBusy(true);setMessage("");
    const claim={source_id:source.id,feature_id:fid,token:crypto.randomUUID()};
    let token="",held=false,journal:JournalEntry | undefined;
    try {
      if(journalEntries(localStorage,scope).some(e=>e.source===source.id)){setPending(true);throw Error("Đối soát giao dịch trước khi lưu.");}
      const actor=await getCurrentUser(client);
      if(actor.id!==accountId || actor.status!=="active")throw Error("Phiên tài khoản đã đổi.");
      token=await loadCsrfToken(client);
      if(!active.current)return;
      const lease=await acquireFeatureLease(client,org,pid,token,claim);
      held=true;
      if(lease.actor_id!==accountId || lease.source_id!==source.id || lease.feature_id!==fid || !(Date.parse(lease.expires_at)>Date.now()))throw Error("Khóa không khớp đối tượng.");
      const versions=await getFeatureVersions(client,org,pid,source.id,token,[fid]);
      const version=versions.items[0];
      if(versions.source_id!==source.id || versions.content_revision!==d.content || versions.schema_revision!==d.schema
        || versions.items.length!==1 || version?.feature_id!==fid || !version.exists || version.tombstone
        || !(version.feature_revision===null || typeof version.feature_revision==="string" && version.feature_revision.length>0))throw Error("Đối tượng hoặc revision đã đổi. Bản nháp được giữ lại.");
      if(!active.current)return;
      const body: EditBody={operation_id:crypto.randomUUID(),base_content_revision:d.content,base_schema_revision:d.schema,
        ...(crs!==4326 && {acknowledge_native_crs:crs}),
        lease_token:claim.token,summary:"Chỉnh sửa đối tượng "+fid,operations:[{op_type:"update",feature_id:fid,
          expected_feature_revision:version.feature_revision,...(changed.length && {properties:{...feature.attributes,...properties}}),
          ...(point && {geometry:{type:"Point",coordinates:point}}),
          ...(shapeChanged && "coordinates" in shape && {geometry:{type:shape.type,coordinates:shape.coordinates}})}]};
      const intent={...scope,source:source.id,operation:body.operation_id,base:d.content,count:1,saved:Date.now()};
      beginJournal(localStorage,intent);journal=intent;
      const receipt=verifyEditReceipt(await commitChangeset(client,org,pid,source.id,body,token),source.id,body);
      if(!matchJournalReceipt(intent,receipt))throw Error("Biên nhận không khớp tài khoản.");
      finishJournal(localStorage,intent);setEditDraft(null);setMessage("Đã ghi changeset "+receipt.id);refreshLayers();
    }catch(e){
      if(journal && e instanceof ApiError && definitiveFirstRejection(e.status,false))finishJournal(localStorage,journal);
      else if(journal)setPending(true);
      setMessage(errorText(e));
    }finally{
      if(held)await releaseFeatureLease(client,org,pid,token,claim).catch(()=>setMessage(m=>m+" · Chưa xác nhận giải phóng khóa."));
      lock.current=false;setEditBusy(false);
    }
  }

  function beginEdit(vertexOnly=false){
    if(!feature||d||editBusy||!writable||!capable||pending)return false;
    const g=feature.geometry;
    const shape=g && (g.type==="LineString" || g.type==="Polygon") && g.coordinate_reference.code===4326 ?
      {type:g.type,coordinates:g.coordinates} as NonNullable<StudioRow["geometry"]> : undefined;
    if(vertexOnly&&!shape){setMessage("Sửa đỉnh yêu cầu đường hoặc vùng EPSG:4326 có hình học đầy đủ.");return false;}
    const original=formValues(source.schema.fields,feature.attributes);
    const point=g?.type==="Point"&&g.coordinate_reference.code===4326?g.coordinates.join(", "):"";
    setMapToolMode(null);
    setEditDraft({layer:layer.id,source:source.id,fid,content:source.content_revision,schema:source.schema_revision,
      original,values:original,point,originalPoint:point,...(shape && {originalShape:shape,shape:freshHistory(shape)})});
    return true;
  }
  useEffect(()=>{
    const request=editToolRequest;
    if(!visible||request?.kind!=="vertex"||request.pin!==pinKey(entry)||request.fid!==fid||!feature||!capable)return;
    if(!d&&!editBusy&&writable&&!pending){beginEdit(true);consumeEditToolRequest(request);}
  },[visible,editToolRequest,entry,fid,feature,capable,d,editBusy,writable,pending,consumeEditToolRequest]);
  return <>{(!compact||editing)&&<strong>{layer.name} · {fid}</strong>}
    {feature && !compact && <><dl>{Object.entries(feature.attributes).map(([name,value])=><div key={name}><dt>{name}</dt><dd>{String(value??"NULL")}</dd></div>)}</dl>
      <small>{feature.geometry_state} · {source.content_revision}</small>
      {access.full && layer.source.schema.fields.length>0 && <RelatedFeatures row={{key:featureKey(source.id,fid),feature,layer,color:entry.style.color,geometry:null}}/>}
      {feature.geometry && <button disabled={!surface.current} onClick={()=>{
        const g=feature.geometry;
        if(!g || g.coordinate_reference.code!==4326)return;
        const bounds=new LngLatBounds();
        const vertices=g.type==="Point" ? [g.coordinates] : g.type==="LineString" ? g.coordinates : g.coordinates.flat();
        for(const p of vertices)bounds.extend([p[0],p[1]]);
        if(bounds.isEmpty())return;
        openPanel("map");
        requestAnimationFrame(()=>surface.current?.fitBounds(bounds,{padding:32,maxZoom:18}));
      }}>Zoom tới đối tượng</button>}
      <button disabled={!!d || editBusy || !writable || !capable || pending} onClick={()=>beginEdit()}>Bắt đầu sửa</button> <button onClick={()=>openPanel("history")}>Lịch sử</button></>}
    {editing && d && (!pinned ? <p role="alert">Revision đã đổi. Bản nháp chưa ghi.</p> : <>
      {compact?<details><summary>Thuộc tính đối tượng</summary><AttributeFormFields client={client} org={org} pid={pid} scope={JSON.stringify([accountId,org,pid])} layer={layer}
        layers={[...layers]} rules={relations.rules} values={d.values} disabled={editBusy || !writable || pending}
        change={(id,value)=>setEditDraft({...d,values:{...d.values,[id]:value}})}/></details>:
        <AttributeFormFields client={client} org={org} pid={pid} scope={JSON.stringify([accountId,org,pid])} layer={layer}
        layers={[...layers]} rules={relations.rules} values={d.values} disabled={editBusy || !writable || pending}
        change={(id,value)=>setEditDraft({...d,values:{...d.values,[id]:value}})}/>}
      {d.originalPoint && <label>Tọa độ điểm (EPSG:4326)<input value={d.point} disabled={editBusy || !writable || pending}
        onChange={e=>setEditDraft({...d,point:e.target.value})}/></label>}
      {d.shape && <VertexDraft draft={d} disabled={editBusy || !writable || pending} compact={compact}/>}
      {crs && crs!==4326 && <label><input type="checkbox" disabled={editBusy || pending} checked={acknowledgedCrs===crs}
        onChange={e=>setAcknowledgedCrs(e.target.checked?crs:null)}/>Xác nhận sửa thuộc tính trong nguồn EPSG:{crs}</label>}
      <button disabled={editBusy || !writable || !capable || pending || (crs!==4326 && acknowledgedCrs!==crs)} onClick={()=>void save()}>Ghi changeset</button></>)}
    {pending && <button disabled={editBusy || !access.full} onClick={()=>void reconcile()}>Đối soát giao dịch chưa xác nhận</button>}
    {!writable && (!compact||editing) && <p>Chỉ đọc · kiểm tra quyền sửa toàn dự án, khóa lớp và CRS.</p>}
    {message && <p role="status">{message}</p>}
  </>;
}
