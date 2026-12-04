import {useEffect, useRef, useState, type FormEvent} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {getCurrentUser} from "../../../packages/client-sdk/src/auth";
import {ApiError, projectApiPath} from "../../../packages/client-sdk/src/http";
import {createProcessingJob, listProcessingAlgorithms, listProcessingJobs, retryProcessingJob, type ProcessingJob} from "../../../packages/client-sdk/src/platform";
import {loadProcessingAccess} from "./features/processing/processing-access";
import {belongsToProject, matchesSubmission, sameAttempt, sameJob, retryableAttempt} from "./features/processing/job-history";
import {subscribeProjectAccessInvalidation} from "../../web-next/src/project-access-sync";
import {overlayAlgorithm, processingLayer, processingRequest, readPendingProcessing, reprojectTargets, verifyProcessingReceipt,
  type Algorithm} from "../../web-next/src/workbenches/features/platform/processing-request";
import {loadCsrfToken, type SpatialLayer, type workspaceClient} from "./project-data";

export type {Algorithm};
export const gisTools = {
  buffer: "Tạo vùng đệm", clip: "Cắt theo lớp phủ", dissolve: "Gộp theo thuộc tính", difference: "Hiệu không gian",
  intersection: "Giao không gian", union: "Hợp không gian", spatial_join: "Nối thuộc tính theo vị trí", reproject: "Chuyển hệ tọa độ"
} satisfies Record<Algorithm, string>;
export const vectorTools = Object.keys(gisTools).filter(id => id !== "reproject") as Exclude<Algorithm,"reproject">[];
type Scope = {client: ReturnType<typeof workspaceClient>; org: string; project: string};
const taskLabel = {queued:"Đang chờ",running:"Đang chạy",succeeded:"Hoàn tất",failed:"Thất bại",cancelled:"Đã hủy"};
type FormProps = Scope & {
  account: string; algorithm: Algorithm; layers: readonly SpatialLayer[]; initialLayerId?: string | null;
  onJob: (job: ProcessingJob) => void; busyChanged: (busy: boolean) => void;
};

export function GisProcessingForm(props: FormProps) {
  return <ScopedForm key={JSON.stringify([props.account, props.org, props.project, props.algorithm])} {...props}/>;
}

