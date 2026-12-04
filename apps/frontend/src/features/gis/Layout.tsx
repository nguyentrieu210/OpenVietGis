import {useEffect, useRef, useState} from "react";
import {listPrintLayouts, createPrintLayout, previewPrintExport, exportPrintLayout, printExportDownloadUrl, listPrintExports,
  type PrintLayout, type PrintExportPreview, type PrintExport} from "../../../../../packages/client-sdk/src/platform";
import {loadCsrfToken} from "../../project-data";
import {useGis, errorText} from "./context";
import {LayoutTemplates} from "./LayoutTemplates";

export function Layout() {
  const {access}=useGis();
  return access.full ? <PrintLayouts/> : <p>Bố cục in cần quyền đọc toàn dự án.</p>;
}
function PrintLayouts() {
  const {project:{organization_id:org,id:pid},client,access,surface,mapDraft,entries,printSettings,printInFlight:lock}=useGis();
  const [layouts,setLayouts]=useState<PrintLayout[]>([]);
  const [exports,setExports]=useState<PrintExport[]>([]);
  const [settings,setSettings]=useState(()=>printSettings.current);
  const {id,title,paper,orientation,format,dpi,coverage,ids}=settings;
  const change=(patch:Partial<typeof settings>)=>{
    const next={...settings,...patch};
    printSettings.current=next;setSettings(next);setPreview(null);
  };
  const [preview,setPreview]=useState<PrintExportPreview | null>(null);
  const [error,setError]=useState("");
  const [busy,setBusy]=useState(false);
  const [decorations,setDecorations]=useState({show_north_arrow:true,show_scale_bar:true,show_legend:true});
  const [revision,setRevision]=useState(0);
  const live=useRef(false);
  useEffect(()=>{
    let active=true;live.current=true;
    Promise.all([listPrintLayouts(client,org,pid),listPrintExports(client,org,pid)]).then(([l,e])=>{
      if(active){setLayouts(l.items);setExports(e.items);}
    }).catch(e=>{if(active)setError(errorText(e));});
    return ()=>{active=false;live.current=false;};
  },[client,org,pid,revision]);
  const visible=[...mapDraft.references].filter(r=>r.visible);
  const printable=visible.length>0 && visible.length<=20 && visible.every(r=>entries.get(r.layer_id)?.canDisplay);
  const layout=layouts.find(l=>l.id===id);
  const featureIds=ids.split(/\r?\n/).map(s=>s.trim()).filter(Boolean);
  const validAtlas=!coverage || (!!layout?.layer_ids.includes(coverage) && format==="pdf" && dpi===150 && featureIds.length<=16 &&
    new Set(featureIds).size===featureIds.length && featureIds.every(fid=>new TextEncoder().encode(fid).length<=128));
  const atlas=coverage ? {coverage_layer_id:coverage,...(featureIds.length ? {feature_ids:featureIds} : {})} : undefined;
  async function action(kind:"create"|"preview"|"export") {
    if(lock.current || !access.full || (kind==="create" ? !access.write : !layout || !validAtlas))return;
    lock.current=true;setBusy(true);setError("");
    try {
      const csrf=await loadCsrfToken(client);
      if(!live.current)return;
      if(kind==="create"){
        const bounds=surface.current?.getBounds();
        if(!bounds || !printable || !title.trim())throw Error("Kiểm tra tên, phạm vi và 1–20 lớp hiển thị.");
        const l=await createPrintLayout(client,org,pid,{name:title.trim(),title:title.trim(),crs_code:4326,paper_size:paper,orientation,
          layer_ids:visible.map(r=>r.layer_id),extent:{min_x:bounds.getWest(),min_y:bounds.getSouth(),max_x:bounds.getEast(),max_y:bounds.getNorth()},
          attribution:"OpenVietGIS",...decorations},csrf);
        if(!l.id)throw Error("Thiếu mã bố cục.");
        change({id:l.id,coverage:"",ids:""});setRevision(r=>r+1);
      }else if(kind==="preview"){
        setPreview(null);
        const p=await previewPrintExport(client,org,pid,id,{output_format:format,dpi,atlas},csrf);
        const m=p.revision_manifest;
        if(m.layout_id!==id || m.output_format!==format || m.dpi!==dpi || !p.revision_fingerprint ||
          (m.atlas?.coverage_layer_id ?? "")!==coverage)throw Error("Phiếu xem trước không khớp.");
        setPreview(p);
      }else if(preview){
        setPreview(null);
        const result=await exportPrintLayout(client,org,pid,id,{output_format:format,dpi,atlas,expected_revision_fingerprint:preview.revision_fingerprint},csrf);
        if(result.layout_id!==id || result.output_format!==format || result.dpi!==dpi || !result.id || !result.byte_size)
          throw Error("Kết quả in không khớp.");
        setRevision(r=>r+1);
      }
    }catch(e){setError(errorText(e));}finally{lock.current=false;setBusy(false);}
  }
  return <><fieldset disabled={busy || !access.write}><legend>Tạo mẫu in từ vùng nhìn · EPSG:4326</legend>
    <label>Tên bản in<input maxLength={120} value={title} onChange={e=>change({title:e.target.value})}/></label>
    <label>Khổ giấy<select value={paper} onChange={e=>change({paper:e.target.value})}><option>A4</option><option>A3</option></select></label>
    <label>Hướng giấy<select value={orientation} onChange={e=>change({orientation:e.target.value})}><option value="landscape">Ngang</option><option value="portrait">Dọc</option></select></label>
    {([["show_legend","Chú giải"],["show_scale_bar","Thước tỷ lệ"],["show_north_arrow","Mũi tên Bắc"]] as const).map(([key,label])=>
      <label key={key}><input type="checkbox" checked={decorations[key]} onChange={e=>setDecorations({...decorations,[key]:e.target.checked})}/>{label}</label>)}
    <button disabled={!title.trim() || !printable || !surface.current} onClick={()=>void action("create")}>Tạo mẫu · {visible.length} lớp</button>
    </fieldset><fieldset disabled={busy}><legend>Xuất mẫu in máy chủ</legend>
    <label>Mẫu<select value={id} onChange={e=>change({id:e.target.value,coverage:"",ids:""})}><option value="">Chọn mẫu</option>{layouts.map(l=><option key={l.id} value={l.id}>{l.name} · {l.paper_size}</option>)}</select></label>
    <label>Định dạng<select value={format} disabled={!!coverage} onChange={e=>change({format:e.target.value==="png"?"png":"pdf"})}><option value="pdf">PDF</option><option value="png">PNG</option></select></label>
    <label>DPI<select value={dpi} disabled={!!coverage} onChange={e=>change({dpi:e.target.value==="300"?300:150})}><option>150</option><option>300</option></select></label>
    {layout && <label>Lớp chia trang atlas<select value={coverage} onChange={e=>change({coverage:e.target.value,ids:"",format:"pdf",dpi:150})}>
      <option value="">In một trang</option>{layout.layer_ids.map(l=><option key={l} value={l}>{entries.get(l)?.layer.name ?? l}</option>)}</select></label>}
    {coverage && <label>FID · mỗi dòng một mã, tối đa 16. Để trống để in cả lớp.<textarea value={ids} rows={3} maxLength={4096} onChange={e=>change({ids:e.target.value})}/></label>}
    <button disabled={!layout || !validAtlas} onClick={()=>void action("preview")}>Xem trước thông số</button>
    {preview && <><p>{preview.revision_manifest.pixel_width} × {preview.revision_manifest.pixel_height} px · 1/{preview.revision_manifest.scale_denominator} · EPSG:{preview.revision_manifest.crs_code}</p>
      {preview.revision_manifest.atlas && <p>{preview.revision_manifest.atlas.page_count} trang atlas</p>}
      <small>{preview.revision_fingerprint}</small><button onClick={()=>void action("export")}>Xác nhận xuất {format.toUpperCase()}</button></>}
    </fieldset><LayoutTemplates/>
    <button disabled={busy} onClick={()=>setRevision(n=>n+1)}>Làm mới danh sách bản in</button>
    {error && <p role="alert">{error}</p>}<ul>{exports.filter(e=>!id || e.layout_id===id).map(e=><li key={e.id}>
      <a href={printExportDownloadUrl(org,pid,e.id)} download>{e.output_format.toUpperCase()} · {e.dpi} DPI · {e.byte_size} B · {e.created_at}</a></li>)}</ul></>;
}
