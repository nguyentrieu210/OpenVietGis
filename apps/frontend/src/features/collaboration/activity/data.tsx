import {useEffect, useRef, useState} from "react";
import {loadCsrfToken} from "../../../project-data";
import {access, accessLost, failure, type Scope, type T} from "./client";
import {ApiError} from "../../../../../../packages/client-sdk/src/http";

export interface Tools {scope: Scope; tick: number; deny: () => void; refresh: () => void; edit: boolean; t: T}

/** Each result belongs to its exact query, including private recipient or feature. */
export function useRead<T>(key: string, load: (signal: AbortSignal) => Promise<T>, tools: Tools) {
  const {tick,deny,t,scope} = tools;
  const [state,setState] = useState<{key:string; tick:number; value?:T; error?:string}>();
  const latest = useRef(load);
  useEffect(() => {latest.current = load;});
  useEffect(() => {
    const ac = new AbortController();
    void latest.current(ac.signal).then(value => {
      if (!ac.signal.aborted) setState({key,tick,value});
    }).catch(e => {
      if (ac.signal.aborted) return;
      setState({key,tick,error:failure(e,t)});
      if (accessLost(e)) deny();
    });
    return () => ac.abort();
  },[key,tick,deny,t,scope.client,scope.accountId]);
  return state?.key === key ? state : undefined;
}

export function useWrite({scope,deny,refresh,edit,t}: Tools, readOnly=false, roomAccess?: (signal:AbortSignal)=>Promise<boolean>) {
  const request = useRef<AbortController | null>(null);
  const [busy,setBusy] = useState(false);
  const [error,setError] = useState("");
  const [unknown,setUnknown] = useState(false);
  const onVerified=useRef<(()=>void)|undefined>(undefined);
  useEffect(() => () => request.current?.abort(),[]);
  async function submit(send:(signal:AbortSignal)=>Promise<void>, done?:()=>void) {
    if (!edit || unknown || request.current) return;
    const ac = new AbortController();
    request.current = ac;
    setBusy(true); setError("");
    let sent = false;
    try {
      const authorized = roomAccess ? await roomAccess(ac.signal) :
        await access(scope,ac.signal).then(p=>p.read && p.edit).catch(e=>{if(!ac.signal.aborted)deny();throw e;});
      if (!authorized) { deny(); return; }
      await loadCsrfToken(scope.client);
      ac.signal.throwIfAborted();
      sent = true;
      await send(ac.signal);
      ac.signal.throwIfAborted();
      done?.();
      refresh();
    } catch (e) {
      if (ac.signal.aborted) return;
      if (accessLost(e)) { deny(); return; }
      // Chat and tasks have no idempotent operation receipt. Never resubmit on a transport failure.
      if (!readOnly && sent && (!(e instanceof ApiError) || e.status >= 500)) {
        setUnknown(true);
        onVerified.current=done;
        setError(t("Chưa có biên nhận. Làm mới và xác nhận khi tìm thấy kết quả tương ứng trên máy chủ.",
          "No receipt received. Refresh and confirm once a matching result appears on the server."));
      } else setError(failure(e,t));
      refresh();
    } finally {
      request.current = null;
      if (!ac.signal.aborted) setBusy(false);
    }
  }
  return {submit,busy,error,unknown,acknowledge:()=>{
    if(!unknown)return;
    onVerified.current?.();onVerified.current=undefined;setUnknown(false);setError("");
  }};
}
