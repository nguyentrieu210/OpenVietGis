import {useEffect,useRef,useState} from "react";
import {nativeCad,type CadEditorStatus,type CadVersion,type PersistentAsset,type CadLink,type CadNavigation} from "../platform/desktop";
import CadCanvasPanel from "./CadCanvasPanel";
import CadPreviewPanel from "./CadPreviewPanel";
import CadEnginePanel from "./CadEnginePanel";
import {uiConfirm} from "../ui-dialog";
export default function NativeCadBridgePanel({handle,revision,assets,layer,onChanged}:{handle:string;revision:string;assets:PersistentAsset[];layer:string;onChanged:()=>Promise<void>}){
 const [status,setStatus]=useState<Awaited<ReturnType<typeof nativeCad.status>>>(),[busy,setBusy]=useState(false),[message,setMessage]=useState(""),[editor,setEditor]=useState<CadEditorStatus>();
 const [versions,setVersions]=useState<CadVersion[]>([]);
 const [link,setLink]=useState<CadLink|null>(null),[linkReady,setLinkReady]=useState(false),[autoBusy,setAutoBusy]=useState(false),[autoError,setAutoError]=useState(""),[autoTick,setAutoTick]=useState(0);
 const [editorChecked,setEditorChecked]=useState(false);
 const [drawing,setDrawing]=useState("");
 const cadAssets=assets.filter(a=>a.kind==="cad-native-dwg"||a.kind==="cad-native-dxf");
 const selectedDrawing=cadAssets.some(a=>a.id===drawing)?drawing:cadAssets[0]?.id??"";

 const [sourceEpsg,setSourceEpsg]=useState("4326");
 const crs=()=>{const n=Number(sourceEpsg);if(!Number.isInteger(n)||n<=0||n>999999)throw Error("INVALID_EPSG");return n};
 const [nav,setNav]=useState<CadNavigation>();
 const [history,setHistory]=useState<string[]>([]),[restoreTarget,setRestoreTarget]=useState("");
 const autoLock=useRef(false),paused=useRef<Map<string,string>>(new Map()),linkEpoch=useRef(0);
 useEffect(()=>{let active=true;void nativeCad.versions(handle).then(v=>{if(active)setVersions(v)}).catch(e=>{if(active)setMessage(String(e))});return()=>{active=false}},[handle,revision]);
 const request=useRef<string|null>(null),alive=useRef(true),generation=useRef(0),lock=useRef(false);
 useEffect(()=>{alive.current=true;const g=++generation.current;
  void nativeCad.status().then(s=>{if(alive.current&&g===generation.current)setStatus(s)}).catch(e=>{if(alive.current){setStatusError(String(e));setMessage(String(e))}});
  setEditorChecked(false);void nativeCad.editList(handle).then(s=>{if(alive.current&&g===generation.current){setEditor(s[0]);setEditorChecked(true)}}).catch(e=>{if(alive.current)setMessage(String(e))});
  return()=>{alive.current=false;generation.current++;if(request.current)void nativeCad.cancel(request.current).catch(()=>{})}
 },[handle]);
 useEffect(()=>{
  if(editor?.state!=="editing")return;
  let active=true,timer:ReturnType<typeof setTimeout>;
  const poll=async()=>{try{const s=await nativeCad.editPoll(handle,editor.session);if(!active)return;setEditor(s);if(s.state==="editing")timer=setTimeout(()=>void poll(),1500)}catch(e){if(active)setMessage(String(e))}};
  timer=setTimeout(()=>void poll(),1500);return()=>{active=false;clearTimeout(timer)}
 },[handle,editor?.session,editor?.state]);
 useEffect(()=>{paused.current.clear();setAutoError("")},[handle]);
 useEffect(()=>{setLink(null);setLinkReady(false)},[handle,layer]);
 useEffect(()=>{
  const epoch=++linkEpoch.current;
  if(!layer){setLink(null);setLinkReady(false);return}
  if(busy||editor||!editorChecked||autoLock.current)return;
  setLinkReady(false);
  const check=async()=>{
   try{
    const l=await nativeCad.linkStatus(handle,layer,revision);
    if(epoch!==linkEpoch.current)return;
    setLink(l);setLinkReady(true);
    const h=l?await nativeCad.linkHistory(handle,layer,revision):[];if(epoch!==linkEpoch.current)return;setHistory(h);setNav(l?await nativeCad.linkNavigation(handle,layer,revision):undefined);if(epoch!==linkEpoch.current)return;setRestoreTarget(t=>h.includes(t)&&t!==l?.asset?t:h.at(-2)??"");
    if(lock.current||autoLock.current)return;
    autoLock.current=true;setAutoBusy(true);let changed=false;
    try{
     const r=await nativeCad.reconcileAll(handle,revision,[...paused.current.keys()]);
     changed=r.revision!==revision;
     if(alive.current){
      for(const v of r.results){if(v.error)paused.current.set(v.layer,v.name+": "+v.error)}
      setAutoError([...paused.current.values()].join(" · "));
      const n=r.results.filter(v=>v.direction&&v.direction!=="unchanged").length;
      if(n>0)setMessage("Đã tự đồng bộ "+n+" lớp");
      if(changed)await onChanged();
     }
    }catch(e){if(epoch===linkEpoch.current)setAutoError(String(e))}
    finally{autoLock.current=false;if(alive.current){setAutoBusy(false);if(changed||epoch!==linkEpoch.current)setAutoTick(n=>n+1)}}
   }catch(e){if(epoch===linkEpoch.current){setLinkReady(false);setAutoError(String(e))}}
  };
  const timer=setTimeout(()=>void check(),350);
  return()=>{clearTimeout(timer);linkEpoch.current++}
 },[handle,layer,revision,busy,editor?.session,editorChecked,autoTick]);
 const [usage,setUsage]=useState<Awaited<ReturnType<typeof nativeCad.historyUsage>>>();
 useEffect(()=>{let live=true;setUsage(undefined);void nativeCad.historyUsage(handle,revision).then(r=>{if(live)setUsage(r)}).catch(()=>{});return()=>{live=false}},[handle,revision]);
 const run=async(f:()=>Promise<void>)=>{if(lock.current||autoLock.current)return;lock.current=true;setBusy(true);setMessage("");try{await f()}catch(e){if(alive.current)setMessage(String(e))}finally{lock.current=false;if(alive.current)setBusy(false)}};
 const convert=()=>run(async()=>{if(!status?.available||!(await uiConfirm("Chuyển đổi bản sao DWG/DXF? File gốc không bị thay đổi.")))return;
  const id=crypto.randomUUID();request.current=id;try{const r=await nativeCad.convert(handle,id);if(r&&alive.current)setMessage("Đã xuất "+r.format.toUpperCase()+" · "+r.bytes+" byte · SHA-256 "+r.sha256)}finally{request.current=null}
 });
 const open=()=>run(async()=>{if(!status?.available||editor||!(await uiConfirm("Mở bản sao CAD trong cửa sổ OpenVietCAD riêng. Lưu vào bản sao đang mở trước khi đóng editor; GIS sẽ yêu cầu nơi lưu kết quả.")))return;
  const s=await nativeCad.editOpen(handle);if(s&&alive.current)setEditor(s);
 });
 const openStored=(asset:string)=>run(async()=>{if(editor||!status?.available||!(await uiConfirm("Mở bản sao tài liệu CAD trong dự án?")))return;
  const s=await nativeCad.editProject(handle,asset,revision);if(alive.current)setEditor(s);
 });
 const adopt=()=>run(async()=>{if(!editor||editor.state==="editing"||(!editor.changed&&editor.parent))return;
  if(!(await uiConfirm(editor.state==="recoverable"?"Lưu bản phục hồi chưa được nghiệm thu vào dự án?":"Lưu bản CAD mới vào dự án, giữ bản cha và không gán CRS tự động?")))return;
  const r=await nativeCad.adopt(handle,editor.session,revision,editor.sha256);
  if(alive.current){setEditor(undefined);setMessage("Đã lưu phiên bản CAD "+r.id);await onChanged();}
 });
 const projectDxf=(id:string)=>run(async()=>{const epsg=crs();if(!(await uiConfirm("Xác nhận tọa độ XY bản DXF thực sự thuộc EPSG:"+epsg+"? Dùng phép chuyển đổi có trong registry; không tự nhận diện CRS.")))return;const r=await nativeCad.projectCrs(handle,id,revision,"CAD "+id.slice(0,8),epsg);if(alive.current){setMessage("Đã tạo lớp GIS "+r.count+" đối tượng");await onChanged()}});
 const sync=(asset:string,child:string|null)=>run(async()=>{if(!layer||!(await uiConfirm("Đồng bộ lớp GIS đang chọn với DXF WGS84 POINT/LINE (tối đa 64 thay đổi. Dùng liên kết CAD–GIS để thêm/xóa hai chiều; đồng bộ cũ chỉ hỗ trợ GIS → CAD cập nhật Handle). Xung đột sẽ bị từ chối. Tiếp tục?")))return;
  const r=await nativeCad.syncLayer(handle,layer,asset,child,revision);if(alive.current){setMessage(r.asset?"Tạo phiên bản CAD "+r.asset:"Đã cập nhật "+r.features+" đối tượng");await onChanged()}
 });
 const registerLink=(asset:string)=>run(async()=>{
  if(!layer)return;const epsg=crs();if(!(await uiConfirm("Liên kết lớp GIS đã hội tụ với DXF EPSG:"+epsg+"? Phiên bản nguồn vẫn được lưu.")))return;
  await nativeCad.linkRegisterCrs(handle,layer,asset,revision,false,epsg);await onChanged();
 });
 const autoToggle=()=>run(async()=>{
  if(!link)return;if(!link.automatic&&!(await uiConfirm("Bật đồng bộ tự động cho lớp này trong dự án đang mở? Thêm/xóa entity sẽ tạo phiên bản CAD mới, xung đột sẽ dừng.")))return;
  await nativeCad.linkAutomatic(handle,layer,revision,!link.automatic);paused.current.delete(layer);setAutoError([...paused.current.values()].join(" · "));await onChanged();
 });
 const reconcile=()=>run(async()=>{
  if(!link)return;const r=await nativeCad.linkReconcile(handle,layer,revision,false);
  paused.current.delete(layer);setAutoError([...paused.current.values()].join(" · "));setMessage(r.direction==="unchanged"?"Không có thay đổi": "Đã đồng bộ "+r.direction);await onChanged();
 });
 const restore=()=>run(async()=>{
  if(!link||!restoreTarget||!(await uiConfirm("Khôi phục phiên bản lịch sử thành một bản CAD mới và cập nhật lớp GIS? Có thể thêm hoặc xóa lại entity; lịch sử và bản gốc vẫn được giữ.")))return;
  const r=await nativeCad.linkRestore(handle,layer,restoreTarget,revision);
  paused.current.delete(layer);setAutoError([...paused.current.values()].join(" · "));setMessage("Đã khôi phục phiên bản "+r.asset);await onChanged();
 });
 const step=(redo:boolean)=>run(async()=>{
  if(!link||!(await uiConfirm((redo?"Làm lại":"Hoàn tác")+" phiên bản CAD–GIS? Giữ tất cả bản gốc và tạo phiên bản mới.")))return;
  const r=await nativeCad.linkStep(handle,layer,revision,redo);paused.current.delete(layer);setAutoError([...paused.current.values()].join(" · "));setMessage("Đã tạo phiên bản "+r.asset);await onChanged();
 });
 const save=()=>run(async()=>{if(!editor||editor.state==="editing"||!editor.changed)return;
  if(!(await uiConfirm(editor.state==="recoverable"?"Editor kết thúc bất thường. Xuất bản sao phục hồi chưa được nghiệm thu?":"Xuất bản vẽ đã chỉnh sửa thành file mới?")))return;
  const r=await nativeCad.editSave(handle,editor.session,editor.sha256);if(r&&alive.current){setEditor(undefined);setMessage("Đã lưu bản sao "+r.format.toUpperCase()+" · SHA-256 "+r.sha256)}
 });
 const discard=()=>run(async()=>{if(!editor||editor.state==="editing"||!(await uiConfirm("Bỏ bản sao chỉnh sửa? File gốc vẫn giữ nguyên.",{danger:true,okLabel:"Bỏ phiên"})))return;await nativeCad.editDiscard(handle,editor.session);if(alive.current)setEditor(undefined)});
 const quota=(assets.reduce((n,a)=>n+a.bytes,0)/1048576).toFixed(1);
 // Dock layout: status, drawings (per-drawing commands), CAD–GIS link and editor session as titled sections; limits fold into details.
 // Direct path (owner 18:33): in CAD mode the drawing opens straight in the OpenVietCAD native editor through the
 // existing bridge; the business confirmation and the editor-session save/adopt flow below stay as they are.
 const [statusError,setStatusError]=useState("");
 // The drawing chosen under "Bản vẽ đang làm việc" (newest by default there is the first asset), never a different one.
 const latest=cadAssets.find(a=>a.id===selectedDrawing);
 return <details open className="studio-cad-bridge"><summary>OpenVietCAD native editor</summary>
 <section className="studio-cad-section" aria-label="Mở bản vẽ trong OpenVietCAD"><h3>Mở bản vẽ</h3>
  {!status?(statusError?<p role="alert">Không kiểm tra được OpenVietCAD: {statusError}. Đóng và mở lại dự án để thử lại.</p>:<p role="status" className="studio-hint">Đang kiểm tra OpenVietCAD…</p>)
  :!status.available?<p role="alert">OpenVietCAD chưa có trong bản cài này (thiếu sidecar CAD), nên chưa sửa được bản vẽ. Xem trước, georeference và liên kết CAD–GIS vẫn dùng được; để sửa cần bản cài kèm OpenVietCAD.</p>
  :editor?<p role="status">Bản vẽ đang mở trong OpenVietCAD ({editor.format.toUpperCase()} · {editor.state==="editing"?"đang sửa":editor.changed?"có thay đổi, chờ lưu về dự án":"chưa thay đổi"}). Lưu hoặc bỏ kết quả ở mục Phiên editor bên dưới.</p>
  :<div className="studio-cad-actions">
   {latest&&<button type="button" className="studio-primary" disabled={busy||autoBusy} onClick={()=>openStored(latest.id)}>Mở {latest.kind==="cad-native-dwg"?"DWG":"DXF"} {latest.id.slice(0,8)} trong OpenVietCAD</button>}
   <button type="button" disabled={busy||autoBusy} onClick={()=>open()}>{latest?"Mở bản vẽ khác…":"Chọn bản vẽ DWG/DXF…"}</button>
  </div>}
 </section>
 <section className="studio-cad-section" aria-label="Trạng thái CAD"><h3>Trạng thái</h3>
  <p><span className={"studio-cad-badge"+(status?.available?" ok":"")}>{status?.available?"Có sidecar CAD":"Chưa đóng gói sidecar CAD"}</span> <small className="studio-hint">{status?.source_revision.slice(0,12)}</small></p>
  <p className="studio-hint">Tài nguyên dự án: {assets.length}/32 · {quota} / 2048 MiB. Giữ lịch sử, không tự xóa bản vẽ.</p>{usage&&<p className="studio-hint">Dữ liệu asset thực: {(usage.physical_payload_bytes/1048576).toFixed(2)} MiB · khôi phục dùng chung {usage.aliases} payload · tiết kiệm {(usage.deduplicated_bytes/1048576).toFixed(2)} MiB (quota vẫn tính logic).</p>}
 </section>
 <section className="studio-cad-section" aria-label="Bản vẽ CAD"><h3>Bản vẽ</h3>
  <div className="studio-cad-actions"><button disabled={!status?.available||busy} onClick={()=>void convert()}>Chuyển đổi DWG / DXF</button>{request.current&&busy&&<button onClick={()=>{if(request.current)void nativeCad.cancel(request.current).catch(()=>{})}}>Hủy chuyển đổi</button>}</div>
  {!cadAssets.length&&<p className="studio-hint">Dự án chưa có bản vẽ DWG/DXF đã lưu.</p>}
  {cadAssets.length>0&&<label>Bản vẽ đang làm việc <select aria-label="Chọn bản vẽ CAD" value={selectedDrawing} disabled={busy||autoBusy||!!editor} onChange={e=>setDrawing(e.target.value)}>{cadAssets.map((a,i)=><option key={a.id} value={a.id}>Bản vẽ {i+1} · {a.kind.endsWith("dwg")?"DWG":"DXF"} · {a.id.slice(0,8)}</option>)}</select></label>}
  {cadAssets.filter(a=>a.id===selectedDrawing).map(a=><div key={a.id} className="studio-cad-drawing"><p className="studio-hint">{a.kind.endsWith("dwg")?"DWG":"DXF"} · {a.id.slice(0,8)} · cha: {versions.find(v=>v.asset===a.id)?.parent.slice(0,8)??"gốc"}</p><div className="studio-cad-actions"><button disabled={!status?.available||busy||!!editor} onClick={()=>void openStored(a.id)}>Chỉnh sửa phiên bản</button>{status?.available&&!editor&&<CadEnginePanel handle={handle} asset={a.id} revision={revision} layer={layer} sourceEpsg={link?.asset===a.id?link.source_epsg:Number(sourceEpsg)} onChanged={onChanged} disabled={busy||autoBusy}/>}{a.kind==="cad-native-dxf"&&<button disabled={busy} onClick={()=>void projectDxf(a.id)}>Chiếu DXF → GIS WGS84</button>}</div>{a.kind==="cad-native-dxf"&&!editor&&<><CadCanvasPanel handle={handle} asset={a} revision={revision} onChanged={onChanged}/><CadPreviewPanel handle={handle} asset={a.id} revision={revision} onChanged={onChanged}/><div className="studio-cad-actions">{!link&&linkReady&&layer&&<button disabled={busy||autoBusy} onClick={()=>void registerLink(a.id)}>Liên kết lớp CAD–GIS</button>}<button disabled={busy||autoBusy||!layer||!!link} onClick={()=>void sync(a.id,null)}>Lớp GIS → bản CAD mới</button>{versions.filter(v=>v.parent===a.id).map(v=><button key={v.asset} disabled={busy||autoBusy||!layer||!!link} onClick={()=>void sync(a.id,v.asset)}>CAD {v.asset.slice(0,8)} → lớp GIS</button>)}</div></>}</div>)}
 </section>
 <section className="studio-cad-section" aria-label="Liên kết CAD–GIS"><h3>Liên kết CAD–GIS</h3>
  <label>CRS nguồn DXF (EPSG) <input type="number" min="1" max="999999" value={sourceEpsg} onChange={e=>setSourceEpsg(e.target.value)} disabled={busy||autoBusy}/></label><p className="studio-hint">Chỉ chọn CRS có căn cứ; phép chưa được registry phê duyệt sẽ bị từ chối.</p>
  {link?<div><p>EPSG:{link.source_epsg} · {link.asset.slice(0,8)} · {link.bindings.length} Handle (bao gồm đã xóa) · {link.automatic?"Tự động trong dự án đang mở":"Thủ công"}{nav&&<> · Lịch sử {nav.position}/{nav.length}</>}</p><div className="studio-cad-actions"><button disabled={busy||autoBusy||!linkReady||!!editor} onClick={()=>void autoToggle()}>{link.automatic?"Tắt tự động":"Bật tự động"}</button><button disabled={busy||autoBusy||!linkReady||!!editor} onClick={()=>void reconcile()}>Đồng bộ liên kết ngay</button>{nav&&<><button disabled={busy||autoBusy||!linkReady||!!editor||!nav.undo} onClick={()=>void step(false)}>Undo CAD–GIS</button><button disabled={busy||autoBusy||!linkReady||!!editor||!nav.redo} onClick={()=>void step(true)}>Redo CAD–GIS</button></>}</div>{history.length>1&&<div className="studio-cad-actions"><label>Phiên bản lịch sử <select value={restoreTarget} onChange={e=>setRestoreTarget(e.target.value)}>{history.filter(h=>h!==link.asset).map((h,i)=><option key={h} value={h}>{i+1} · {h.slice(0,8)}</option>)}</select></label><button disabled={busy||autoBusy||!linkReady||!!editor||!restoreTarget} onClick={()=>void restore()}>Khôi phục / hoàn tác phiên bản</button></div>}</div>:<p className="studio-hint">{layer?"Lớp đang chọn chưa liên kết với bản vẽ DXF.":"Chọn một lớp GIS để liên kết hoặc đồng bộ với DXF."}</p>}
  {autoError&&<div role="alert">Lớp tạm dừng: {autoError}. <button disabled={busy||autoBusy||!!editor} onClick={()=>{paused.current.clear();setAutoError("");setAutoTick(n=>n+1)}}>Kiểm tra lại tất cả liên kết</button></div>}
 </section>
 {editor&&<section className="studio-cad-section" aria-label="Phiên editor CAD"><h3>Phiên editor</h3><p>{editor.state==="editing"?"Đang mở editor. Lưu và đóng cửa sổ CAD để nhận kết quả.":editor.state==="recoverable"?"Editor kết thúc bất thường; chỉ xuất phục hồi khi xác nhận.":editor.changed?"Có bản vẽ đã sửa.":"Bản vẽ chưa thay đổi."}</p>
 <div className="studio-cad-actions"><button className="studio-primary" disabled={busy||editor.state==="editing"||(!editor.changed&&!!editor.parent)} onClick={()=>void adopt()}>Lưu phiên bản vào dự án</button>
 <button disabled={busy||editor.state==="editing"||!editor.changed} onClick={()=>void save()}>Lưu bản sao mới</button>
 <button disabled={busy||editor.state==="editing"} onClick={()=>void discard()}>Bỏ phiên chỉnh sửa</button>
 <button disabled={busy} onClick={()=>void run(async()=>setEditor(await nativeCad.editPoll(handle,editor.session)))}>Kiểm tra trạng thái</button></div></section>}
 <details className="studio-cad-help"><summary>Phạm vi editor CAD</summary><p>Editor riêng chỉnh sửa DWG/DXF; GIS quản lý bản sao và xuất kết quả. Không ghi đè file nguồn. Chưa nhúng toàn bộ engine CAD vào bản đồ.</p></details>
 <p role="status">{message}</p></details>
}