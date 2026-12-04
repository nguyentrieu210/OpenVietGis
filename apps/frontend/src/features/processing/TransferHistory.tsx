import {useEffect, useLayoutEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {downloadDerivedArtifact, getDerivedArtifact, getTransferJob, listTransferJobs, previewExport, retryPinnedTransferJob,
  type ExportPreviewInput, type TransferJob} from "../../../../../packages/client-sdk/src/transfers";
import {canDispatchImport, validQueueJob} from "../../../../web-next/src/plugins/plugin-etl-import";
import {validateBinaryArtifact, validateBinaryBytes, validateBinaryPreview} from "../../../../web-next/src/transfer/binary-export";
import {dispatchConfirmedBatch, dispatchPlan, type DispatchPin} from "../../../../web-next/src/transfer/transfer-dispatch";
import {safeTransferName} from "../../../../web-next/src/transfer/transfer-verification";
import type {SpatialLayer} from "../../project-data";
import type {TransferTools} from "./TransferPanel";
import {exportable, verifyGeoJsonBytes} from "./TransferReceipt";
import {TransferDelegations} from "./TransferDelegations";

type Filter = "all"|"pending_imports"|"dispatchable_imports";
type Props = TransferTools & {editable:boolean; canManage:boolean; revision:number; layers:readonly SpatialLayer[]; refreshLayers:()=>void};
export function TransferHistory({client,org,pid,t,editable,canManage,revision,layers,refreshLayers,busy,run}:Props) {
  const [filter,setFilter] = useState<Filter>("all");
  const [jobs,setJobs] = useState<TransferJob[]>([]), [retry,setRetry] = useState<DispatchPin|null>(null);
  const [generation,setGeneration] = useState(0), [starting,setStarting] = useState(true), [fault,setFault] = useState(false);
  const [detail,setDetail] = useState<TransferJob|null>(null), [message,setMessage] = useState("");
  const current = useRef(layers);
  useLayoutEffect(() => {current.current = layers;},[layers]);
  useEffect(() => {
    let live = true;
    setJobs([]); setRetry(null); setDetail(null); setFault(false); setStarting(true);
    listTransferJobs(client,org,pid,100,filter).then(({items}) => {
      if (!live) return;
      if (items.length > 100 || items.some(j => !validQueueJob(j,org,pid)) || new Set(items.map(j => j.id)).size !== items.length) throw Error();
      setJobs(items);
    }).catch(() => {if (live) setFault(true);}).finally(() => {if (live) setStarting(false);});
    return () => {live = false;};
  },[client,org,pid,revision,generation,filter]);
  const layerFor = (job:TransferJob) => current.current.find(l => exportable(l,org,pid) && l.id === job.target_layer_id && l.source_id === job.target_source_id &&
    l.source.content_revision === job.source_content_revision && l.source.schema_revision === job.source_schema_revision);
  async function read(row:TransferJob) {
    const latest = await getTransferJob(client,org,pid,row.id);
    if (!validQueueJob(latest,org,pid,row.id) || latest.operation_id !== row.operation_id || latest.kind !== row.kind || latest.request_fingerprint !== row.request_fingerprint) {
      throw Error(t("Biên nhận tác vụ đã đổi. Tải lại hàng đợi.","Job receipt mismatch. Refresh the queue."));
    }
    return latest;
  }
  function download(row:TransferJob) {
    run(false,async alive => {
      const job = await read(row);
      const layer = layerFor(job);
      if (!alive()) return;
      if (!layer || job.kind !== "export" || job.status !== "succeeded" || !job.artifact_id) throw Error(t("Thiếu quyền, phiên bản hoặc tệp kết quả.","Layer access, revision or artifact is unavailable."));
      const artifact = await getDerivedArtifact(client,org,pid,job.artifact_id);
      if (!alive()) return;
      if (artifact.state !== "ready") throw Error(t("Trạng thái tệp","Artifact state") + " · " + artifact.state);
      const input:ExportPreviewInput = {layer_id:layer.id, content_revision:layer.source.content_revision, schema_revision:layer.source.schema_revision,
        output_format:artifact.output_format,output_crs:artifact.output_crs};
      const p = validateBinaryPreview(input,layer.source_id,layer.source.feature_count,await previewExport(client,org,pid,input));
      if (!alive()) return;
      if (!layerFor(job) || p.preview_fingerprint !== job.inspection_report?.preview_fingerprint) throw Error(t("Dấu vân tay bản xuất đã đổi.","Export fingerprint changed."));
      validateBinaryArtifact({input,preview:p,op:row.operation_id},org,pid,job,artifact);
      const data = await downloadDerivedArtifact(client,org,pid,artifact.id);
      if (!alive()) return;
      const blob = artifact.output_format === "geojson" ? await verifyGeoJsonBytes(artifact,data) : await validateBinaryBytes(artifact,data);
      if (!alive() || !layerFor(job)) return;
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url; link.download = safeTransferName(artifact.filename,new Set()); link.click();
      setTimeout(() => URL.revokeObjectURL(url),4000);
      setMessage(t("Đã xác minh SHA-256 và bắt đầu tải.","SHA-256 verified. Download started."));
    });
  }
  function dispatch() {
    if (!retry || !editable) return;
    const pin = retry;
    run(true,async alive => {
      try {
        await dispatchConfirmedBatch([pin],org,pid,{alive,now:Date.now,read:id => getTransferJob(client,org,pid,id),
          dispatch:(id,input) => retryPinnedTransferJob(client,org,pid,id,input),
          onOutcome:outcome => {
            if (!alive()) return;
            setMessage(outcome.id + " · " + (outcome.jobStatus ?? outcome.status));
            if (outcome.status === "completed" && outcome.jobStatus === "succeeded") refreshLayers();
          }});
      } finally {if (alive()) {setRetry(null); setGeneration(n => n + 1);}}
    });
  }
  return <div>
    <label>{t("Bộ lọc hàng đợi","Queue filter")}<select value={filter} disabled={busy} onChange={e => setFilter(e.target.value as Filter)}>
      <option value="all">{t("Tất cả tác vụ","All jobs")}</option><option value="pending_imports">{t("Nhập chưa kết thúc","Pending imports")}</option>
      <option value="dispatchable_imports">{t("Đến hạn / cần khôi phục","Due / recoverable")}</option></select></label>
    <Button size="small" disabled={busy || starting} onClick={() => {setGeneration(n => n + 1); setMessage("");}}>{t("Làm mới","Refresh")}</Button>
    {starting && <p role="status">{t("Đang đọc hàng đợi…","Reading queue…")}</p>}
    {fault && <p role="alert">{t("Không đọc được hàng đợi của dự án.","Could not read this project's queue.")}</p>}
    {!starting && !fault && !jobs.length && <p>{t("Chưa có tác vụ trong bộ lọc này.","No jobs match this filter.")}</p>}
    {message && <p role="status">{message}</p>}
    {!!jobs.length && <table><thead><tr><th>{t("Tác vụ","Job")}</th><th>{t("Trạng thái","Status")}</th><th>{t("Lần thử","Attempt")}</th></tr></thead>
      <tbody>{jobs.map(j => <tr key={j.id}><td><Button size="mini" disabled={busy} title={j.id} onClick={() => run(false,async alive => {
        const latest = await read(j);
        if (alive()) {setDetail(latest); setRetry(null); setMessage("");}
      })}>{j.kind === "import" ? t("Nhập","Import") : t("Xuất","Export")} · {j.id.slice(0,8)}</Button></td><td>{j.status}</td><td>{j.attempt_count}</td></tr>)}</tbody></table>}
    {jobs.length === 100 && <p>{t("Hiển thị 100 tác vụ gần nhất.","Showing the latest 100 jobs.")}</p>}
    {detail && <div>
      <p><code>{detail.id}</code> · {detail.actor_display_snapshot} · {detail.status}</p>
      {detail.scheduled_at && <p>{t("Lịch chạy","Scheduled")} · {new Date(detail.scheduled_at).toLocaleString()}</p>}
      {detail.error_code && <p>{detail.error_code} · {detail.error_message}</p>}
      {detail.attempts?.length > 0 && <details><summary>{t("Lịch sử thực thi","Execution history")}</summary>
        <ol>{detail.attempts.map(a => <li key={a.id}>{a.attempt_number} · {a.status} · {new Date(a.started_at).toLocaleString()} {a.error_code}</li>)}</ol></details>}
      {detail.kind === "export" && detail.artifact_id && layerFor(detail) && <Button size="small" disabled={busy} onClick={() => download(detail)}>{t("Xác minh và tải tệp","Verify and download")}</Button>}
      {canManage && detail.kind === "import" && detail.scheduled_at && <TransferDelegations key={detail.id}
        job={detail} client={client} org={org} pid={pid} busy={busy} run={run} t={t}/>}
      {editable && canDispatchImport(detail) && !retry && <Button size="small" disabled={busy} onClick={() => run(true,async alive => {
        const job = await read(detail);
        if (alive()) {
          const [pin] = dispatchPlan([job],org,pid);
          if (!pin) throw Error(t("Tác vụ chưa đủ điều kiện.","Job is not eligible for dispatch."));
          setRetry(pin);
        }
      })}>{t("Duyệt lần chạy tiếp","Review next attempt")}</Button>}
      {retry && <div><p>{t("Xác nhận chạy tác vụ nhập","Confirm import execution")} {retry.id} · {t("lần","attempt")} {retry.attempt+1} · {retry.status}</p>
        <Button size="small" disabled={busy} onClick={dispatch}>{t("Chạy lần đã duyệt","Run reviewed attempt")}</Button>
        <Button size="small" disabled={busy} onClick={() => setRetry(null)}>{t("Bỏ qua","Dismiss")}</Button></div>}
    </div>}
  </div>;
}
