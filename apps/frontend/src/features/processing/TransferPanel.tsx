import {useContext,useEffect, useLayoutEffect, useRef, useState} from "react";
import {GisContext} from "../gis/context";
import {Button} from "@openvietgis/ui-react/arco";
import {confirmExport, confirmImport, getTransferJob, listTransferJobs, TransferApiError, type TransferJob} from "../../../../../packages/client-sdk/src/transfers";
import {validQueueJob} from "../../../../web-next/src/plugins/plugin-etl-import";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {loadCsrfToken} from "../../project-data";
import {loadProcessingAccess} from "./processing-access";
import {TransferImport} from "./TransferImport";
import {TransferExport} from "./TransferExport";
import {TransferHistory} from "./TransferHistory";
import {exportable, matchesReceipt, receiptPin, reviewedFingerprint, type TransferIntent} from "./TransferReceipt";

export type TransferTools = {
  client:WorkbenchFeatureContext["client"]; org:string; pid:string;
  t:(vi:string,en:string)=>string; busy:boolean;
  run:(edit:boolean, task:(alive:()=>boolean)=>Promise<void>, manage?:boolean)=>void;
  submit:(intent:TransferIntent, alive:()=>boolean)=>Promise<void>;
};

export function TransferPanel(context:WorkbenchFeatureContext) {
  const {accountId,project} = context;
  return <TransferWorkspace key={JSON.stringify([accountId, project.organization_id, project.id, project.status])} {...context}/>;
}

