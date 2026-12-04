import {lazy, Suspense, useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {loadCsrfToken} from "../../project-data";
import {cadRelayOrigin, openCadEditor, type CadEditorHandle} from "../../../../../packages/spatial-workspace/src/cad-editor";
import {validLink, type CadLink} from "../../../../web-next/src/TileFeaturePanel";
import {cadDigest, CAD_RELAY_BYTES, CAD_STORAGE_BYTES, readCadResponse, validCadVersion, verifyCadReceipt, type CadFileVersion} from "./CadVersion";
import {SceneAccess} from "./SceneAccess";
import {loadProcessingAccess} from "./processing-access";
import {appendReceiptInHistory, cadCreateCandidates, cadIntent, cadScopeKey, readCadIntents, reserveCadIntent, retireCadIntent, type CadPending} from "./CadPending";
import "./ScenePanel.css";

const Georeference = lazy(() => import("../../../../web-next/src/cad/CadGeorefPanel").then(m => ({default: m.CadGeorefPanel})));
type VaultProps = WorkbenchFeatureContext & {path: string; canEdit: boolean; expire: () => void};
export function CadPanel(ctx: WorkbenchFeatureContext) {
  return <SceneAccess {...ctx}>{(path, canEdit, expire) =>
    <CadVault {...ctx} path={path + "/cad/documents"} canEdit={canEdit} expire={expire}/>}</SceneAccess>;
}

function CadVault({client, path, accountId, project, canEdit, expire, lang, refreshLayers, layers, selectLayer}: VaultProps) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [items, setItems] = useState<CadFileVersion[]>([]), [versions, setVersions] = useState<CadFileVersion[]>([]);
  const [id, setId] = useState(""), [version, setVersion] = useState(0), [file, setFile] = useState<File | null>(null);
  const [message, setMessage] = useState(""), [busy, setBusy] = useState(false), [revision, reload] = useState(0);
  const [editor, setEditor] = useState<CadFileVersion | null>(null), [georef, setGeoref] = useState<CadFileVersion | null>(null);
  const [pending, setPending] = useState<CadPending[]>([]), [journalError, setJournalError] = useState(false);
  const [candidates, setCandidates] = useState<Record<string,CadFileVersion[]>>({});
  const [nativeStatus, setNativeStatus] = useState("");
  const scope = {account:accountId, org:project.organization_id, project:project.id};
  const journalKey = cadScopeKey(scope);
  const abort = useRef<AbortController | null>(null), flight = useRef(false);
  const latest = items.find(d => d.id === id), selected = versions.find(d => d.id === id && d.version === version);
  const origin = cadRelayOrigin(import.meta.env.VITE_OVG_CAD_RELAY_ORIGIN);
  const failure = (error: unknown) => {
    const status = (error as {status?: number})?.status;
    if (status === 401 || status === 403) {expire(); return;}
    if (error instanceof Error && error.message === "CAD_RECEIPT_PENDING") {
      readJournal();
      setMessage(t("Lần gửi này đang chờ đối soát. Chọn Đối chiếu lịch sử bên dưới.",
        "This submission is awaiting reconciliation. Use Check version history below."));
      return;
    }
    setMessage(status === 409 ? t("Phiên bản đã đổi. Tải lại lịch sử.", "The version changed. Reload history.") :
      error instanceof Error ? error.message : t("Không đọc được kho CAD.", "CAD vault unavailable."));
  };
  const readJournal = () => {
    try {setPending(readCadIntents(localStorage,journalKey)); setJournalError(false);}
    catch {setJournalError(true);}
  };
  useEffect(() => {
    readJournal();
    const changed = (event: StorageEvent) => {if (event.key === journalKey || event.key === null) readJournal();};
    window.addEventListener("storage",changed);
    return () => window.removeEventListener("storage",changed);
  }, [journalKey]);
  async function changeJournal(action: () => void, signal: AbortSignal) {
    if (!navigator.locks) throw Error(t("Host thiếu khóa ghi liên tab.", "Cross-tab write locking is unavailable."));
    await navigator.locks.request(journalKey, () => {action();});
    if (!signal.aborted) readJournal();
  }
  useEffect(() => {
    const controller = new AbortController(); abort.current = controller;
    return () => {controller.abort();};
  }, [client, path]);
  useEffect(() => {
    const a = new AbortController();
    void client.request<{items: CadFileVersion[]}>(path, {signal: a.signal, cache: "no-store"}).then(reply => {
      if (!a.signal.aborted) setItems(reply.items.filter(validCadVersion));
    }).catch(e => {if (!a.signal.aborted) {setItems([]); failure(e);}});
    return () => a.abort();
  }, [client, path, revision]);
  useEffect(() => {
    if (!id) return;
    const a = new AbortController();
    setVersions([]); setVersion(0);
    void client.request<{items: CadFileVersion[]}>(path + "/" + encodeURIComponent(id) + "/versions", {signal: a.signal, cache: "no-store"}).then(reply => {
      if (a.signal.aborted) return;
      const history = reply.items.filter(d => validCadVersion(d) && d.id === id).sort((x,y) => y.version - x.version);
      setVersions(history); setVersion(history[0]?.version ?? 0);
    }).catch(e => {if (!a.signal.aborted) failure(e);});
    return () => a.abort();
  }, [client, path, id, revision]);
  useEffect(() => {
    if (!("__TAURI__" in window)) return;
    let active = true;
    void import("../../../../web-next/src/desktop/transport").then(m => m.nativeCad.status()).then(s => {
      if (active) setNativeStatus(s.available ? t("OpenCAD Native khả dụng trong dự án local.", "Native OpenCAD is available for a local project.") :
        t("Host chưa có OpenCAD Native.", "Native OpenCAD is unavailable on this host."));
    }).catch(() => {if (active) setNativeStatus(t("Chưa xác minh được OpenCAD Native.", "Could not verify native OpenCAD."));});
    return () => {active = false;};
  }, [lang]);
  async function run(action: (signal: AbortSignal) => Promise<void>) {
    const signal = abort.current?.signal;
    if (!signal || signal.aborted || flight.current) return;
    flight.current = true; setBusy(true); setMessage("");
    try {await action(signal);} catch (e) {if (!signal.aborted) failure(e);}
    finally {flight.current = false; if (!signal.aborted) setBusy(false);}
  }
  const download = (pin: CadFileVersion) => run(async signal => {
    const bytes = await readVersion(client, path, pin, signal);
    if (signal.aborted) return;
    const url = URL.createObjectURL(new Blob([bytes])), a = document.createElement("a");
    a.href = url; a.download = pin.filename; a.click(); setTimeout(() => URL.revokeObjectURL(url), 1000);
  });
  const upload = (parent?: CadFileVersion) => run(async signal => {
    if (!canEdit || !file || journalError || !file.size || file.size > CAD_STORAGE_BYTES) return;
    if (parent && (parent.version >= 20 || file.name.split(".").pop()?.toLowerCase() !== parent.format)) return;
    const sha = await cadDigest(await file.arrayBuffer());
    const intent = cadIntent(scope,file,sha,parent);
    const form = new FormData(); form.set("file", file, parent?.filename ?? file.name);
    if (parent) form.set("expected_version", String(parent.version));
    const access = await loadProcessingAccess(client,scope.org,scope.project,accountId);
    if (signal.aborted) return;
    if (!access.canEdit || !access.unrestricted) {expire(); return;}
    await loadCsrfToken(client);
    if (signal.aborted) return;
    await changeJournal(() => {signal.throwIfAborted(); reserveCadIntent(localStorage,journalKey,intent);},signal);
    if (signal.aborted) {
      await changeJournal(() => retireCadIntent(localStorage,journalKey,intent),signal);
      return;
    }
    const saved = await client.request<CadFileVersion>(parent ? path + "/" + parent.id + "/versions" : path,
      {method: "POST", body: form, signal}).catch(async e => {
        if ([400,401,403,404,409,413,422].includes(e?.status)) {
          await changeJournal(() => retireCadIntent(localStorage,journalKey,intent),signal);
        }
        throw e;
      });
    verifyCadReceipt(saved, file, sha, parent);
    await changeJournal(() => retireCadIntent(localStorage,journalKey,intent),signal);
    if (signal.aborted) return;
    setId(saved.id); setFile(null); reload(n => n + 1);
    setMessage(t("Đã xác minh phiên bản ", "Verified version ") + saved.version);
  });
  const review = (intent: CadPending) => run(async signal => {
    const history = (doc: string) => client.request<{items:CadFileVersion[]}>(path + "/" + encodeURIComponent(doc) + "/versions", {signal,cache:"no-store"});
    if (intent.parent) {
      const receipt = appendReceiptInHistory(intent,(await history(intent.parent.id)).items);
      if (signal.aborted) return;
      if (!receipt) {
        setMessage(t("Lịch sử chưa khớp cả phiên bản cha lẫn nội dung kế tiếp.", "History does not yet verify both the parent and successor content."));
        return;
      }
      await changeJournal(() => retireCadIntent(localStorage,journalKey,intent),signal);
      if (!signal.aborted) {
        setId(receipt.id); reload(n => n + 1);
        setMessage(t("Lịch sử đã xác minh nội dung ở v", "History verifies the content at v") + receipt.version);
      }
      return;
    }
    const docs = (await client.request<{items:CadFileVersion[]}>(path, {signal,cache:"no-store"})).items;
    const selectedHistory = id ? (await history(id)).items : [];
    if (signal.aborted) return;
    const byId = new Map(cadCreateCandidates(intent,[...docs,...selectedHistory]).map(v => [v.id,v]));
    setItems(docs.filter(validCadVersion));
    setCandidates(old => ({...old,[intent.nonce]:[...byId.values()]}));
    setMessage(t("Đã kiểm tra mục mới nhất trong kho và lịch sử tài liệu đang chọn. Có thể chọn tài liệu khác để đối chiếu v1.",
      "Checked current vault entries and the selected document history. Select another document to inspect its v1."));
  });
  if (editor && origin) return <CadReadOnly {...{client, path, pin:editor, origin, lang, expire, layers, selectLayer}} close={() => setEditor(null)}/>;
  if (georef && canEdit) return <Suspense fallback={<progress/>}><Georeference client={client} path={path} document={georef}
    canEdit={canEdit} close={() => setGeoref(null)} expire={expire} onImported={() => {setGeoref(null); refreshLayers();}}/></Suspense>;
  return <section className="ovg-processing-spatial" aria-label="OpenCAD Studio">
    <fieldset disabled={busy}><legend>{t("Kho bản vẽ", "Drawing vault")}</legend>
      <label>{t("Tài liệu", "Document")} <select value={id} onChange={e => {setId(e.target.value); setFile(null); setVersion(0); setVersions([]);}}>
        <option value="">{t("Chọn bản vẽ", "Select drawing")}</option>{items.map(d => <option key={d.id} value={d.id}>{d.filename} · v{d.version}</option>)}</select></label>
      <button onClick={() => reload(n => n + 1)}>{t("Tải lại kho", "Refresh vault")}</button>
      {latest && <label>{t("Phiên bản", "Version")} <select value={version} onChange={e => setVersion(Number(e.target.value))}>{versions.map(d =>
        <option key={d.version} value={d.version}>v{d.version} · {d.created_at}</option>)}</select></label>}
      {selected && <><small>{selected.byte_size.toLocaleString()} B · SHA-256 <code>{selected.sha256}</code></small>
        <button onClick={() => void download(selected)}>{t("Tải bản đã kiểm SHA", "Download verified drawing")}</button>
        {origin && selected.byte_size <= CAD_RELAY_BYTES && /^[^/\\\x00-\x1f\x7f]{1,175}\.(dxf|dwg)$/i.test(selected.filename) &&
          <Button size="small" type="primary" onClick={() => setEditor(selected)}>OpenCAD Studio · {t("chỉ đọc", "read only")}</Button>}
        {canEdit && selected.format === "dxf" && <button onClick={() => setGeoref(selected)}>{t("Định vị DXF và nhập lớp", "Georeference DXF and import layer")}</button>}
        {!origin && <small>{t("Host chưa cấu hình origin relay OpenCAD.", "This host has no configured OpenCAD relay origin.")}</small>}
        {selected.byte_size > CAD_RELAY_BYTES && <small>{t("Bản vẽ vượt giới hạn relay 25 MiB.", "Drawing exceeds the 25 MiB relay limit.")}</small>}</>}
    </fieldset>
    {canEdit && <fieldset disabled={busy || journalError}><legend>{t("Nhập vào dự án", "Upload to project")}</legend>
      <label>DXF / DWG ≤ 50 MiB <input type="file" accept=".dxf,.dwg" onChange={e => {setFile(e.target.files?.[0] ?? null); e.target.value = "";}}/></label>
      {file && <small>{file.name} · {file.size.toLocaleString()} B</small>}
      <button disabled={!file || !file.size || file.size > CAD_STORAGE_BYTES || !/\.(dxf|dwg)$/i.test(file.name)} onClick={() => void upload()}>{t("Tạo tài liệu", "Create document")}</button>
      {latest && selected?.version === latest.version && <button disabled={!file || !file.size || file.size > CAD_STORAGE_BYTES || file.name.split(".").pop()?.toLowerCase() !== latest.format || latest.version >= 20}
        onClick={() => void upload(latest)}>{t("Thêm phiên bản sau v", "Append version after v")}{latest.version}</button>}
    </fieldset>}
    {journalError && <p role="alert">{t("Không đọc được nhật ký gửi CAD của tài khoản trên thiết bị này.", "Cannot read this account’s local CAD submission journal.")}</p>}
    {!!pending.length && <fieldset><legend>{t("Đang chờ đối soát", "Awaiting reconciliation")}</legend>
      {pending.map(intent => <div key={intent.nonce}><strong>{intent.name}</strong> · {intent.size.toLocaleString()} B
        <small>SHA-256 <code>{intent.sha}</code></small>
        <small>{intent.parent ? intent.parent.id + " · v" + intent.parent.version + " → v" + (intent.parent.version+1) :
          t("Tạo tài liệu · máy chủ cấp ID. Tên và SHA trùng chỉ xác định ứng viên.", "Create document · server assigns its ID. Matching names and hashes identify candidates only.")}</small>
        <button disabled={busy} onClick={() => void review(intent)}>{t("Đối chiếu lịch sử", "Check version history")}</button>
        {candidates[intent.nonce]?.length === 0 && <small>{t("Chưa thấy ứng viên trong phạm vi vừa kiểm tra.", "No candidates found among the versions checked.")}</small>}
        {candidates[intent.nonce]?.map(v => <small key={v.id}>{t("Ứng viên", "Candidate")} · {v.id} · v{v.version}</small>)}
      </div>)}</fieldset>}
    <small>{nativeStatus}</small><p role="status">{busy ? t("Đang xử lý…", "Working…") : message}</p>
  </section>;
}

