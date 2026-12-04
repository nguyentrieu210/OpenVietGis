import {useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {inspectImportAsset, uploadImportAsset, type ConversionDisclosure, type ImportInspectionResponse} from "../../../../../packages/client-sdk/src/transfers";
import {sha256} from "../../../../web-next/src/georeference/georeference-contract";
import type {TransferTools} from "./TransferPanel";
import {canConfirmInspection, maxUploadBytes, transferCrs, validateInspection} from "./TransferReceipt";

export function TransferDisclosures({items,approved,setApproved}:{items:readonly ConversionDisclosure[]; approved:string[];setApproved:(codes:string[])=>void}) {
  return <>{items.map(d => d.requires_approval ? <label key={d.code}>
    <input type="checkbox" checked={approved.includes(d.code)} onChange={e => setApproved(e.target.checked ? [...approved,d.code] : approved.filter(code => code !== d.code))}/>
    {d.message}{d.affected_fields?.length ? " · " + d.affected_fields.join(", ") : ""}
  </label> : <p key={d.code}>{d.message}</p>)}</>;
}

export function TransferImport({client,org,pid,t,busy,run,submit,handoff,dismiss}:TransferTools & {handoff:File|null;dismiss:()=>void}) {
  const [file,setFile] = useState<File|null>(null), [review,setReview] = useState<ImportInspectionResponse|null>(null);
  const [name,setName] = useState(""), [member,setMember] = useState(""), [source,setSource] = useState("");
  const [target,setTarget] = useState(""), [encoding,setEncoding] = useState(""), [scheduled,setScheduled] = useState("");
  const [approved,setApproved] = useState<string[]>([]), [dirty,setDirty] = useState(false);
  const i = review?.inspection, memberInfo = i?.members.find(m => m.name === member);
  const validName = name.trim().length > 0 && name.trim().length <= 200 && !/[\u0000-\u001f\u007f-\u009f]/.test(name);
  function chooseFile(next:File|null) {
    setFile(next);setReview(null);setName(next?.name.replace(/\.[^.]+$/,"")??"");setScheduled("");
    setMember("");setSource("");setTarget("");setEncoding("");setApproved([]);setDirty(false);
  }
  function update(result:ImportInspectionResponse) {
    setReview(result); setApproved([]); setDirty(false);
    setMember(result.inspection.selected_member ?? "");
    setSource(String(result.inspection.resolved_source_crs ?? ""));
    setTarget(String(result.inspection.target_crs ?? ""));
    setEncoding(result.inspection.resolved_encoding ?? "");
  }
  function change() {setDirty(true); setApproved([]);}
  const options = {selected_member:member || null, declared_source_crs:source ? Number(source) : null,
    target_crs:target ? Number(target) : null, declared_encoding:encoding || null};
  function upload() {
    if (!file) return;
    run(true,async alive => {
      if (!file.size || file.size > maxUploadBytes) throw Error(t("Chọn tệp từ 1 byte đến 25 MiB.","Select a file between 1 byte and 25 MiB."));
      const hash = await sha256(await file.arrayBuffer());
      if (!alive()) return;
      const result = await uploadImportAsset(client,org,pid,file,file.name);
      if (alive()) update(validateInspection(result,org,pid,hash,file.size));
    });
  }
  function inspect() {
    if (!review) return;
    run(true,async alive => {
      const result = await inspectImportAsset(client,org,pid,{source_asset_id:review.asset.id,...options});
      if (!alive()) return;
      if (result.asset.id !== review.asset.id || (member && result.inspection.selected_member !== member)) throw Error(t("Biên nhận sai nguồn hoặc lớp.","Inspection asset or member mismatch."));
      update(validateInspection(result,org,pid,review.asset.sha256,review.asset.byte_size));
    });
  }
  function publish() {
    if (!review || !i || dirty || !validName || !i.selected_member || !canConfirmInspection(i,approved)) return;
    const input = {source_asset_id:review.asset.id, selected_member:i.selected_member, declared_source_crs:i.resolved_source_crs,
      target_crs:i.target_crs, declared_encoding:i.resolved_encoding, source_name:name.trim(), layer_name:name.trim(),
      inspection_fingerprint:i.inspection_fingerprint, approved_conversions:approved, operation_id:crypto.randomUUID()};
    run(true,async alive => {
      const at = scheduled ? new Date(scheduled).getTime() : null;
      if (at !== null && (!Number.isFinite(at) || at <= Date.now() || at > Date.now() + 30*86400000)) throw Error(t("Chọn lịch trong 30 ngày tới.","Choose a time in the next 30 days."));
      await submit({kind:"import",body:{...input,scheduled_at:at === null ? null : new Date(at).toISOString()}},alive);
      if (alive()) {setReview(null); setFile(null); setScheduled("");}
    });
  }
  return <>
    {handoff && <fieldset><legend>{t("GeoJSON từ bản đồ","GeoJSON from the map")}</legend><p>{handoff.name} · {handoff.size} B</p>
      <Button size="small" disabled={busy} onClick={()=>{chooseFile(handoff);dismiss();}}>
        {file||review?t("Thay tệp đang kiểm tra","Replace the file under review"):t("Nhận tệp để kiểm tra","Use file for inspection")}</Button>
      <Button size="small" disabled={busy} onClick={dismiss}>{t("Bỏ qua tệp bàn giao","Dismiss this file")}</Button></fieldset>}
    <label>{t("Tệp vector · tối đa 25 MiB","Vector file · up to 25 MiB")}
      <input type="file" accept=".geojson,.json,.gpkg,.zip" onChange={e => {
        const next = e.target.files?.[0] ?? null;
        chooseFile(next);
        e.target.value = "";
      }}/>
    </label>
    {file && <p>{file.name} · {file.size.toLocaleString()} B</p>}
    <Button size="small" disabled={!file || busy} onClick={upload}>{t("Gửi tới máy chủ và kiểm tra","Upload to server and inspect")}</Button>
    {i && review && <>
      <p>{i.detected_format} · {i.feature_count.toLocaleString()} {t("đối tượng","features")} · {i.geometry_family} {i.dimensions}</p>
      <label>{t("Lớp trong tệp","File member")}<select value={member} onChange={e => {
        const next = i.members.find(m => m.name === e.target.value);
        setMember(next?.name ?? ""); setSource(String(next?.detected_crs ?? "")); setTarget(""); setEncoding(next?.detected_encoding ?? ""); change();
      }}><option value="">—</option>{i.members.map(m => <option key={m.name} disabled={!m.eligible} value={m.name}>{m.name} · {m.reason || m.geometry_family}</option>)}</select></label>
      <label>{t("CRS nguồn","Source CRS")}<select disabled={i.detected_format === "geojson" || memberInfo?.detected_crs != null}
        value={source} onChange={e => {setSource(e.target.value); change();}}><option value="">—</option>
        {transferCrs.map(c => <option key={c} value={c}>EPSG:{c}</option>)}</select></label>
      <label>{t("CRS đích","Target CRS")}<select value={target} onChange={e => {setTarget(e.target.value); change();}}>
        <option value="">{t("Giữ CRS nguồn","Keep source CRS")}</option>{transferCrs.map(c => <option key={c} value={c}>EPSG:{c}</option>)}</select></label>
      {i.detected_format === "shapefile_zip" && <label>{t("Bảng mã DBF","DBF encoding")}<select value={encoding}
        disabled={!!memberInfo?.detected_encoding} onChange={e => {setEncoding(e.target.value); change();}}>
        <option value="">—</option>{["utf-8","windows-1258","cp1252","latin-1"].map(s => <option key={s}>{s}</option>)}</select></label>}
      <Button size="small" disabled={!member || busy} onClick={inspect}>{t("Kiểm tra lại","Inspect again")}</Button>
      {dirty ? <p role="status">{t("Kiểm tra lại sau khi đổi tùy chọn.","Inspect again after changing options.")}</p> : <>
        {i.findings.map((f,n) => <p key={n}>{f.code} · {f.message}</p>)}
        {!!i.fields.length && <details><summary>{t("Trường thuộc tính","Attribute fields")} ({i.fields.length})</summary>
          <dl>{i.fields.map(f => <div key={f.field_id}><dt>{f.source_name ?? f.name}</dt><dd>{f.field_id} · {f.type}</dd></div>)}</dl></details>}
        <TransferDisclosures items={i.conversions} approved={approved} setApproved={setApproved}/>
      </>}
      <label>{t("Tên lớp mới","New layer name")}<input maxLength={200} value={name} onChange={e => setName(e.target.value)}/></label>
      <label>{t("Lịch chạy (tùy chọn)","Schedule (optional)")}<input type="datetime-local" value={scheduled} onChange={e => setScheduled(e.target.value)}/></label>
      {scheduled && <p>{t("Đến hạn, chạy tác vụ từ hàng đợi.","Dispatch the job from the queue when due.")}</p>}
      <Button type="primary" size="small" disabled={busy || dirty || !canConfirmInspection(i,approved) || !validName} onClick={publish}>
        {scheduled ? t("Xếp lịch nhập","Schedule import") : t("Xác nhận nhập","Confirm import")}</Button>
    </>}
  </>;
}