function ScopedForm({client, org, project, account, algorithm, layers, initialLayerId, onJob, busyChanged}: FormProps) {
  const key = "ovg:gis:pending:v1:" + JSON.stringify([account,org,project]);
  const [pending, setPending] = useState(() => {try{return readPendingProcessing(sessionStorage.getItem(key));}catch{return null;}});
  const requestedAlgorithm = pending?.algorithm_id ?? algorithm;
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [accessMode, setAccessMode] = useState<"loading" | "denied" | "read" | "run">("loading");
  const [accessRevision, setAccessRevision] = useState(0);
  const [inputId, setInputId] = useState(() => layers.find(layer => layer.id === initialLayerId && processingLayer(layer))?.id ?? "");
  const sending = useRef(false);
  const mounted = useRef(false);
  const [overlayId, setOverlayId] = useState("");
  const input = layers.find(layer => layer.id === inputId);
  const targets = reprojectTargets(input?.source.stored_crs?.code);
  useEffect(() => {
    mounted.current = true;
    return () => {mounted.current = false; if (sending.current) busyChanged(false);};
  }, [busyChanged]);
  useEffect(() => subscribeProjectAccessInvalidation(scope => {
    if (scope.account === account && scope.org === org && scope.project === project) {
      setAccessMode("loading"); setAccessRevision(n => n + 1);
    }
  }), [account, org, project]);
  useEffect(() => {
    let active = true;
    setAccessMode("loading");
    loadProcessingAccess(client,org,project,account).then(async access => {
      if (!active) return;
      if (!access.unrestricted || !access.canRead) {setAccessMode("denied"); return;}
      const registry = access.canEdit ? await listProcessingAlgorithms(client,org,project).catch(() => null) : null;
      if (active) setAccessMode(registry?.items.some(item => item.id === requestedAlgorithm &&
        item.provider_id && item.capabilities.length) ? "run" : "read");
    }).catch(() => {if(active) setAccessMode("denied");});
    return () => {active = false;};
  }, [accessRevision, account, client, org, requestedAlgorithm, project]);

  async function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if ((accessMode !== "run" && !(pending && accessMode === "read")) || sending.current) return;
    const form = new FormData(event.currentTarget);
    const value = (field: string) => String(form.get(field) ?? "");
    sending.current = true;
    setBusy(true);
    busyChanged(true);
    setError("");
    let saved = false;
    let replay = false;
    try {
      const raw = sessionStorage.getItem(key);
      const prior = readPendingProcessing(raw);
      replay = prior !== null;
      if (raw !== null && !prior) throw Error("Nhật ký không đọc được. Đối chiếu mã tác vụ trong lịch sử trước khi tạo yêu cầu mới.");
      const request = prior ?? processingRequest(algorithm,input,
        layers.find(layer => layer.id === overlayId),value("distance"),value("segments"),value("group"),value("output"),crypto.randomUUID(),
        {targetSrid:Number(value("crs")),predicate:value("predicate"),joinType:value("join"),matchMode:value("match")});
      const access = await loadProcessingAccess(client,org,project,account);
      if (!mounted.current) return;
      if (!access.canRead || !access.unrestricted) throw Error("Không còn quyền đọc toàn dự án.");
      const existing = prior && (await listProcessingJobs(client, org, project)).items.find(
        job => job.operation_id === prior.operation_id && belongsToProject(job, org, project));
      if (!mounted.current) return;
      if (prior && !existing && !prior.expected_input) {
        throw Error("Yêu cầu cũ thiếu phiên bản nguồn và chưa tìm thấy biên nhận trong lịch sử gần nhất. Giữ mã để đối chiếu.");
      }
      let result = existing;
      if (!result) {
        if (!access.canEdit || accessMode !== "run") throw Error("Chưa tìm thấy biên nhận. Cần quyền sửa và thuật toán khả dụng để gửi lại.");
        const [registry, csrf] = await Promise.all([listProcessingAlgorithms(client,org,project), loadCsrfToken(client)]);
        if (!mounted.current) return;
        if (!registry.items.some(item => item.id === request.algorithm_id && item.provider_id && item.capabilities.length)) {
          throw Error("Thuật toán không còn trong danh mục của dự án.");
        }
        if (sessionStorage.getItem(key) !== raw) throw Error("Yêu cầu đang chờ đã thay đổi. Mở lại công cụ để đối chiếu.");
        sessionStorage.setItem(key,JSON.stringify(request));
        setPending(request);
        saved = true;
        result = await createProcessingJob(client,org,project,request,csrf);
      }
      const job = verifyProcessingReceipt(result,request);
      if (!belongsToProject(job, org, project) || !("actor_id" in job) || job.actor_id !== account ||
          !matchesSubmission(job, request)) throw Error("Biên nhận không khớp tài khoản, dự án, lớp hoặc tham số.");
      sessionStorage.removeItem(key);
      setPending(null);
      if (mounted.current) onJob(job);
    } catch (reason) {
      // Explicit validation errors before job creation are definitive. Permission/network
      // failures can also occur during execution after submission was committed.
      let rejected = !replay && reason instanceof ApiError && [400,422].includes(reason.status);
      if (!replay && reason instanceof ApiError && reason.status === 409) {
        const body = await reason.response.clone().json().catch(() => null);
        rejected = body?.code === "STALE_INPUT_PIN" || body?.error?.code === "STALE_INPUT_PIN";
      }
      if (saved && rejected) {sessionStorage.removeItem(key); setPending(null);}
      setError(saved && !rejected ? "Chưa xác nhận được tác vụ. Gửi lại bằng cùng mã để tránh tạo lớp trùng." :
        reason instanceof Error && !(reason instanceof ApiError) ? reason.message : "Máy chủ từ chối yêu cầu xử lý.");
    } finally {
      sending.current = false;
      setBusy(false);
      if (mounted.current) busyChanged(false);
    }
  }
  if (accessMode === "loading") return <p role="status">Đang kiểm tra thuật toán và quyền xử lý…</p>;
  if (accessMode === "denied" || accessMode === "read" && !pending) return <p role="status">Máy chủ chưa cấp thuật toán hoặc tài khoản chưa có quyền xử lý dự án này.</p>;
  const eligible = layers.filter(processingLayer);
  const overlay = eligible.filter(layer => layer.id !== inputId && layer.source_id !== input?.source_id &&
    (algorithm === "spatial_join" || layer.source.schema.geometry_family === "Polygon"));
  return <form className="desk-gis-form" onSubmit={run}>
    {pending ? <p>Tiếp tục yêu cầu đang chờ · {gisTools[pending.algorithm_id]} · {pending.output_name}</p> :
      <fieldset disabled={busy}>
        <label>Lớp đầu vào<select required value={inputId} onChange={event => {setInputId(event.target.value);setOverlayId("");}}>
          <option value="">Chọn lớp</option>{eligible.map(layer => <option key={layer.id} value={layer.id}>{layer.name}</option>)}
        </select></label>
        {overlayAlgorithm(algorithm) && <label>Lớp phủ<select required value={overlayId} onChange={event => setOverlayId(event.target.value)}>
          <option value="">Chọn lớp phủ</option>{overlay.map(layer => <option key={layer.id} value={layer.id}>{layer.name}</option>)}
        </select></label>}
        {algorithm === "buffer" && <><label>Khoảng cách (m)<input name="distance" type="number" min=".1" max="500000" step="any" defaultValue="500" required/></label>
          <label>Số đoạn mỗi góc phần tư<input name="segments" type="number" min="2" max="16" defaultValue="8" required/></label></>}
        {algorithm === "dissolve" && <label>Trường gom nhóm<select name="group"><option value="">Gộp tất cả</option>
          {input?.source.schema.fields.map(field => <option key={field.field_id} value={field.field_id}>{field.name}</option>)}</select></label>}
        {algorithm === "reproject" && <label>Hệ tọa độ đích<select name="crs" key={inputId} required>
          {targets.map(code => <option key={code} value={code}>EPSG:{code}</option>)}</select></label>}
        {algorithm === "spatial_join" && <>
          <label>Quan hệ không gian<select name="predicate">{Object.entries({intersects:"Giao nhau",within:"Nằm trong",contains:"Chứa",touches:"Tiếp xúc",overlaps:"Chồng lấn",crosses:"Cắt qua",equals:"Trùng nhau"}).map(([id,name]) => <option key={id} value={id}>{name}</option>)}</select></label>
          <label>Kiểu nối<select name="join"><option value="left">Giữ mọi đối tượng đầu vào</option><option value="inner">Chỉ giữ đối tượng khớp</option></select></label>
          <label>Kết quả khớp<select name="match"><option value="all">Lấy tất cả</option><option value="first">Lấy kết quả đầu tiên</option></select></label>
        </>}
        <label>Tên lớp kết quả<input name="output" required maxLength={200} defaultValue={gisTools[algorithm]}/></label>
      </fieldset>}
    {error && <p role="alert">{error}</p>}
    <Button type="primary" htmlType="submit" disabled={!pending && !input} loading={busy}>
      {pending ? (accessMode === "read" ? "Tìm biên nhận" : "Đối chiếu và tiếp tục cùng mã") : "Chạy trên máy chủ"}</Button>
  </form>;
}