async function readVersion(client: WorkbenchFeatureContext["client"], path: string, pin: CadFileVersion, signal: AbortSignal) {
  const response = await client.requestRaw(path + "/" + pin.id + "/versions/" + pin.version + "/download", {signal, cache:"no-store"});
  return readCadResponse(pin, response);
}

function CadReadOnly({client, path, pin, origin, close, lang, expire, layers, selectLayer}: Pick<VaultProps, "client" | "path" | "lang" | "expire" | "layers" | "selectLayer"> &
  {pin: CadFileVersion; origin: string; close: () => void}) {
  const host = useRef<HTMLDivElement>(null), [message, setMessage] = useState(""), [handle, setHandle] = useState<string | null>(null);
  const [links, setLinks] = useState<CadLink[]>([]);
  useEffect(() => {
    const a = new AbortController(); let relay: CadEditorHandle | undefined;
    void (async () => {
      const bytes = await readVersion(client, path, pin, a.signal);
      if (a.signal.aborted || !host.current) return;
      relay = await openCadEditor(host.current, {origin, bytes, name:pin.filename, readOnly:true}, {
        onDirty() {}, onSaving() {}, onSelection: value => {if (!a.signal.aborted) {setHandle(value); setLinks([]);}},
        async onSave() {throw new Error("CAD_READ_ONLY");}, onError: msg => {if (!a.signal.aborted) setMessage(msg);},
      }, a.signal);
      if (a.signal.aborted) relay.dispose();
    })().catch(e => {if (!a.signal.aborted) {if (e?.status === 401 || e?.status === 403) expire(); else setMessage(String(e));}});
    return () => {a.abort(); relay?.dispose();};
  }, [client, path, pin, origin]);
  useEffect(() => {
    if (!handle) return;
    const a = new AbortController();
    void client.request<{items: CadLink[]}>(path + "/" + pin.id + "/versions/" + pin.version + "/links?handle=" + encodeURIComponent(handle), {signal:a.signal, cache:"no-store"})
      .then(r => {if (!a.signal.aborted) setLinks(r.items.filter(l => validLink(l) && l.document_id === pin.id && l.version === pin.version && l.handle.toUpperCase() === handle));})
      .catch(e => {if (!a.signal.aborted) {if (e?.status === 401 || e?.status === 403) expire(); else setMessage(String(e));}});
    return () => a.abort();
  }, [client, path, pin, handle]);
  return <section className="ovg-processing-spatial"><button onClick={close}>{lang === "vi" ? "Về kho bản vẽ" : "Back to vault"}</button>
    <strong>{pin.filename} · v{pin.version}</strong><div ref={host} className="ovg-processing-renderer"/>
    {handle && <span>Handle {handle}</span>}{links.map(l => <button key={JSON.stringify([l.layer_id,l.feature_id,l.handle])}
      disabled={!l.original_revision || !layers.some(x => x.id === l.layer_id && x.source_id === l.source_id && x.source.content_revision === l.content_revision && x.source.schema_revision === l.schema_revision)}
      onClick={() => selectLayer(l.layer_id)}>{l.layer_name} · {l.feature_id}</button>)}
    <p role="status">{message}</p></section>;
}
