import {useCallback, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState} from "react";
import {attachVertexHandles} from "../../../../web-next/src/gpu-vertex-handles";
import {geometryVertices, geometryRingCount, withGeometryVertices, type XY} from "../../../../web-next/src/editing/advanced-geometry";
import {draftError, parseXY} from "../../../../web-next/src/editing/digitizing";
import {recordDraft, undoDraft, redoDraft} from "../../../../web-next/src/editing/sketch-history";
import type {GeoJSONSource} from "../../../../web-next/src/map-surface";
import {GeometryEditorVisible,useGis, type EditDraft} from "./context";
import {snapVertex} from "./vertex-snap";
import {snapLabel} from "../../../../web-next/src/SnapMath";

const preview = "gis-feature-draft";
export function VertexDraft({draft,disabled,compact=false}:{draft: EditDraft;disabled:boolean;compact?:boolean}) {
  const state=useGis();
  const visible=useContext(GeometryEditorVisible);
  const {surface,setEditDraft,reportHistory,project,accountId}=state;
  const current=useRef(state);
  useLayoutEffect(()=>{current.current=state;},[state]);
  const history=draft.shape!;
  const geometry=history.present;
  const [ring,setRing]=useState(0);
  const [vertex,setVertex]=useState(0);
  const points=useMemo(()=>geometryVertices(geometry,0,ring),[geometry,ring]);
  const [coordinate,setCoordinate]=useState("");
  const [error,setError]=useState("");
  const {snapEnabled:snap,setSnapEnabled:setSnap}=state;
  const snapEnabled=useRef(snap);
  useLayoutEffect(()=>{snapEnabled.current=snap;},[snap]);
  const [handlesReady,setHandlesReady]=useState(false);
  const [snapMessage,setSnapMessage]=useState("");
  useEffect(()=>{if(vertex>=points.length)setVertex(Math.max(0,points.length-1));},[vertex,points.length]);
  useEffect(()=>{setCoordinate(points[vertex]?.join(", ") ?? "");},[points,vertex]);
  const changeVertices=useCallback((vertices:XY[],i:number)=>{
    if(disabled || current.current.editDraft!==draft)return;
    const next=withGeometryVertices(geometry,0,ring,vertices);
    const reason=draftError(next);
    if(reason){setError(reason);return;}
    setError("");setVertex(i);
    setEditDraft({...draft,shape:recordDraft(history,next,16)});
  },[disabled,geometry,ring,draft,history,setEditDraft]);
  const moveVertex=useCallback((i:number,point:XY)=>{
    if(points[i])changeVertices(points.map((p,j)=>j===i?point:p),i);
  },[points,changeVertices]);
  const undo=useMemo(()=>!disabled && history.past.length ? ()=>{
    if(current.current.editDraft===draft)setEditDraft({...draft,shape:undoDraft(history)});
  } : undefined,[disabled,history,draft,setEditDraft]);
  const redo=useMemo(()=>!disabled && history.future.length ? ()=>{
    if(current.current.editDraft===draft)setEditDraft({...draft,shape:redoDraft(history)});
  } : undefined,[disabled,history,draft,setEditDraft]);
  useLayoutEffect(()=>{
    reportHistory(visible ? {account:accountId,org:project.organization_id,project:project.id,undo,redo} : null);
    return ()=>reportHistory(null);
  },[reportHistory,accountId,project.organization_id,project.id,undo,redo,visible]);

  const map=visible ? surface.current : null;
  useEffect(()=>{
    if(!map)return;
    map.addSource(preview,{type:"geojson",data:{type:"FeatureCollection",features:[]}});
    map.addLayer({id:preview,source:preview,type:"line",paint:{"line-color":"#e88912","line-width":3,"line-dasharray":[2,1]}});
    return ()=>{if(map.getLayer(preview))map.removeLayer(preview);if(map.getSource(preview))map.removeSource(preview);};
  },[map]);
  useEffect(()=>{
    if(!map)return;
    setHandlesReady(false);
    (map.getSource(preview) as GeoJSONSource | undefined)?.setData({type:"Feature",geometry,properties:{draft:true}});
    const detach=attachVertexHandles(map,points,vertex,!disabled,setVertex,(i,raw)=>{
      if(current.current.editDraft!==draft)return;
      const hit=snapEnabled.current ? snapVertex(map,raw,current.current,current.current.snapRows.current) : null;
      setSnapMessage(hit ? "Bắt điểm · "+snapLabel[hit.kind] : "");
      moveVertex(i,hit?.point ?? raw);
    },geometry.type==="Polygon");
    const ready=()=>setHandlesReady(true);
    map.once("idle",ready);
    return ()=>{map.off("idle",ready);detach();};
  },[map,geometry,points,vertex,disabled,moveVertex,draft]);

  const controls=<>
    {geometry.type==="Polygon" && <label>Vòng<select value={ring} onChange={e=>{setRing(Number(e.target.value));setVertex(0);}}>
      {Array.from({length:geometryRingCount(geometry)},(_,i)=><option key={i} value={i}>{i ? "Lỗ "+i : "Ranh ngoài"}</option>)}</select></label>}
    <label>Đỉnh<input type="number" min={1} max={points.length} value={vertex+1} onChange={e=>{
      const i=Number(e.target.value)-1;if(Number.isSafeInteger(i) && points[i])setVertex(i);
    }}/></label>
    <label>Kinh độ, vĩ độ<input value={coordinate} onChange={e=>setCoordinate(e.target.value)}/></label>
    <button onClick={()=>{const point=parseXY(coordinate);if(point)moveVertex(vertex,point);else setError("Tọa độ không hợp lệ.");}}>Áp dụng tọa độ vào nháp</button>
    <button onClick={()=>{
      const point=parseXY(coordinate);
      if(!point){setError("Tọa độ không hợp lệ.");return;}
      changeVertices([...points.slice(0,vertex+1),point,...points.slice(vertex+1)],vertex+1);
    }}>Chèn tọa độ sau đỉnh</button>
    <button disabled={points.length<=(geometry.type==="Polygon"?3:2)} onClick={()=>
      changeVertices(points.filter((_,i)=>i!==vertex),Math.max(0,vertex-1))}>Xóa đỉnh trong nháp</button>
  </>;
  return <fieldset disabled={disabled} aria-busy={!!map && !handlesReady}><legend>Chỉnh đỉnh · bản nháp EPSG:4326</legend>
    {compact?<><p>Kéo đỉnh trực tiếp trên bản đồ · {points.length} đỉnh</p><details><summary>Tọa độ / thêm, xóa đỉnh</summary>{controls}</details></>:controls}
    <label><input type="checkbox" checked={snap} onChange={e=>{setSnap(e.target.checked);setSnapMessage("");}}/>
      Bắt đỉnh/cạnh khi kéo · cùng lớp, hình học đã tải, 10 px</label>
    {snapMessage && <p role="status">{snapMessage}</p>}
    <button disabled={!undo} onClick={undo}>Hoàn tác đỉnh</button>
    <button disabled={!redo} onClick={redo}>Làm lại đỉnh</button>
    {error && <p role="alert">{error}</p>}
  </fieldset>;
}