function TransferWorkspace(context:WorkbenchFeatureContext) {
  const {client,project,accountId,lang} = context;
  const gis=useContext(GisContext);
  const org = project.organization_id, pid = project.id;
  const scope = JSON.stringify([accountId,org,pid]);
  const key = "ovg:transfer:pending:v1:" + scope;
  const t = (vi:string,en:string) => lang === "vi" ? vi : en;
  const [access,setAccess] = useState<Awaited<ReturnType<typeof loadProcessingAccess>> | null>(null);
  const [view,setView] = useState<"import"|"export"|"queue">("queue");
  const handoff=gis?.access.write ? gis.navigationImport : null;
  useEffect(()=>{if(handoff)setView("import");},[handoff]);
  const [revision,setRevision] = useState(0);
  const [accessRevision,recheck] = useState(0);
  const [busy,setBusy] = useState(false), [error,setError] = useState(""), [notice,setNotice] = useState("");
  const [pending,setPending] = useState<TransferIntent | null>(null);
  const [storageError,setStorageError] = useState(false);
  const live = useRef(false), flight = useRef(false), current = useRef(context);
  const accessVersion = useRef(0);
  useLayoutEffect(() => {current.current = context;});
  useLayoutEffect(() => {live.current = true; return () => {live.current = false;};}, []);
  useEffect(() => {
    let active = true;
    let check = 0;
    setAccess(null);
    const deny = () => {
      accessVersion.current++;
      setAccess({unrestricted:false,canRead:false,canEdit:false,canManage:false});
      setPending(null); setNotice(""); setError("");
    };
    function verify() {
      const ticket = ++check;
      loadProcessingAccess(client,org,pid,accountId).then(result => {
        if (!active || ticket !== check) return;
        if (!result.unrestricted || !result.canRead) {deny(); return;}
        setAccess(result);
        try {
          const raw = sessionStorage.getItem(key);
          const saved:TransferIntent | null = raw ? JSON.parse(raw) : null;
          if (saved && (!["import","export"].includes(saved.kind) ||
              !/^[a-f0-9-]{36}$/.test(saved.body.operation_id) || !/^[a-f0-9]{64}$/.test(receiptPin(saved).fingerprint))) throw Error();
          setPending(saved); setStorageError(false);
        } catch {setPending(null); setStorageError(true);}
      }).catch(() => {if (active && ticket === check) deny();});
    }
    verify();
    window.addEventListener("focus",verify);
    return () => {active = false; window.removeEventListener("focus",verify);};
  },[client,org,pid,accountId,key,accessRevision]);

  function run(edit:boolean, task:(alive:()=>boolean)=>Promise<void>, manage=false) {
    if (flight.current || !access?.unrestricted || !access.canRead || (manage && !access.canManage) || (edit && (!access.canEdit || project.status !== "active"))) return;
    flight.current = true; setBusy(true); setError(""); setNotice("");
    const version = accessVersion.current;
    const alive = () => live.current && current.current.client === client && accessVersion.current === version;
    void (async () => {
      const fresh = await loadProcessingAccess(client,org,pid,accountId);
      if (!alive()) return;
      setAccess(fresh);
      if (!fresh.unrestricted || !fresh.canRead || (edit && !fresh.canEdit) || (manage && !fresh.canManage)) throw Error(t("Quyền truy cập đã thay đổi.", "Project access changed."));
      await loadCsrfToken(client);
      if (alive()) await task(alive);
    })().catch(reason => {
      if (!alive()) return;
      if (reason instanceof TransferApiError && [401,403].includes(reason.status)) recheck(n => n + 1);
      setError(reason instanceof TransferApiError ? reason.code + " · " + reason.detail : reason instanceof Error ? reason.message : t("Không thể thực hiện.", "Transfer failed."));
    }).finally(() => {flight.current = false; if (live.current) setBusy(false);});
  }

  async function accept(job:TransferJob, intent:TransferIntent, alive:()=>boolean) {
    const fingerprint = await reviewedFingerprint(intent);
    if (!alive()) return;
    if (!validQueueJob(job,org,pid) || job.actor_id !== accountId || job.request_fingerprint !== fingerprint || !matchesReceipt(job,receiptPin(intent),org,pid)) {
      throw Error(t("Biên nhận không khớp. Hãy đối chiếu hàng đợi.", "Receipt mismatch. Reconcile against the queue."));
    }
    sessionStorage.removeItem(key); setPending(null);
    setNotice(job.id + " · " + job.status);
    setRevision(n => n + 1); setView("queue");
    if (job.kind === "import" && job.status === "succeeded") current.current.refreshLayers();
  }

  async function submit(intent:TransferIntent, alive:()=>boolean) {
    if (!alive() || storageError) return;
    if (intent.kind === "export") {
      const {layer_id,content_revision,schema_revision} = intent.body;
      if (!current.current.layers.some(l => exportable(l,org,pid) && l.id === layer_id &&
        l.source.content_revision === content_revision && l.source.schema_revision === schema_revision)) {
        throw Error(t("Quyền hoặc phiên bản lớp đã đổi. Xem trước lại.", "Layer access or revision changed. Preview again."));
      }
    }
    const saved = sessionStorage.getItem(key), raw = JSON.stringify(intent);
    if (saved && saved !== raw) throw Error(t("Đối chiếu yêu cầu trước khi gửi yêu cầu mới.", "Reconcile the pending request first."));
    sessionStorage.setItem(key,raw);
    setPending(intent);
    try {
      const job = intent.kind === "import" ? await confirmImport(client,org,pid,intent.body) : await confirmExport(client,org,pid,intent.body);
      if (alive()) await accept(job,intent,alive);
    } catch (reason) {
      // These errors are emitted before a new job is claimed, for the first submission only.
      if (alive() && !saved && reason instanceof TransferApiError &&
        ["STALE_INSPECTION","INVALID_IMPORT_SCHEDULE","UNAPPROVED_CONVERSION","UNAPPROVED_LOSS","IMPORT_NOT_CONFIRMABLE","STALE_PREVIEW"].includes(reason.code)) {
        sessionStorage.removeItem(key); setPending(null);
      }
      throw reason;
    }
  }

  function reconcile(replay:boolean) {
    if (!pending) return;
    const intent = pending;
    run(replay && intent.kind === "import",async alive => {
      const {items} = await listTransferJobs(client,org,pid,100);
      if (!alive()) return;
      if (items.length > 100 || items.some(j => !validQueueJob(j,org,pid))) throw Error(t("Hàng đợi sai phạm vi.", "Queue scope mismatch."));
      const found = items.find(j => j.operation_id === intent.body.operation_id);
      if (found) {
        const job = await getTransferJob(client,org,pid,found.id);
        if (!alive()) return;
        if (job.id !== found.id) throw Error(t("Mã biên nhận không khớp.","Receipt ID mismatch."));
        await accept(job,intent,alive);
      } else if (replay) {
        await submit(intent,alive);
      } else {
        setNotice(t("Chưa tìm thấy trong 100 tác vụ gần nhất. Có thể gửi lại đúng yêu cầu bằng cùng mã.",
          "No match in the last 100 jobs. The identical request can be replayed with the same ID."));
      }
    });
  }
  const tools:TransferTools = {client,org,pid,t,busy,run,submit};
  const editable = !!access?.canEdit && project.status === "active";
  if (!access) return <p role="status">{t("Đang kiểm tra quyền chuyển dữ liệu…","Checking transfer access…")}</p>;
  if (!access.canRead || !access.unrestricted) return <section className="desk-toolbox"><p>{t("Tài khoản cần quyền đọc toàn dự án để chuyển dữ liệu.","Project-wide read access is required for data transfer.")}</p>
    <Button onClick={() => recheck(n => n + 1)}>{t("Kiểm tra lại","Check again")}</Button></section>;
  return <section className="desk-toolbox desk-gis-form" aria-label={t("Chuyển dữ liệu","Data transfer")}>
    <div role="group" aria-label={t("Công cụ nguồn dữ liệu","Data source tools")}>
      {(["import","export","queue"] as const).map(mode => <Button key={mode} size="small" type={view === mode ? "primary" : "secondary"}
        aria-pressed={view === mode} disabled={busy || (mode === "import" && !editable)} onClick={() => {setView(mode); setError("");}}>
        {mode === "import" ? t("Nhập tệp","Import") : mode === "export" ? t("Xuất lớp","Export") : t("Hàng đợi","Queue")}</Button>)}
    </div>
    {view!=="queue" && <Button size="small" disabled={busy} onClick={()=>context.openPanel("cad")}>
      {t("DXF / DWG · kho bản vẽ, định vị và tải bản gốc","DXF / DWG · drawing vault, georeferencing and original download")}
    </Button>}
    {storageError && <p role="alert">{t("Không thể đọc sổ biên nhận của phiên. Chức năng xác nhận tạm khóa.","Session receipt storage is unavailable. Confirmation is locked.")}</p>}
    {pending && <div role="group" aria-label={t("Yêu cầu chờ đối chiếu","Pending request")}>
      <p>{t("Chờ biên nhận","Awaiting receipt")} · {pending.kind} · <code>{pending.body.operation_id}</code></p>
      <details><summary>{t("Yêu cầu đã duyệt","Reviewed request")}</summary><pre>{JSON.stringify(pending.body,null,2)}</pre></details>
      <Button size="small" disabled={busy} onClick={() => reconcile(false)}>{t("Tìm biên nhận","Find receipt")}</Button>
      <Button size="small" disabled={busy || (pending.kind === "import" && !editable)} onClick={() => reconcile(true)}>{t("Đối chiếu và gửi lại cùng mã","Reconcile and replay same ID")}</Button>
    </div>}
    {busy && <p role="status">{t("Đang xử lý…","Working…")}</p>}
    {error && <p role="alert">{error}</p>}{notice && <p role="status">{notice}</p>}
    <div hidden={view !== "import"}><fieldset disabled={busy || !!pending || storageError}>{editable && (!gis || gis.access.write) &&
      <TransferImport key={revision} {...tools} handoff={handoff} dismiss={()=>gis?.stageNavigationImport(null)}/>}</fieldset></div>
    <div hidden={view !== "export"}><fieldset disabled={busy || !!pending || storageError}>
      <TransferExport key={revision} {...tools} layers={context.layers} activeLayerId={context.activeLayerId}/>
    </fieldset></div>
    {view === "queue" && <TransferHistory {...tools} editable={editable && !pending && !storageError} canManage={editable && access.canManage} revision={revision}
      layers={context.layers} refreshLayers={context.refreshLayers}/>}
  </section>;
}
