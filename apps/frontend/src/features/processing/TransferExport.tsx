import {useLayoutEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {previewExport, type ExportPreviewInput, type TransferFormat} from "../../../../../packages/client-sdk/src/transfers";
import {validateBinaryPreview, type BinaryPlan} from "../../../../web-next/src/transfer/binary-export";
import type {SpatialLayer} from "../../project-data";
import {TransferDisclosures} from "./TransferImport";
import type {TransferTools} from "./TransferPanel";
import {exportable, transferCrs} from "./TransferReceipt";
import {downloadIntegrationLayerExport,getIntegrationHubAdapterProfile} from "../../../../../packages/client-sdk/src/integration-hub";
import {verifyExport,safeTransferName} from "../../../../web-next/src/transfer/transfer-verification";
import {dxfLayerPin} from "./dxf-export";
import {loadProcessingAccess} from "./processing-access";
import {useGis} from "../gis/context";

const formats:Record<TransferFormat,string> = {geojson:"GeoJSON", geopackage:"GeoPackage", shapefile_zip:"Shapefile ZIP"};

export function TransferExport({layers,activeLayerId,...tools}:TransferTools & {layers:readonly SpatialLayer[]; activeLayerId:string|null}) {
  const [chosen,setChosen] = useState<string|null>(null);
  const eligible = layers.filter(l => exportable(l,tools.org,tools.pid));
  const layer = eligible.find(l => l.id === (chosen ?? activeLayerId));
  return <>
    <label>{tools.t("Lớp xuất","Export layer")}<select value={layer?.id ?? ""} onChange={e => setChosen(e.target.value)}>
      <option value="">—</option>{eligible.map(l => <option key={l.id} value={l.id}>{l.name}</option>)}</select></label>
    {layer && <ExportForm key={JSON.stringify([layer.id,layer.source_id,layer.source.content_revision,layer.source.schema_revision,layer.source.stored_crs?.code,layer.source.feature_count])}
      layer={layer} {...tools}/>}
  </>;
}

function ExportForm({client,pid,org,t,layer,busy,run,submit}:TransferTools & {layer:SpatialLayer}) {
  const {accountId}=useGis();
  const [allowGeometryOnly,setAllowGeometryOnly]=useState(false);
  const [dxfReceipt,setDxfReceipt]=useState("");
  const [format,setFormat] = useState<TransferFormat>("geopackage");
  const [target,setTarget] = useState<number>(layer.source.stored_crs?.code ?? 4326);
  const [plan,setPlan] = useState<BinaryPlan|null>(null), [approved,setApproved] = useState<string[]>([]);
  const mounted = useRef(false);
  useLayoutEffect(() => {mounted.current = true; return () => {mounted.current = false;};},[]);
  function reset() {setPlan(null); setApproved([]);}
  function downloadDxf() {
    if(!allowGeometryOnly)return;
    setDxfReceipt("");
    run(false,async alive=>{
      const profile=()=>getIntegrationHubAdapterProfile(client,org,pid,"autocad");
      const pin=dxfLayerPin(await profile(),layer,org,pid);
      if(!alive() || !mounted.current)return;
      if(!pin)throw Error(t("Lớp chưa đủ quyền hoặc revision để xuất DXF.","DXF permission or layer revision changed."));
      const result=await downloadIntegrationLayerExport(client,org,pid,"autocad",layer.id,"dxf");
      await verifyExport(pin,result);
      if(result.contentType.split(";")[0]!=="application/dxf" || !result.attributeLoss || !result.blob.size ||
        !result.featureCount || result.featureCount>50000 || !/\.dxf$/i.test(result.filename))
        throw Error(t("Tệp hoặc biên nhận DXF không khớp.","Unexpected DXF file or receipt."));
      const [fresh,rights]=await Promise.all([profile(),loadProcessingAccess(client,org,pid,accountId)]);
      if(!alive() || !mounted.current)return;
      if(!rights.canRead || !rights.unrestricted || !dxfLayerPin(fresh,layer,org,pid))
        throw Error(t("Quyền hoặc revision đã thay đổi.","Access or source revision changed."));
      const url=URL.createObjectURL(result.blob),a=document.createElement("a");
      a.href=url;a.download=safeTransferName(result.filename,new Set());a.click();setTimeout(()=>URL.revokeObjectURL(url),1000);
      setDxfReceipt(result.featureCount+" · "+result.crs+" · SHA-256 "+result.sha256);
    });
  }
  function preview() {
    reset();
    const input:ExportPreviewInput = {layer_id:layer.id,content_revision:layer.source.content_revision,
      schema_revision:layer.source.schema_revision, output_format:format, output_crs:target};
    run(false,async alive => {
      if (!mounted.current) return;
      const result = await previewExport(client,org,pid,input);
      if (!alive() || !mounted.current) return;
      const verified = validateBinaryPreview(input,layer.source_id,layer.source.feature_count,result);
      if (verified.source_crs !== layer.source.stored_crs?.code) throw Error(t("CRS nguồn đã thay đổi.","Source CRS changed."));
      setPlan({input,preview:verified,op:crypto.randomUUID()});
    });
  }
  function confirm() {
    if (!plan || plan.preview.disclosures.some(d => d.requires_approval && !approved.includes(d.code))) return;
    run(false,async alive => {
      if (!mounted.current) return;
      await submit({kind:"export",body:{...plan.input,operation_id:plan.op,preview_fingerprint:plan.preview.preview_fingerprint,approved_disclosures:approved}},alive);
      if (alive() && mounted.current) reset();
    });
  }
  return <>
    <p>{t("Toàn bộ lớp","Entire layer")} · {layer.source.feature_count ?? "—"} {t("đối tượng","features")} · EPSG:{layer.source.stored_crs?.code ?? "—"}</p>
    <label>{t("Định dạng","Format")}<select value={format} onChange={e => {
      const next = e.target.value as TransferFormat;
      setFormat(next); setTarget(next === "geojson" ? 4326 : layer.source.stored_crs?.code ?? 4326); reset();
    }}>{Object.entries(formats).map(([id,title]) => <option value={id} key={id}>{title}</option>)}</select></label>
    <label>{t("CRS xuất","Output CRS")}<select value={target} disabled={format === "geojson"} onChange={e => {setTarget(Number(e.target.value)); reset();}}>
      {transferCrs.map(c => <option key={c} value={c}>EPSG:{c}</option>)}</select></label>
    <Button size="small" disabled={busy || !layer.source.stored_crs || layer.source.feature_count == null || !transferCrs.some(c => c === target)} onClick={preview}>
      {t("Xem trước chuyển đổi","Preview conversion")}</Button>
    <details><summary>{t("Bản vẽ AutoCAD DXF 2D","AutoCAD DXF 2D drawing")}</summary>
      <label><input type="checkbox" checked={allowGeometryOnly} disabled={busy} onChange={e=>setAllowGeometryOnly(e.target.checked)}/>
        {t("Tôi chấp nhận xuất hình học và bỏ thuộc tính trong DXF.","I accept geometry-only DXF export and the loss of attributes.")}</label>
      <Button size="small" disabled={busy || !allowGeometryOnly} onClick={downloadDxf}>
        {t("Kiểm tra và tải DXF","Verify and download DXF")}</Button>
      {dxfReceipt && <output>{dxfReceipt}</output>}
    </details>
    {plan && <>
      <p>{plan.preview.geometry_family} · {plan.preview.feature_count} {t("đối tượng","features")} · EPSG:{plan.preview.source_crs} → EPSG:{plan.preview.output_crs}</p>
      <details><summary>{t("Ánh xạ trường","Field mapping")} ({plan.preview.field_mappings.length})</summary>
        <dl>{plan.preview.field_mappings.map(m => <div key={m.field_id}><dt>{m.source_name}</dt><dd>{m.output_name} · {m.type}</dd></div>)}</dl></details>
      <TransferDisclosures items={plan.preview.disclosures} approved={approved} setApproved={setApproved}/>
      <Button type="primary" size="small" disabled={busy || plan.preview.disclosures.some(d => d.requires_approval && !approved.includes(d.code))}
        onClick={confirm}>{t("Xác nhận xuất trên máy chủ","Confirm server export")}</Button>
    </>}
  </>;
}
