import {useEffect,useRef,useState} from "react";
import {Button} from "@openvietgis/ui-react/compat";
import {loadCesium} from "@openvietgis/spatial-workspace/cesium3d";
import {uiConfirm} from "../ui-dialog";
import {desktop,type PhotoModelProgress,type PhotoModelReceipt} from "../platform/desktop";

type C=Awaited<ReturnType<typeof loadCesium>>;
type Model=InstanceType<C["Model"]>;
const PRESETS=[["200000","Thấp · 200 nghìn mặt"],["1000000","Trung bình · 1 triệu mặt"],["3000000","Cao · 3 triệu mặt"]] as const;
const STAGES=["Đang kiểm tra DSM, ảnh và GCP","Dựng lưới (Build Mesh)","Dựng texture từ ảnh (Build Texture)","Xuất OBJ / GLB","Dựng 3D Tiles LOD"];
const REASONS:Record<string,string>={PHOTO_MODEL_LIMIT:"Đã có 4 mô hình; xóa bớt trước khi dựng mới",RESOURCE_LIMIT:"Vượt giới hạn bộ nhớ hoặc kích thước",PHOTO_MODEL_IMAGE_INVALID:"Ảnh đã khử méo bị thiếu hoặc không khớp camera",PHOTO_MODEL_EMPTY_SURFACE:"DSM không có ô hợp lệ",INVALID_SURFACE:"DSM không khớp mã kiểm tra",PHOTO_MODEL_MISMATCH:"Sản phẩm, căn chỉnh và GCP không khớp nhau",PHOTO_MODEL_REQUIRES_GCP_ALIGNMENT:"Mô hình 3D có texture hiện chỉ dựng từ sản phẩm của căn chỉnh GCP",PHOTO_JOB_BUSY:"Đang có tác vụ mô hình hoặc xử lý ảnh khác",DESTINATION_EXISTS:"Thư mục đích đã có bản xuất của mô hình này",CANCELLED:"Đã hủy"};
const explain=(e:unknown)=>{const code=String(e);return REASONS[code]?`${REASONS[code]} (${code})`:code};
function parseFaces(text:string,below=4000001){
 const n=Number(text.replace(/[\s.]/g,""));
 if(!Number.isInteger(n)||n<1000||n>=below)throw Error("Số mặt phải là số nguyên từ 1 000 đến "+(below-1).toLocaleString("vi-VN"));
 return n;
}
async function sceneOf(handle:string,modelId:string){
 const b=await desktop.photoModelScene(handle,modelId);
 if(b.byteLength<8||b.byteLength>128*1024*1024+4096)throw Error("PHOTO_MODEL_SCENE_LIMIT");
 const n=new DataView(b).getUint32(0,true);
 if(!n||n>4092||4+n>=b.byteLength)throw Error("INVALID_MODEL_HEADER");
 const m=JSON.parse(new TextDecoder().decode(b.slice(4,4+n))) as {anchor:[number,number,number];triangles:number;sha256:string};
 if(!Array.isArray(m.anchor)||m.anchor.length!==3||!m.anchor.every(Number.isFinite)||Math.abs(m.anchor[0])>180||Math.abs(m.anchor[1])>85||Math.abs(m.anchor[2])>10000||!Number.isInteger(m.triangles)||m.triangles<1||m.triangles>400000||!/^[a-f0-9]{64}$/.test(m.sha256))throw Error("INVALID_MODEL_HEADER");
 const glb=b.slice(4+n);
 const hash=Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256",glb)),v=>v.toString(16).padStart(2,"0")).join("");
 if(hash!==m.sha256)throw Error("INVALID_MODEL_DIGEST");
 return {...m,glb:new Uint8Array(glb)};
}
/** Textured model in an offline Cesium globe, placed east-north-up at its anchor. */
function ModelView({handle,modelId}:{handle:string;modelId:string}){
 const div=useRef<HTMLDivElement>(null),[status,setStatus]=useState("Đang tải mô hình…");
 useEffect(()=>{
  const c=new AbortController();let widget:InstanceType<C["CesiumWidget"]>|undefined;
  void (async()=>{
   const [Cesium,s]=await Promise.all([loadCesium(),sceneOf(handle,modelId)]);c.signal.throwIfAborted();
   if(!div.current)return;
   const w=widget=new Cesium.CesiumWidget(div.current,{baseLayer:false,terrainProvider:new Cesium.EllipsoidTerrainProvider(),skyBox:false,skyAtmosphere:false,scene3DOnly:true,requestRenderMode:false,showRenderLoopErrors:false,shouldAnimate:false,msaaSamples:1});
   w.scene.globe.depthTestAgainstTerrain=false;
   // `gltf` takes a binary glTF buffer (Cesium's own 3D Tiles path); the CSP forbids fetching blob: URLs.
   const fromGltf=Cesium.Model.fromGltfAsync.bind(Cesium.Model) as unknown as (o:Record<string,unknown>)=>Promise<Model>;
   // glTF is (east, up, -north): Y-up only, no Z-forward turn, as in 3D Tiles.
   const model=await fromGltf({gltf:s.glb,modelMatrix:Cesium.Transforms.eastNorthUpToFixedFrame(Cesium.Cartesian3.fromDegrees(s.anchor[0],s.anchor[1],s.anchor[2])),upAxis:Cesium.Axis.Y,forwardAxis:Cesium.Axis.X,incrementallyLoadTextures:false,shadows:Cesium.ShadowMode.DISABLED});
   if(c.signal.aborted||w.isDestroyed()){model.destroy();return;}
   w.scene.primitives.add(model);
   model.readyEvent.addEventListener(()=>{
    if(w.isDestroyed())return;
    w.scene.camera.flyToBoundingSphere(model.boundingSphere,{duration:0});
    w.scene.requestRenderMode=true;w.scene.requestRender();
    setStatus("Cesium offline · "+s.triangles.toLocaleString("vi-VN")+" tam giác · có texture");
   });
  })().catch(e=>{if(!c.signal.aborted)setStatus(explain(e))});
  return()=>{c.abort();if(widget&&!widget.isDestroyed())widget.destroy()};
 },[handle,modelId]);
 return <section><p role="status">{status}</p><div ref={div} className="studio-terrain-view" style={{position:"relative"}} aria-label="Mô hình 3D có texture trong Cesium"/></section>;
}
/** SPEC 098: Build Mesh → Build Texture → Export → View, from one dense product. */
export default function PhotoModelPanel({handle,productId,blocked,onBusy}:{handle:string;productId:string;blocked:boolean;onBusy:(v:boolean)=>void}){
 const [models,setModels]=useState<PhotoModelReceipt[]>([]),[preset,setPreset]=useState("1000000"),[custom,setCustom]=useState("500000"),[atlas,setAtlas]=useState<4096|8192>(8192),[reduce,setReduce]=useState<Record<string,string>>({});
 const [stage,setStage]=useState(""),[progress,setProgress]=useState<PhotoModelProgress|null>(null),[cancelling,setCancelling]=useState(false),[view,setView]=useState(""),[notice,setNotice]=useState(""),[error,setError]=useState("");
 const request=useRef<string|null>(null),alive=useRef(true),dialog=useRef<HTMLDialogElement>(null);
 const reload=async()=>{const m=await desktop.photoModels(handle);if(alive.current)setModels(m)};
 useEffect(()=>{alive.current=true;void reload().catch(e=>{if(alive.current)setError(explain(e))});return()=>{alive.current=false;if(request.current)void desktop.photoModelCancel(handle,request.current).catch(()=>{})}},[handle]);
 const run=async(name:string,fn:(id:string)=>Promise<void>)=>{
  if(blocked||request.current)return;const id=crypto.randomUUID();request.current=id;onBusy(true);setStage(name);setError("");setNotice("");setProgress(null);setCancelling(false);
  const timer=setInterval(()=>{void desktop.photoModelStatus(handle,id).then(p=>{if(alive.current&&request.current===id&&p)setProgress(p)}).catch(()=>{})},500);
  try{await fn(id);await reload()}catch(e){if(alive.current)setError(explain(e instanceof Error?e.message:e))}finally{clearInterval(timer);request.current=null;if(alive.current){onBusy(false);setStage("");setProgress(null)}}
 };
 const busy=blocked||!!stage;
 const done=(r:PhotoModelReceipt)=>`${r.triangles.toLocaleString("vi-VN")} tam giác · texture ${r.mapping.width}×${r.mapping.height} px · ${r.texture_mm_per_px.toFixed(1)} mm/px`;
 return <section aria-labelledby={"model-"+productId}><h3 id={"model-"+productId}>Mô hình 3D có texture</h3>
 <p>Dựng lưới từ DSM đã kiểm tra, texture từ ảnh đã căn chỉnh; xuất OBJ+MTL+JPG, GLB, 3D Tiles LOD kèm tệp tham chiếu tọa độ.</p>
 <label>Số mặt <select value={preset} onChange={e=>setPreset(e.target.value)} disabled={busy}>{PRESETS.map(([v,t])=><option key={v} value={v}>{t}</option>)}<option value="custom">Tùy chỉnh</option></select></label>
 {preset==="custom"&&<label>Số mặt mục tiêu <input inputMode="numeric" value={custom} onChange={e=>setCustom(e.target.value)} disabled={busy}/></label>}
 <label>Kích thước texture <select value={atlas} onChange={e=>setAtlas(e.target.value==="4096"?4096:8192)} disabled={busy}><option value="4096">4096 px</option><option value="8192">8192 px</option></select></label>
 <Button disabled={busy||!productId} onClick={()=>void run("Dựng mô hình 3D",async id=>{const r=await desktop.photoModelBuild(handle,id,productId,parseFaces(preset==="custom"?custom:preset),atlas);if(alive.current)setNotice("Đã dựng mô hình · "+done(r))})}>Dựng mô hình 3D</Button>
 {models.length>0&&<table><caption>Mô hình đã dựng (tối đa 4 mỗi dự án)</caption>
 <thead><tr><th scope="col">Mô hình</th><th scope="col">Tam giác</th><th scope="col">Đỉnh</th><th scope="col">Texture</th><th scope="col">mm/px</th><th scope="col">Phủ ảnh</th><th scope="col">Ô vá</th><th scope="col">3D Tiles</th><th scope="col">Thao tác</th></tr></thead>
 <tbody>{models.map((m,i)=>{const label=`Mô hình ${i+1}`;return <tr key={m.job_id}>
  <th scope="row">{label}{m.parent_model?" · giảm mặt":""}{m.product_id!==productId?" · sản phẩm khác":""}</th>
  <td>{m.triangles.toLocaleString("vi-VN")}</td><td>{m.vertices.toLocaleString("vi-VN")}</td><td>{m.mapping.width}×{m.mapping.height}</td><td>{m.texture_mm_per_px.toFixed(1)}</td>
  <td>{(100*m.texels_covered/Math.max(1,m.texels_inside)).toFixed(1)}% · {m.views_used}/{m.views_total} ảnh</td><td>{m.holes_filled_cells.toLocaleString("vi-VN")}</td><td>{m.tiles||"—"}</td>
  <td><Button disabled={!m.scene} onClick={()=>{setView(m.job_id);dialog.current?.showModal()}}>Xem 3D</Button>
  <label>Số mặt mới <input inputMode="numeric" aria-label={"Số mặt mới cho "+label} value={reduce[m.job_id]??String(Math.max(1000,Math.floor(m.triangles/2)))} onChange={e=>setReduce(v=>({...v,[m.job_id]:e.target.value}))} disabled={busy}/></label>
  <Button disabled={busy||m.triangles<=1000} onClick={()=>void run("Giảm số mặt",async id=>{const r=await desktop.photoModelDecimate(handle,id,m.job_id,parseFaces(reduce[m.job_id]??String(Math.max(1000,Math.floor(m.triangles/2))),m.triangles));if(alive.current)setNotice("Đã tạo phiên bản mới · "+done(r))})}>Giảm mặt</Button>
  <Button disabled={busy} onClick={()=>void run("Xuất mô hình",async id=>{const r=await desktop.photoModelExport(handle,id,m.job_id);if(r&&alive.current)setNotice("Đã xuất "+r)})}>Xuất mô hình</Button>
  <Button disabled={busy} onClick={async()=>{if(!(await uiConfirm(`Xóa ${label}? Tệp đã xuất ra ngoài dự án không bị ảnh hưởng.`,{danger:true,okLabel:"Xóa"})))return;void run("Xóa mô hình",async()=>{await desktop.photoModelDelete(handle,m.job_id)})}}>Xóa</Button></td>
 </tr>})}</tbody></table>}
 <dialog ref={dialog} className="studio-survey-dialog studio-product-dialog" aria-label="Xem mô hình 3D" onClose={()=>setView("")}>
 <header className="studio-survey-header"><strong>Mô hình 3D có texture</strong><span>EPSG:{models.find(m=>m.job_id===view)?.epsg??"—"}</span><button onClick={()=>dialog.current?.close()}>Đóng</button></header>
 <div className="studio-product-viewport">{view&&<ModelView handle={handle} modelId={view}/>}</div>
 </dialog>
 {stage&&<div role="status">{stage} · {progress?<>{STAGES[progress.stage]??"Đang xử lý"}{progress.total>0&&<> <progress aria-label="Tiến độ mô hình" max={progress.total} value={progress.completed}/> {progress.completed}/{progress.total}</>}</>:"Đang xử lý…"}<Button disabled={cancelling} onClick={()=>{if(request.current){setCancelling(true);void desktop.photoModelCancel(handle,request.current).catch(e=>{setCancelling(false);setError(explain(e))})}}}>{cancelling?"Đang hủy…":"Hủy"}</Button></div>}
 {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
 </section>;
}