type ResultsProps = Scope & {
  latest: ProcessingJob | null; account?: string; lang?: "vi" | "en"; activeProject?: boolean;
  onOutput?: (job: ProcessingJob) => void; onPublished?: () => void;
};

export function GisProcessingResults(props: ResultsProps) {
  return <ScopedResults key={JSON.stringify([props.account, props.org, props.project])} {...props}/>;
}

function ScopedResults({client, org, project, latest, account, lang = "vi", activeProject = true, onOutput, onPublished}: ResultsProps) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [jobs, setJobs] = useState<ProcessingJob[]>([]);
  const [loading, setLoading] = useState(true);
  const [fault, setFault] = useState(false);
  const [canRetry, setCanRetry] = useState(false);
  const [reload, setReload] = useState(0);
  const [notice, setNotice] = useState("");
  const [sending, setSending] = useState(false);
  const activeRequest = useRef(false);
  const mounted = useRef(false);
  const observed = useRef(new Map<string, ProcessingJob["status"]>());
  const published = useRef(onPublished);
  useEffect(() => {published.current = onPublished;}, [onPublished]);
  useEffect(() => { mounted.current = true; return () => { mounted.current = false; }; }, []);
  useEffect(() => {
    const refresh = () => setReload(n => n + 1);
    const unsubscribe = subscribeProjectAccessInvalidation(scope => {
      if ((!account || scope.account === account) && scope.org === org && scope.project === project) {
        setJobs([]); setCanRetry(false); refresh();
      }
    });
    window.addEventListener("focus", refresh);
    return () => {unsubscribe(); window.removeEventListener("focus", refresh);};
  }, [account, org, project]);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const actor = account ?? (await getCurrentUser(client)).id;
        if (!active) return;
        const access = await loadProcessingAccess(client, org, project, actor);
        if (!active) return;
        if (!access.unrestricted || !access.canRead) throw Error("access");
        const {items} = await listProcessingJobs(client,org,project);
        if (!active) return;
        if (items.some(job => !belongsToProject(job, org, project))) throw Error("scope");
        setJobs(items);
        setCanRetry(!!account && activeProject && access.canEdit);
        setFault(false);
        const previous = observed.current;
        observed.current = new Map(items.map(job => [job.id, job.status]));
        if (items.some(job => job.status === "succeeded" && job.output_layer_id && previous.get(job.id) !== "succeeded" &&
            (previous.has(job.id) || (latest && belongsToProject(latest, org, project) && sameJob(latest, job))))) {
          published.current?.();
        }
        if (items.some(job => job.status === "queued" || job.status === "running")) timer = setTimeout(poll, 3000);
      } catch {
        if (active) {setJobs([]); setCanRetry(false); setFault(true);}
      } finally {if (active) setLoading(false);}
    }
    void poll();
    return () => {active = false; clearTimeout(timer);};
  }, [account, activeProject, client, org, project, latest, reload]);

  async function retry(reviewed: ProcessingJob) {
    if (!account || !canRetry || !retryableAttempt(reviewed) || activeRequest.current) return;
    activeRequest.current = true;
    setSending(true);
    setNotice("");
    const key = "ovg:processing:retry:" + JSON.stringify([account, org, project, reviewed.id]);
    try {
      if (!navigator.locks) throw Error(t("Trình duyệt không hỗ trợ khóa liên tab.", "Cross-tab locking is unavailable."));
      await navigator.locks.request(key, {ifAvailable: true}, async lock => {
        if (!lock) throw Error(t("Một tab khác đang xử lý yêu cầu.", "Another tab is handling this retry."));
        const [access, current, csrf] = await Promise.all([loadProcessingAccess(client, org, project, account),
          client.request<ProcessingJob>(projectApiPath(org, project) + "/processing/jobs/" + encodeURIComponent(reviewed.id)),
          loadCsrfToken(client)]);
        if (!mounted.current) return;
        if (!access.unrestricted || !access.canEdit || !belongsToProject(current, org, project) ||
            !sameAttempt(reviewed, current) || !retryableAttempt(current)) {
          throw Error(t("Quyền hoặc lần chạy đã đổi.", "Access or attempt changed."));
        }
        if (localStorage.getItem(key) === String(current.attempt_count)) {
          throw Error(t("Lần chạy này đang chờ máy chủ xác nhận.", "This attempt is awaiting server reconciliation."));
        }
        localStorage.setItem(key, String(current.attempt_count));
        const receipt = await retryProcessingJob(client, org, project, current.id, csrf);
        if (!belongsToProject(receipt, org, project) || !sameJob(current, receipt) || receipt.attempt_count !== current.attempt_count + 1) {
          throw Error(t("Chưa xác minh được biên nhận.", "The retry receipt could not be verified."));
        }
        localStorage.removeItem(key);
        if (mounted.current) setNotice(t("Đã nhận biên nhận cho lần chạy ", "Received attempt receipt ") + receipt.attempt_count);
      });
    } catch (error) {
      if (mounted.current) setNotice(error instanceof Error && !(error instanceof ApiError) ? error.message :
        t("Kiểm tra trạng thái trên máy chủ trước khi thử lại.", "Reconcile the server state before retrying."));
    } finally {
      activeRequest.current = false;
      if (mounted.current) {setSending(false); setReload(n => n + 1);}
    }
  }

  return <div className="desk-gis-results">
    <Button size="small" loading={loading} onClick={() => {setLoading(true); setReload(n => n + 1);}}>
      {t("Làm mới lịch sử", "Refresh job history")}</Button>
    {fault && <p role="alert">{t("Không đọc được lịch sử của dự án.", "Project job history is unavailable.")}</p>}
    {!loading && !fault && !jobs.length && <p>{t("Dự án chưa có tác vụ xử lý.", "This project has no processing jobs.")}</p>}
    {notice && <p role="status">{notice}</p>}
    {jobs.map(job => <details key={job.id} className="desk-job-row">
      <summary><strong>{job.output_name}</strong> · {lang === "vi" ? taskLabel[job.status] : job.status}</summary>
      <dl className="desk-toolbox-result">
        <div><dt>{t("Thuật toán", "Algorithm")}</dt><dd>{lang === "vi" ? gisTools[job.algorithm_id] : job.algorithm_id}</dd></div>
        <div><dt>{t("Mã tác vụ", "Job ID")}</dt><dd>{job.id}</dd></div>
        <div><dt>{t("Mã thao tác", "Operation")}</dt><dd>{job.operation_id}</dd></div>
        <div><dt>{t("Lần chạy", "Attempt")}</dt><dd>{job.attempt_count}</dd></div>
        <div><dt>CRS</dt><dd>EPSG:{job.output_crs}</dd></div>
        {job.feature_count != null && <div><dt>{t("Đối tượng", "Features")}</dt><dd>{job.feature_count.toLocaleString(lang)}</dd></div>}
        {job.output_layer_id && <div><dt>{t("Lớp kết quả", "Output layer")}</dt><dd>{job.output_layer_id}</dd></div>}
      </dl>
      {job.error_message && <p>{job.error_code} · {job.error_message}</p>}
      {canRetry && retryableAttempt(job) && <Button size="small" disabled={sending} onClick={() => void retry(job)}>
        {t("Thử lại trên máy chủ", "Retry on server")}</Button>}
      {onOutput && job.status === "succeeded" && job.output_layer_id && <Button size="small" onClick={() => onOutput(job)}>
        {t("Xem lớp kết quả", "Inspect output layer")}</Button>}
    </details>)}
  </div>;
}
