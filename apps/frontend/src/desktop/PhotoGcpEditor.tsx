import {ImageMarker} from "../georeference/ImageMarker";
import PhotoReferenceTable from "./PhotoReferenceTable";
import {geographicFrame,reference,validPhotoFrame} from "./photoSurveyBook";
import {defaultForm,draftGcps,georefRequest,supportedGcpCrs} from "./photo/georef";
import {useEffect,useImperativeHandle,useMemo,useRef,useState,type Ref} from "react";
import {desktop,photoGeoref,type GeorefSuggestion,type PhotoCamera,type PhotoSparseReceipt,type PhotoGcpDraft} from "../platform/desktop";
import type {StudioDocumentLifecycle} from "./StudioShell";
type Mark={id:string;role:"control"|"checkpoint";target:[number,number,number];sigma_m:number;images:{view_id:number;pixel:[number,number];sigma_px:number}[]};
export type PhotoMarkReview={openMark:(id:string,role:Mark["role"])=>string};
export default function PhotoGcpEditor({handle,sparse,onDirty,onLifecycle,reviewRef}:{handle:string;sparse:PhotoSparseReceipt;onDirty?:(value:boolean)=>void;onLifecycle?:(api:StudioDocumentLifecycle|null)=>void;reviewRef?:Ref<PhotoMarkReview>}){
 const [cameras,setCameras]=useState<PhotoCamera[]>([]),[view,setView]=useState(0),[url,setUrl]=useState(""),[error,setError]=useState("");
 const [marks,setMarks]=useState<Mark[]>([]),[selected,setSelected]=useState(0),[epsg,setEpsg]=useState(""),[datum,setDatum]=useState("");
 const [threshold,setThreshold]=useState("0.1");
 const [suggested,setSuggested]=useState<GeorefSuggestion[]>([]),[suggesting,setSuggesting]=useState(false);
 const [loaded,setLoaded]=useState(false),[saving,setSaving]=useState(false),[saved,setSaved]=useState(""),[draftStatus,setDraftStatus]=useState("");
 const draft:PhotoGcpDraft={version:1,model_sha256:sparse.model_sha256,epsg,datum,threshold,marks:marks.map(m=>({...m,target:m.target.map(n=>Number.isFinite(n)?n:null) as [number|null,number|null,number|null],sigma_m:Number.isFinite(m.sigma_m)?m.sigma_m:null}))};
 const serialize=(d:PhotoGcpDraft)=>JSON.stringify({version:d.version,model_sha256:d.model_sha256,epsg:d.epsg,datum:d.datum,threshold:d.threshold,marks:d.marks.map(m=>({id:m.id,role:m.role,target:m.target,sigma_m:m.sigma_m,images:m.images.map(i=>({view_id:i.view_id,pixel:i.pixel,sigma_px:i.sigma_px}))}))});
 const serialized=serialize(draft);
 const dirty=loaded&&serialized!==saved;
 useEffect(()=>{onDirty?.(dirty||saving);return()=>onDirty?.(false)},[dirty,saving,onDirty]);
 useEffect(()=>{let live=true;setLoaded(false);setDraftStatus("Đang đọc bản nháp…");
  desktop.photoGcpDraft(handle,sparse.job_id).then(d=>{if(!live)return;
   const initial:PhotoGcpDraft=d??{version:1,model_sha256:sparse.model_sha256,epsg:"",datum:"",threshold:"0.1",marks:[]};
   if(initial.model_sha256!==sparse.model_sha256)throw Error("Bản nháp không khớp mô hình");
   setEpsg(initial.epsg);setDatum(initial.datum);setThreshold(initial.threshold);
   setMarks(initial.marks.map(m=>({...m,target:m.target.map(n=>n??NaN) as Mark["target"],sigma_m:m.sigma_m??NaN})));
   setSaved(serialize(initial));
  setLoaded(true);setDraftStatus(d?"Đã khôi phục bản nháp":"Chưa có bản nháp");
  }).catch(e=>{if(live){setError(String(e));setDraftStatus("Không đọc được bản nháp; không ghi đè")}});return()=>{live=false};
 },[handle,sparse.job_id,sparse.model_sha256]);
 const saveDraft=async()=>{if(!loaded||saving)return false;setSaving(true);setError("");try{await desktop.photoSaveGcpDraft(handle,sparse.job_id,draft);setSaved(serialized);setDraftStatus("Đã lưu bản nháp vào dự án");return true}catch(e){setError(String(e));return false}finally{setSaving(false)}};
 const restoreSaved=()=>{if(!loaded||saving)return;const d=JSON.parse(saved) as PhotoGcpDraft;setEpsg(d.epsg);setDatum(d.datum);setThreshold(d.threshold);setMarks(d.marks.map(m=>({...m,target:m.target.map(n=>n??NaN) as Mark["target"],sigma_m:m.sigma_m??NaN})));setSelected(0);setDraftStatus("Đã trở về bản nháp đã lưu")};
 const discardDraft=()=>{if(!dirty||!window.confirm("Bỏ các thay đổi GCP chưa lưu?"))return;restoreSaved()};
 useEffect(()=>{onLifecycle?.({save:async()=>!dirty||await saveDraft(),discard:()=>{if(dirty)restoreSaved()}});return()=>onLifecycle?.(null)},[onLifecycle,dirty,loaded,saving,serialized,saved]);
 const dialog=useRef<HTMLDialogElement>(null);
 const [zoom,setZoom]=useState(1),[query,setQuery]=useState("");
 const [observedOnly,setObservedOnly]=useState(false);
 const mark=marks[selected];
 const camera=cameras.find(c=>c.id===view);
 const obs=mark?.images.find(image=>image.view_id===view);
 // Suggested pixel for the selected point on this image, from the model (never auto-placed).
 const hints=suggested.find(s=>s.id===mark?.id)?.images??[];
 const hint=obs?undefined:hints.find(i=>i.view_id===view);
 const observed=new Set(mark?.images.map(image=>image.view_id));
 const visible=cameras.filter(c=>c.name.toLowerCase().includes(query.toLowerCase())&&(!observedOnly||observed.has(c.id)));
 const index=visible.findIndex(c=>c.id===view);
 const choose=(id:number)=>{if(id!==view){setUrl("");setView(id)}setZoom(1)};
 const step=(delta:number)=>{const next=visible[index+delta];if(next)choose(next.id)};
 useEffect(()=>{let live=true;desktop.photoCameras(handle,sparse.job_id).then(v=>{if(live){setCameras(v);setView(v[0]?.id??0)}}).catch(e=>{if(live)setError(String(e))});return()=>{live=false}},[handle,sparse.job_id]);
 useEffect(()=>{let live=true;let object="";setUrl("");if(view)desktop.photoCameraImage(handle,sparse.job_id,view).then(b=>{if(live){object=URL.createObjectURL(new Blob([new Uint8Array(b)],{type:"image/jpeg"}));setUrl(object)}}).catch(e=>{if(live)setError(String(e))});return()=>{live=false;if(object)URL.revokeObjectURL(object)}},[handle,sparse.job_id,view]);

 const update=(patch:Partial<Mark>)=>setMarks(v=>v.map((m,i)=>i===selected?{...m,...patch}:m));
 const suggest=async()=>{
  if(!supportedGcpCrs(epsg)){setError("Chọn hệ tọa độ GCP được hỗ trợ (UTM, VN-2000 hoặc WGS 84) trước khi tính gợi ý.");return}
  setSuggesting(true);setError("");
  try{
   const s=await photoGeoref.suggest(handle,sparse.job_id,georefRequest(defaultForm(Number(epsg)),draftGcps(draft.marks).gcps));
   setSuggested(s);
   const n=s.find(v=>v.id===mark?.id)?.images.length??0;
   setDraftStatus(mark?"Có "+n+" ảnh gợi ý cho "+mark.id+". Chọn dấu gợi ý rồi chỉnh bằng phím mũi tên.":"Đã tính gợi ý.");
  }catch(e){setError(String(e))}finally{setSuggesting(false)}
 };
 const place=(x:number,y:number)=>{
  if(!loaded||saving||!camera||!mark)return;
  const pixel:[number,number]=[Math.max(0,Math.min(camera.width-1,x)),Math.max(0,Math.min(camera.height-1,y))];
  const images=obs?mark.images.map(image=>image.view_id===view?{...image,pixel}:image):[...mark.images,{view_id:view,pixel,sigma_px:1}];
  update({images});
 };
 const removeObservation=()=>{
  if(obs&&mark&&window.confirm("Bỏ vị trí của "+mark.id+" trên "+camera?.name+"?")){
   update({images:mark.images.filter(image=>image.view_id!==view)});
   setObservedOnly(false);
  }
 };
 const [review,setReview]=useState(false);
 const markerSelect=useRef<HTMLSelectElement>(null);
 useImperativeHandle(reviewRef,()=>({openMark(id,role){
  if(!loaded||saving)return "Chưa thể mở mốc. "+draftStatus;
  const matches=marks.filter(m=>m.id===id);
  if(!matches.length)return "Bản nháp hiện tại không có mốc "+id+". Kiểm tra mã trong sổ mốc đã dùng để căn chỉnh.";
  if(matches.length>1)return "Mã "+id+" bị trùng trong bản nháp. Mở trình xem GCP để kiểm tra các mã.";
  const point=matches[0];
  if(point.role!==role)return "Mốc "+id+" hiện là "+(point.role==="control"?"điểm khống chế":"điểm kiểm tra độc lập")+" trong bản nháp. Kiểm tra vai trò trong sổ mốc.";
  const measured=cameras.find(c=>point.images.some(i=>i.view_id===c.id));
  if(!measured&&point.images.length)return "Chưa mở được ảnh đã đánh dấu của "+id+". Kiểm tra danh sách ảnh trong trình xem GCP.";
  setSelected(marks.indexOf(point));setQuery("");setObservedOnly(!!measured);
  if(measured)choose(measured.id);
  dialog.current?.showModal();markerSelect.current?.focus();
  return "";
 }}));
 const issues=useMemo(()=>{
 const result:{message:string;index?:number;cameraId?:number}[]=[];
 const cameraById=new Map(cameras.map(c=>[c.id,c]));
 let count=0;
 const ids=new Set<string>();
 const controls=marks.filter(m=>m.role==="control").length;
 const checks=marks.length-controls;
 if(controls<3)result.push({message:"Cần thêm "+(3-controls)+" điểm khống chế."});
 if(checks<3)result.push({message:"Cần thêm "+(3-checks)+" điểm kiểm tra độc lập."});
 if(!validPhotoFrame(epsg,datum))result.push({message:"Kiểm tra mã EPSG UTM và tên mốc cao độ."});
 if(!(Number(threshold)>0&&Number(threshold)<=10))result.push({message:"Nhập ngưỡng lớn hơn 0 và tối đa 10 m."});
 marks.forEach((m,index)=>{
  const name=m.id||"Điểm "+(index+1);
  try{reference(m.id,m.role,...m.target,m.sigma_m,name,geographicFrame(epsg))}catch(e){result.push({message:(e as Error).message,index});}
  if(ids.has(m.id))result.push({message:name+" · Trùng mã điểm.",index});
  ids.add(m.id);
  if(m.images.length<3){
   const candidate=cameras.find(c=>!m.images.some(image=>image.view_id===c.id));
   result.push({message:name+" · Cần đánh dấu thêm "+(3-m.images.length)+" ảnh.",index,cameraId:candidate?.id});
  }
  if(m.images.length>64)result.push({message:name+" · Chọn tối đa 64 ảnh.",index});
  count+=m.images.length;
  const seen=new Set<number>();
  for(const obs of m.images){
   const camera=cameraById.get(obs.view_id),[x,y]=obs.pixel;
   if(!camera||seen.has(obs.view_id)||!(x>=0&&x<camera.width&&y>=0&&y<camera.height)||!Number.isFinite(obs.sigma_px)||obs.sigma_px<=0){
    result.push({message:name+" · Kiểm tra phép đo trên ảnh "+(camera?.name??obs.view_id)+".",index,cameraId:camera?.id});
    break;
   }
   seen.add(obs.view_id);
  }
 });
 if(count>16384)result.push({message:"Mô hình vượt giới hạn 16.384 phép đo ảnh."});
 return result;
 },[marks,cameras,epsg,datum,threshold]);
 const save=()=>{
  const t=Number(threshold),code=Number(epsg);
  setReview(true);
  if(issues.length)return;
  const json={version:1,model_sha256:sparse.model_sha256,epsg:code,vertical_datum:datum.trim(),max_control_residual_m:t,max_xy_rmse_m:t,max_z_rmse_m:t,max_check_3d_m:t,marks};
  const blob=new Blob([JSON.stringify(json)],{type:"application/json"});
  if(blob.size>2*1024*1024){setError("Tệp GCP vượt 2 MiB. Giảm số phép đo trước khi xuất.");return;}
  setError("");const object=URL.createObjectURL(blob);const a=document.createElement("a");a.href=object;a.download="gcp-"+sparse.job_id.slice(0,8)+".json";a.click();setTimeout(()=>URL.revokeObjectURL(object),1000);
 };
 return <><button type="button" onClick={()=>dialog.current?.showModal()}>Mở trình xem ảnh và GCP</button>
 <dialog ref={dialog} className="studio-survey-dialog" aria-label="Trình xem ảnh khảo sát">
 <header className="studio-survey-header"><strong>Ảnh khảo sát · GCP</strong><span>{cameras.length} ảnh đã tái dựng · {dirty?"Chưa lưu":draftStatus}</span><button disabled={!loaded||saving||!dirty} onClick={()=>void saveDraft()}>{saving?"Đang lưu…":"Lưu bản nháp"}</button><button disabled={!loaded||saving||!dirty} onClick={discardDraft}>Bỏ thay đổi</button><button onClick={()=>dialog.current?.close()}>Đóng</button></header>
 <div className="studio-survey-body"><aside className="studio-survey-list"><h3>Ảnh khảo sát</h3><input aria-label="Tìm tên ảnh" placeholder="Tìm ảnh…" value={query} onChange={e=>setQuery(e.target.value)}/><label className="studio-observed-filter"><input type="checkbox" disabled={!mark} checked={observedOnly} onChange={e=>setObservedOnly(e.target.checked)}/> Chỉ ảnh đã đánh dấu {mark?.id}</label><div className="studio-survey-camera-list">{!visible.length&&<p>Không có ảnh phù hợp.</p>}{visible.map(c=><button key={c.id} aria-pressed={c.id===view} onClick={()=>choose(c.id)}><strong>{c.name}</strong><small>{observed.has(c.id)?"✓ "+mark?.id+" · ":hints.some(i=>i.view_id===c.id)?"Gợi ý "+mark?.id+" · ":""}{c.width} × {c.height} px</small></button>)}</div></aside>
 <div className="studio-survey-image"><div className="studio-survey-tools" role="toolbar" aria-label="Điều hướng ảnh"><button disabled={index<=0} onClick={()=>step(-1)}>Ảnh trước</button><button disabled={!visible.length||index>=visible.length-1} onClick={()=>step(1)}>Ảnh sau</button><button disabled={zoom<=1} onClick={()=>setZoom(v=>Math.max(1,v/1.5))}>Thu nhỏ</button><button disabled={zoom>=8} onClick={()=>setZoom(v=>Math.min(8,v*1.5))}>Phóng to</button><button onClick={()=>setZoom(1)}>Vừa chiều rộng</button><span>{Math.round(zoom*100)}% · {camera?.name??"Chưa chọn ảnh"}</span></div>
 <div className="studio-survey-canvas">
 {url&&camera&&<div className="studio-survey-frame" style={{width:zoom*100+"%"}}><img src={url} alt="Ảnh đã khử méo" style={{display:"block",width:"100%",height:"auto",cursor:mark?"crosshair":"default"}} onClick={e=>{if(!loaded||saving||!mark||!e.currentTarget.complete||e.currentTarget.naturalWidth<1)return;const r=e.currentTarget.getBoundingClientRect();if(!r.width||!r.height)return;place((e.clientX-r.left)*camera.width/r.width,(e.clientY-r.top)*camera.height/r.height)}}/>
 {marks.map((point,i)=>{
  const picked=point.images.find(image=>image.view_id===view);if(!picked)return null;
  const role=point.role==="control"?"Khống chế":"Kiểm tra độc lập";
  return <ImageMarker key={i} label={point.id} name={role+" "+point.id+" trên ảnh"} active={selected===i}
   disabled={!loaded||saving} left={picked.pixel[0]/camera.width*100} top={picked.pixel[1]/camera.height*100}
   select={()=>setSelected(i)} nudge={(dx,dy)=>place(picked.pixel[0]+dx,picked.pixel[1]+dy)}/>;
 })}{hint&&<button type="button" className="studio-suggested-mark" disabled={!loaded||saving} style={{left:hint.pixel[0]/camera.width*100+"%",top:hint.pixel[1]/camera.height*100+"%"}} aria-label={"Vị trí gợi ý của "+mark?.id+": chọn để đặt dấu"} onClick={()=>place(hint.pixel[0],hint.pixel[1])}>+</button>}</div>}
{!url&&<p role="status">Chọn ảnh đã tái dựng để xem.</p>}</div></div>
 <aside className="studio-survey-control"><h3>Điểm đo trên ảnh</h3><fieldset disabled={!loaded||saving} className="studio-gcp-fields"> <p>Chọn một điểm rồi đánh dấu cùng vị trí trên ít nhất 3 ảnh.</p><details><summary>Hệ tọa độ và ngưỡng kiểm tra</summary>
 <p>Nhập mã WGS 84 / UTM và mốc cao độ ghi trong sổ đo. Nếu sổ dùng hệ cục bộ, cần chuyển tọa độ sang hệ UTM đã xác định trước khi nhập.</p>
 <label>EPSG <input inputMode="numeric" value={epsg} onChange={e=>setEpsg(e.target.value)}/></label> <label>Datum cao độ <input value={datum} onChange={e=>setDatum(e.target.value)}/></label>
 <label>Ngưỡng kiểm tra (m) <input type="number" min="0.001" step="0.01" value={threshold} onChange={e=>setThreshold(e.target.value)}/></label>
 </details>
 <PhotoReferenceTable marks={marks} epsg={epsg} datum={datum} apply={rows=>{
  const imported=new Map(rows.map(r=>[r.id,r]));
  const merged=marks.map(m=>{const row=imported.get(m.id);imported.delete(m.id);return row?{...m,...row}:m});
  merged.push(...Array.from(imported.values(),r=>({...r,images:[]})));
  setMarks(merged);setSelected(merged.findIndex(m=>m.id===rows[0].id));setObservedOnly(false);
 }}/>
 <button type="button" disabled={suggesting||!marks.length} onClick={()=>void suggest()}>{suggesting?"Đang tính gợi ý…":"Gợi ý vị trí trên ảnh"}</button>
 <button disabled={marks.length>=512} onClick={()=>{let n=marks.length+1;while(marks.some(m=>m.id==="P"+n))n++;setSelected(marks.length);setObservedOnly(false);setMarks(v=>[...v,{id:"P"+n,role:"control",target:[NaN,NaN,NaN],sigma_m:0.03,images:[]}])}}>Thêm điểm</button>
 <select ref={markerSelect} aria-label="Điểm đang sửa" value={selected} onChange={e=>setSelected(Number(e.target.value))}>{marks.map((m,i)=><option key={i} value={i}>{m.id} · {m.images.length} ảnh</option>)}</select>
 {mark&&<div><section className="studio-photo-observation" aria-label="Phép đo trên ảnh">
 <strong>{mark.id} · {mark.role==="control"?"Khống chế":"Kiểm tra độc lập"}</strong>
 <span>{mark.images.length} ảnh đã đánh dấu{mark.images.length<3?" · Cần thêm "+(3-mark.images.length)+" ảnh":""}</span>
 {obs?<><output aria-label="Vị trí trên ảnh">X {obs.pixel[0].toFixed(2)} · Y {obs.pixel[1].toFixed(2)} px</output>
 <small>Chọn dấu trên ảnh. Dùng phím mũi tên để dịch 1 px, giữ Shift để dịch 10 px.</small>
 <button type="button" onClick={removeObservation}>Bỏ dấu trên ảnh này</button></>:
 <button type="button" disabled={!url||!camera} onClick={()=>{if(camera)place((camera.width-1)/2,(camera.height-1)/2)}}>Đặt dấu tại tâm ảnh</button>}{!obs&&hint&&<button type="button" onClick={()=>place(hint.pixel[0],hint.pixel[1])}>Đặt dấu tại vị trí gợi ý</button>}
 </section><label>ID <input value={mark.id} onChange={e=>update({id:e.target.value})}/></label><label>Vai trò <select value={mark.role} onChange={e=>update({role:e.target.value as Mark["role"]})}><option value="control">Khống chế</option><option value="checkpoint">Kiểm tra độc lập</option></select></label>
 {(["E","N","Z"] as const).map((k,i)=><label key={k}>{k} <input type="number" step="any" value={Number.isFinite(mark.target[i])?mark.target[i]:""} onChange={e=>{const t=[...mark.target] as Mark["target"];t[i]=e.target.value===""?NaN:Number(e.target.value);update({target:t})}}/></label>)}
 <label>Sigma (m) <input type="number" step="0.01" value={mark.sigma_m} onChange={e=>update({sigma_m:Number(e.target.value)})}/></label>
 <button onClick={()=>{if(!window.confirm("Xóa điểm "+mark.id+" và các vị trí đã đánh dấu trên ảnh?"))return;setMarks(v=>v.filter((_,i)=>i!==selected));setSelected(0);setObservedOnly(false)}}>Xóa điểm</button>
 </div>}
 <button disabled={!marks.length} onClick={save}>Xuất JSON GCP</button>
 {review&&issues.length>0&&<section aria-label="Kiểm tra trước khi xuất"><strong>Chưa thể xuất GCP</strong><ul>{issues.map(({message,index,cameraId},i)=><li key={i}>{index===undefined?message:<button type="button" onClick={()=>{
  setSelected(index);setObservedOnly(false);
  if(cameraId!==undefined){
   const target=cameras.find(c=>c.id===cameraId);
   if(target&&!target.name.toLowerCase().includes(query.toLowerCase()))setQuery("");
   choose(cameraId);
  }
  markerSelect.current?.focus();
 }}>{message}</button>}</li>)}</ul></section>}
 </fieldset><p role="status">{draftStatus}</p>{error&&<p role="alert">{error}</p>}</aside></div></dialog></>;
}
