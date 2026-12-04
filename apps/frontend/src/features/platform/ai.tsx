import {lazy, useCallback, useEffect, useRef, useState} from "react";
import {AiClient, type AiDiscovery} from "../../../../../packages/client-sdk/src/ai-platform";
import {ProjectAccess, label, readRights, useResult, type Context} from "./access";
import {closeTextSession, discoverMcp, keepTextSession, openTextSession, type Session} from "./mcp-session";
import {useMapBridge} from "./use-map-bridge";

const Copilot=lazy(()=>import("../../../../web-next/src/AiCopilotPanel").then(m=>({default:m.AiCopilotPanel})));

function Assistant({context:c}: {context:Context}) {
  const bridge=useMapBridge("copilot");
  const [mapMode,setMapMode]=useState(false);
  const metadata = useResult(discoverMcp);
  const live = useRef(true), session = useRef<Session | null>(null), busy = useRef(false);
  const job = useRef(""), expires = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const [catalog,setCatalog] = useState<AiDiscovery>(), [agent,setAgent] = useState(""), [task,setTask] = useState("");
  const [consent,setConsent] = useState(false), [working,setWorking] = useState(false);
  const [runId,setRunId] = useState(""), [unknown,setUnknown] = useState(false), [cancelSent,setCancelSent] = useState(false);
  const [message,setMessage] = useState(""), [answer,setAnswer] = useState("");
  const dispose = useCallback(() => {
    clearTimeout(expires.current);
    const current = session.current; session.current = null;
    if (current) {
      if (job.current) void new AiClient(current).cancel(job.current).catch(() => {});
      void closeTextSession(current);
    }
    job.current = "";
  }, []);
  useEffect(() => {live.current = true; return () => {live.current = false; dispose();};}, [dispose]);
  const disconnect = useCallback(() => {
    dispose();setCatalog(undefined);setAgent("");setTask("");setAnswer("");setConsent(false);setUnknown(false);setRunId("");setCancelSent(false);
  }, [dispose]);
  useEffect(() => {
    const current = session.current;
    if (!current || !catalog) return;
    const controller = new AbortController();
    let timer:ReturnType<typeof setTimeout>;
    async function heartbeat(s:Session) {
      try {await keepTextSession(s,controller.signal);}
      catch {
        if (!controller.signal.aborted && session.current === s) {
          const unresolved = job.current;
          disconnect();setMessage(label(c,"Mất phiên MCP. Đối chiếu tác vụ đang chờ.", "MCP session lost. Reconcile any pending run.")+" "+unresolved);
        }
        return;
      }
      if (!controller.signal.aborted && session.current === s) timer=setTimeout(() => void heartbeat(s),4000);
    }
    void heartbeat(current);
    return () => {controller.abort();clearTimeout(timer);};
  }, [catalog,disconnect,c.lang]);
  async function action(fn:() => Promise<void>) {
    if (busy.current) return;
    busy.current = true;setWorking(true);setMessage("");
    try {await fn();} catch(e) {if (live.current) setMessage(e instanceof Error ? e.message : "MCP");}
    finally {busy.current = false;if (live.current) setWorking(false);}
  }
  async function connect() {
    if (!metadata.value || !await readRights(c) || !live.current) throw Error("Project access unavailable");
    const opened = await openTextSession(c.project.organization_id,c.project.id);
    if (!live.current) {void closeTextSession(opened);return;}
    session.current = opened;
    expires.current = setTimeout(() => {disconnect(); setMessage(label(c,"Phiên MCP đã hết hạn.", "MCP session expired."));},opened.expires_in*1000);
    try {
      const data = await new AiClient(opened).discover();
      if (session.current !== opened) return;
      if (!Array.isArray(data.providers) || !Array.isArray(data.acp_agents)) throw Error("Invalid provider catalog");
      setCatalog(data); setAgent(data.acp_agents[0] ?? "");
    } catch(e) {if (session.current === opened) disconnect(); throw e;}
  }
  async function start() {
    const current=session.current;
    if (!current || !consent || !catalog?.acp_agents.includes(agent) || !task.trim() || !await readRights(c) || session.current !== current) return;
    setConsent(false);setAnswer("");setCancelSent(false);
    try {
      const receipt = await new AiClient(current).acp({agent, task:task.trim(), consent:true});
      if (receipt.state !== "running" || !receipt.run_id) throw Error("Invalid run receipt");
      if (session.current !== current) {void new AiClient(current).cancel(receipt.run_id).catch(() => {});return;}
      job.current=receipt.run_id;setRunId(receipt.run_id);
    } catch(e) {if (session.current === current) setUnknown(true);throw e;}
  }
  const poll = useCallback(async () => {
    const current=session.current, id=job.current;
    if (!id || !current) return;
    const status=await new AiClient(current).status(id);
    if (session.current !== current || job.current !== id) return;
    if (status.state === "done") {
      job.current="";setRunId("");setCancelSent(false);setAnswer(status.report.answer || status.report.stop);
      if (status.report.uncertain_call || status.report.unresolved_ticket) {
        setUnknown(true);setMessage(status.report.unresolved_ticket ?? status.report.uncertain_call ?? "");
      }
    }
  }, []);
  useEffect(() => {
    if (!runId) return;
    let stopped=false, timer:ReturnType<typeof setTimeout>;
    async function tick() {
      try {await poll();} catch {if (!stopped) setMessage(label(c,"Mất kết nối. Hãy kiểm tra trạng thái tác vụ.", "Connection lost. Check the run status."));return;}
      if (!stopped && job.current===runId) timer=setTimeout(() => void tick(),2000);
    }
    timer=setTimeout(() => void tick(),1000);
    return () => {stopped=true; clearTimeout(timer);};
  }, [runId,poll,c.lang]);
  return <section className="platform-pane">
    {mapMode ? <><button onClick={()=>setMapMode(false)}>{label(c,"Về trợ lý văn bản","Return to text assistant")}</button>
      <Copilot org={c.project.organization_id} pid={c.project.id} bridge={bridge} mode="gis" docked onDismiss={()=>setMapMode(false)}/></> : <>
    {metadata.value && !catalog && <button disabled={working} onClick={()=>setMapMode(true)}>{label(c,"Mở Copilot với bản đồ hiện tại","Open Copilot with current map")}</button>}
    {!metadata.value ? <p role="status">{metadata.value === undefined && !metadata.error ? "…" : label(c,"Chưa xác minh được MCP của máy chủ này.", "MCP metadata could not be verified for this host.")} <button onClick={metadata.refresh}>{label(c,"Kiểm tra lại", "Check again")}</button></p> : <>
      <p>MCP · <code>{location.origin}/mcp</code></p>
      {catalog ? <button disabled={working} onClick={disconnect}>{label(c,"Đóng phiên", "Disconnect")}</button> :
        <button disabled={working} onClick={() => void action(connect)}>{label(c,"Mở phiên và xem nhà cung cấp", "Connect and inspect providers")}</button>}
    </>}
    {catalog && <><ul>{catalog.providers.map(p => <li key={p.id}>{p.id} · {p.model}</li>)}</ul>
      {catalog.acp_agents.length > 0 && <fieldset disabled={working || !!runId || unknown}><legend>ACP</legend>
        <label>Agent <select value={agent} onChange={e => {setAgent(e.target.value);setConsent(false);}}>{catalog.acp_agents.map(a => <option key={a}>{a}</option>)}</select></label>
        <label>{label(c,"Yêu cầu", "Request")} <textarea maxLength={16000} value={task} onChange={e => {setTask(e.target.value);setConsent(false);}}/></label>
        <label><input type="checkbox" checked={consent} onChange={e => setConsent(e.target.checked)}/>{label(c,"Cho phép gửi nội dung trên tới agent đã chọn.", "Send this text to the selected agent.")}</label>
        <button disabled={!consent || !task.trim()} onClick={() => void action(start)}>{label(c,"Gửi yêu cầu", "Send request")}</button></fieldset>}
    </>}
    {runId && <p role="status"><code>{runId}</code> <button disabled={working} onClick={() => void action(poll)}>{label(c,"Trạng thái", "Check status")}</button>
      <button disabled={working || cancelSent} onClick={() => void action(async () => {
        const s=session.current; if (!s) return;
        const reply=await new AiClient(s).cancel(runId);
        if (session.current===s && job.current===runId && reply.state==="cancel_requested") setCancelSent(true);
      })}>{cancelSent ? label(c,"Đã gửi yêu cầu hủy", "Cancellation requested") : label(c,"Yêu cầu hủy", "Request cancellation")}</button></p>}
    {unknown && <p role="alert">{label(c,"Chưa xác minh được kết quả. Đối chiếu phiên trước khi gửi lại.", "Outcome unknown. Reconcile the session before resubmitting.")}</p>}
    {message && <p role="alert">{message}</p>}{answer && <pre>{answer}</pre>}</>}
  </section>;
}
export default function Ai(c:Context) {
  return <ProjectAccess context={c}>{() => <Assistant context={c}/>}</ProjectAccess>;
}
