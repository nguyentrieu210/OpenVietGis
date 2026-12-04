import {useContext,useEffect,useLayoutEffect,useMemo,useRef,useState} from "react";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import {loadCsrfToken} from "../../project-data";
import {getSpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import {draftError,parseSketchPoints,validXY} from "../../../../web-next/src/editing/digitizing";
import {freshHistory,recordDraft,redoDraft,undoDraft} from "../../../../web-next/src/editing/sketch-history";
import {validateForm,formValues} from "../../../../web-next/src/attributes/attribute-form-layout";
import {AttributeFormFields} from "../../../../web-next/src/attributes/AttributeFormFields";
import {useRelationRules} from "../../../../web-next/src/attributes/RelationValuePicker";
import {verifyReadContext,validFeatureIdentity} from "../../../../web-next/src/spatial-snapshot-guard";
import {GeometryEditorVisible,useGis,pinKey,readPins,type GeometryAction} from "./context";
import {useEditSet} from "./use-edit-set";
import type {EditOperation} from "./edit-set";
import {attachPrimaryMapClick} from "./primary-map-click";
import {drawToolOverlay,measureDrawing} from "./map-tools/overlay";

import {snapLayerPoint} from "./vertex-snap";
import {snapLabel} from "../../../../web-next/src/SnapMath";
type Action=GeometryAction;
type Geometry=Parameters<typeof draftError>[0];
const actions:Record<Action,string>={create:"Tạo đối tượng",split:"Tách đối tượng",merge:"Gộp vào FID đầu tiên",move_batch:"Dịch chuyển",rotate:"Xoay quanh trọng tâm",offset:"Tạo đường song song"};
const newId=()=>"feat_"+crypto.randomUUID().replaceAll("-","");
export function GeometryOperations({entry,compact=false}:{entry:WorkbenchLayer;compact?:boolean}) {
  const {layer}=entry;
  const gis=useGis();
  const {client,accountId,project,access,selection,layers,surface,editToolRequest,consumeEditToolRequest,reportGeometryHistory,reportGeometryMode,snapEnabled}=gis;
  const live=useRef(gis);useLayoutEffect(()=>{live.current=gis;});
  const visible=useContext(GeometryEditorVisible);
  const {organization_id:org,id:pid}=project, family=layer.source.schema.geometry_family;
  const [action,setAction]=useState<Action>("create"),[x,setX]=useState(""),[y,setY]=useState("");
  const [sketches,setSketches]=useState(()=>({create:freshHistory(""),split:freshHistory("")}));
  const [capturing,setCapturing]=useState(false),[sketchNotice,setSketchNotice]=useState("");
  const sketchType=action==="split"?"split":"create",history=sketches[sketchType],coords=history.present;
  const sketchPoints=useMemo(()=>coords.trim()?parseSketchPoints(coords):[],[coords]);
  const pointLimit=action==="split"?256:family==="Point"?1:2000;
  const coordinatesMode=action==="create" || action==="split";
  function setCoords(raw:string){
    setSketchNotice("");
    setSketches(old=>({...old,[sketchType]:recordDraft(old[sketchType],raw,32)}));
  }
  const [opened,setOpened]=useState(false);
  const [values,setValues]=useState(()=>formValues(layer.source.schema.fields,{}));
  const prefix=layer.source_id+":",ids=[...selection].filter(k=>k.startsWith(prefix)).map(k=>k.slice(prefix.length));
  const key=JSON.stringify([pinKey(entry),action,coords,x,y,ids,values,opened]);
  const edit=useEditSet(entry,key);
  const rules=useRelationRules(client,org,pid,layer.source_id,opened && access.full && action==="create");
  const map=surface.current;
  const captureAllowed=visible && opened && edit.editable && !edit.disabled && coordinatesMode && (action!=="split" || ids.length===1);
  const splitTarget=action==="split"?ids[0]:null;
  useLayoutEffect(()=>{setCapturing(false);setSketchNotice("");},[captureAllowed,action,splitTarget,map]);
  useLayoutEffect(()=>{
    const request=editToolRequest;
    if(!request||request.pin!==pinKey(entry)||request.kind==="vertex")return;
    if(request.kind==="stop"){setCapturing(false);if(!coordinatesMode)setOpened(false);consumeEditToolRequest(request);return;}
    if(!visible||!edit.editable||edit.disabled)return;
    if(action!==request.kind||!opened){setAction(request.kind);setOpened(true);return;}
    if((request.kind==="create"||request.kind==="split")&&captureAllowed&&map){setCapturing(true);map.getCanvas().focus({preventScroll:true});}
    consumeEditToolRequest(request);
  },[editToolRequest,entry,action,opened,visible,edit.editable,edit.disabled,captureAllowed,map,consumeEditToolRequest]);
  const undo=useMemo(()=>opened&&visible&&edit.editable&&!edit.disabled&&coordinatesMode&&history.past.length?()=>setSketches(s=>({...s,[sketchType]:undoDraft(s[sketchType])})):undefined,[opened,visible,edit.editable,edit.disabled,coordinatesMode,history.past.length,sketchType]);
  const redo=useMemo(()=>opened&&visible&&edit.editable&&!edit.disabled&&coordinatesMode&&history.future.length?()=>setSketches(s=>({...s,[sketchType]:redoDraft(s[sketchType])})):undefined,[opened,visible,edit.editable,edit.disabled,coordinatesMode,history.future.length,sketchType]);
  useLayoutEffect(()=>{reportGeometryHistory(opened&&visible&&edit.editable?{account:accountId,org,project:pid,undo,redo}:null);return()=>reportGeometryHistory(null);},[reportGeometryHistory,opened,visible,edit.editable,accountId,org,pid,undo,redo]);
  useLayoutEffect(()=>{reportGeometryMode(visible&&opened&&edit.editable&&(!coordinatesMode||capturing)?action:null);return()=>reportGeometryMode(null);},[reportGeometryMode,visible,opened,edit.editable,coordinatesMode,capturing,action]);
  useLayoutEffect(()=>{
    if(!map || !capturing || !captureAllowed)return;
    const canvas=map.getCanvas();
    function finish(){setCapturing(false);void edit.preview(prepare);}
    function keyboard(e:KeyboardEvent){
      if(e.target!==canvas&&e.target!==document.body)return;
      if(e.code==="Escape"||e.code==="Enter"||e.code==="Backspace"){
        e.preventDefault();e.stopImmediatePropagation();
        if(e.code==="Escape")setCapturing(false);else if(e.code==="Enter")finish();else undo?.();
      }
    }
    function finishClick(e:MouseEvent){if(document.body.dataset.ovgSpacePan)return;e.preventDefault();e.stopImmediatePropagation();finish();}
    window.addEventListener("keydown",keyboard,true);canvas.addEventListener("contextmenu",finishClick,true);
    const detach=attachPrimaryMapClick(map,pixel=>{
      const p=map.unproject(pixel).wrap();
      if(!validXY([p.lng,p.lat])){setSketchNotice("Đỉnh nằm ngoài phạm vi bản đồ.");return;}
      const state=live.current;
      const hit=state.snapEnabled?snapLayerPoint(map,[p.lng,p.lat],state,state.snapRows.current,layer.id):null;
      const point=hit?.point??[p.lng,p.lat];
      const value=Number(point[0]!.toFixed(9))+","+Number(point[1]!.toFixed(9));
      if(!sketchPoints || (pointLimit>1 && sketchPoints.length>=pointLimit)){
        setSketchNotice("Kiểm tra tọa độ hoặc giới hạn số đỉnh.");return;
      }
      const raw=pointLimit===1 ? value : [coords.trim(),value].filter(Boolean).join("\n");
      if(raw.length>65536){setSketchNotice("Bản nháp đã đạt giới hạn tọa độ.");return;}
      setCoords(raw);if(hit)setSketchNotice("Bắt điểm · "+snapLabel[hit.kind]);
      if(pointLimit===1)setCapturing(false);
    });
    return ()=>{detach();window.removeEventListener("keydown",keyboard,true);canvas.removeEventListener("contextmenu",finishClick,true);};
  },[map,capturing,captureAllowed,coords,sketchPoints,pointLimit,sketchType,undo,values,edit.preview]);
  useEffect(()=>{
    if(!map || !visible || !opened || !edit.editable)return;
    const drawing=edit.ops?{type:"FeatureCollection" as const,features:edit.ops.flatMap(op=>op.geometry?
      [{type:"Feature" as const,properties:{fid:op.feature_id},geometry:op.geometry as unknown as Geometry}]:[])}:
      coordinatesMode && sketchPoints && sketchPoints.length<=pointLimit ? measureDrawing(action==="create" && family==="Polygon" ? "area":"distance",sketchPoints) : null;
    if(drawing?.features.length)return drawToolOverlay(map,drawing,"desk-geometry-operation-preview");
  },[map,visible,opened,edit.editable,edit.ops,coordinatesMode,sketchPoints,pointLimit,action,family]);
  if(!access.full || !["Point","LineString","Polygon"].includes(family) || layer.source.stored_crs?.code!==4326)return null;
  async function prepare():Promise<EditOperation[]> {
    let geometry:Geometry;
    const geometries=(gs:Geometry[])=>{
      for(const g of gs)if(g?.type!==family || draftError(g))throw Error("Hình học sai kiểu, tọa độ hoặc topology.");
      return gs;
    };
    if(action==="create") {
      const points=parseSketchPoints(coords);
      if(!points?.length || points.length>2000 || (family==="Point" && points.length!==1))throw Error("Kiểm tra tọa độ XY EPSG:4326 (tối đa 2.000 đỉnh).");
      if(family==="Point")geometry={type:"Point",coordinates:points[0]!};
      else if(family==="LineString")geometry={type:"LineString",coordinates:points};
      else {
        const a=points[0]!,b=points[points.length-1]!;
        geometry={type:"Polygon",coordinates:[a[0]===b[0] && a[1]===b[1]?points:[...points,a]]};
      }
      geometries([geometry]);
      const {properties,errors}=validateForm(layer.source.schema.fields,values);
      if(Object.keys(errors).length)throw Error(Object.values(errors).join(" · "));
      return [{op_type:"create",feature_id:newId(),geometry:{type:geometry.type,coordinates:geometry.coordinates},properties}];
    }
    if(!ids.length || ids.length!==selection.size || ids.length>100 ||
      (action==="merge" && ids.length<2) || (!["merge","move_batch"].includes(action) && ids.length!==1))
      throw Error("Chọn đúng số đối tượng trong cùng lớp. Gộp cần ít nhất hai FID.");
    const base=projectApiPath(org,pid), csrf=await loadCsrfToken(client);
    const post=<T,>(path:string,body:unknown)=>client.request<T>(base+path,{method:"POST",headers:{"x-openvietgis-csrf":csrf},body:JSON.stringify(body)});
    const pin={content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision};
    let gs:Geometry[], resultIds=ids;
    if(action==="split" || action==="merge"){
      const blade=action==="split"?parseSketchPoints(coords):[];
      if(!blade || (action==="split" && (blade.length<2 || blade.length>256)))throw Error("Đường cắt cần từ 2 đến 256 đỉnh.");
      const r=await post<{source_id:string;content_revision:string;geometries:Geometry[]}>("/layers/"+encodeURIComponent(layer.id)+"/geometry-preview",
        {action,...pin,feature_ids:ids,blade});
      if(r.source_id!==layer.source_id || r.content_revision!==pin.content_revision || !Array.isArray(r.geometries) ||
        (action==="split" ? r.geometries.length<2 || r.geometries.length>16 : r.geometries.length!==1))throw Error("Kết quả hình học không khớp nguồn.");
      gs=geometries(r.geometries);
    }else{
      const amount=Number(x), north=Number(y);
      if(!x.trim() || !Number.isFinite(amount) || (action==="move_batch" && (!y.trim() || !Number.isFinite(north))))throw Error("Nhập tham số hữu hạn.");
      const r=await post<{source_id:string;content_revision:string;items:{feature_id:string;geometry:Geometry}[]}>("/pro/geometry",
        {operation:action,primary:{layer_id:layer.id,...pin,feature_ids:ids},...(action==="rotate"?{angle:amount}:action==="offset"?{distance:amount}:{dx:amount,dy:north})});
      if(r.source_id!==layer.source_id || r.content_revision!==pin.content_revision || r.items?.length!==ids.length)throw Error("Kết quả phép biến đổi không khớp.");
      if(action==="move_batch"){
        resultIds=r.items.map(i=>i.feature_id);
        if(new Set(resultIds).size!==ids.length || resultIds.some(id=>!ids.includes(id)))throw Error("FID trả về không khớp.");
      }
      gs=geometries(r.items.map(i=>i.geometry));
    }
    const shapes=gs.map(g=>{
      if(!("coordinates" in g))throw Error("Kiểu hình học không được hỗ trợ.");
      return {type:g.type,coordinates:g.coordinates};
    });
    if(action==="move_batch" || action==="rotate")return shapes.map((g,i)=>({op_type:"update",feature_id:resultIds[i]!,geometry:g}));
    if(action==="merge")return [{op_type:"update",feature_id:ids[0]!,geometry:shapes[0]!},...ids.slice(1).map(feature_id=>({op_type:"delete" as const,feature_id}))];
    const detail=await getSpatialFeature(client,org,pid,layer.id,ids[0]!,readPins(entry));
    verifyReadContext(detail.context,layer,org,pid);
    if(detail.feature.feature_id!==ids[0] || !validFeatureIdentity(detail.feature))throw Error("Thuộc tính gốc sai FID.");
    return shapes.map((g,i)=>action==="split" && i===0 ? {op_type:"update",feature_id:ids[0]!,geometry:g} :
      {op_type:"create",feature_id:newId(),geometry:g,properties:detail.feature.attributes});
  }
  const quick=compact&&capturing&&captureAllowed;
  return <details open={opened} onToggle={e=>setOpened(e.currentTarget.open)} data-geometry-capturing={quick}><summary>Tạo và biến đổi hình học</summary>
    <fieldset disabled={!edit.editable || edit.disabled}>
    {quick&&<div className="gis-hud-capture"><strong>{actions[action]} · {sketchPoints?.length??0} đỉnh</strong>
      <small>Click thêm đỉnh · Enter/chuột phải: xong · Backspace: lùi · Esc: dừng</small>
      {sketchNotice&&<small role="status">{sketchNotice}</small>}
      <div><button type="button" onClick={()=>{setCapturing(false);void edit.preview(prepare);}}>Xong / xem trước</button>
        <button type="button" onClick={()=>setCapturing(false)}>Tạm dừng</button></div></div>}
    <div hidden={quick}><label>Thao tác hình học<select value={action} onChange={e=>setAction(e.target.value as Action)}>
      {Object.entries(actions).filter(([a])=>a!=="offset" || family==="LineString").map(([a,label])=><option value={a} key={a}>{label}</option>)}</select></label>
    {action!=="create" && <p>FID đã chọn ({ids.length}) · {ids.slice(0,6).join(", ")}</p>}
    {(action==="create" || action==="split") && <label>{action==="split"?"Tọa độ đường cắt":"Tọa độ "+family} (kinh độ, vĩ độ)
      <textarea maxLength={65536} value={coords} onChange={e=>setCoords(e.target.value)} placeholder="106.8,10.2"/></label>}
    {coordinatesMode && <><button disabled={!captureAllowed || !map || !sketchPoints} aria-pressed={capturing && captureAllowed}
      onClick={()=>setCapturing(v=>!v)}>Lấy đỉnh trên bản đồ</button>
      <button disabled={!undo} onClick={undo}>Hoàn tác tọa độ</button>
      <button disabled={!redo} onClick={redo}>Làm lại tọa độ</button>
      {capturing && <small>Bấm bản đồ để lấy đỉnh · Enter/chuột phải xem trước · Backspace lùi đỉnh · Escape dừng vẽ.</small>}
      <label><input type="checkbox" checked={snapEnabled} onChange={e=>gis.setSnapEnabled(e.target.checked)}/>Bắt đỉnh/cạnh cùng lớp · 10 px</label>
      {sketchNotice && <p role="status">{sketchNotice}</p>}</>}
    {action==="create" && opened && <AttributeFormFields client={client} org={org} pid={pid} scope={JSON.stringify([accountId,org,pid])}
      layer={layer} layers={[...layers]} rules={rules.rules} values={values} disabled={edit.disabled} change={(id,value)=>setValues({...values,[id]:value})}/>}
    {["move_batch","rotate","offset"].includes(action) && <label>{action==="rotate"?"Góc xoay (độ)":action==="offset"?"Khoảng cách (m)":"Dịch Đông (m)"}<input value={x} onChange={e=>setX(e.target.value)}/></label>}
    {action==="move_batch" && <label>Dịch Bắc (m)<input value={y} onChange={e=>setY(e.target.value)}/></label>}
    <button onClick={()=>{setCapturing(false);void edit.preview(prepare);}}>Xem trước thao tác hình học</button>
    {edit.ops && <><details open><summary>{edit.ops.length} thao tác chờ ghi</summary><ul>{edit.ops.map(o=><li key={o.feature_id}>{o.op_type} · {o.feature_id} {String(o.geometry?.type??"")}</li>)}</ul></details>
      <button onClick={()=>void edit.save(actions[action])}>Xác nhận ghi hình học</button></>}
    </div></fieldset><button hidden={quick} disabled={edit.disabled} onClick={()=>void edit.reconcile()}>Đối soát changeset nguồn</button>
    {edit.message && !quick && <p role="status">{edit.message}</p>}</details>;
}
