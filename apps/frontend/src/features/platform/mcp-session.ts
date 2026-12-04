import type {AiWorkspaceSession} from "../../../../../packages/client-sdk/src/ai-platform";
import {validSession} from "../../../../web-next/src/ai-copilot/session-guard.js";
import {verifiedMcp} from "./policy.ts";

const uuid = /^[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}$/i;
export type Session = AiWorkspaceSession & {expires_in:number};
const options = {mode:"same-origin", cache:"no-store", redirect:"error"} as const;

export async function discoverMcp() {
  const res = await fetch("/.well-known/oauth-protected-resource/mcp", {
    ...options, credentials:"omit", headers:{Accept:"application/json"}
  });
  return res.ok && !!res.headers.get("content-type")?.includes("application/json") &&
    verifiedMcp(await res.json(),location.origin);
}

export async function openTextSession(org:string, project:string):Promise<Session> {
  const res = await fetch("/ai-copilot/sessions",{...options,method:"POST",credentials:"same-origin",
    headers:{"Content-Type":"application/json","X-OVG-AI":"1"},
    body:JSON.stringify({organization_id:org,project_id:project,workspace_mode:"gis"})});
  if (!res.ok) throw Error("MCP HTTP "+res.status);
  const session:Session = await res.json();
  if (!validSession(session) || !uuid.test(session.session_id)) throw Error("Invalid MCP session");
  return session;
}

export function closeTextSession(session:Session) {
  return fetch("/ai-copilot/sessions/"+encodeURIComponent(session.session_id)+"/close",{
    ...options, method:"POST", credentials:"same-origin", keepalive:true,
    headers:{"Content-Type":"application/json","X-OVG-AI":"1","X-OVG-Bridge":session.browser_token}, body:"{}"
  }).catch(() => undefined);
}

// The MCP server requires a heartbeat within 15 seconds. A text-only ACP session
// has no map adapter, so explicitly deny any map ticket claimed by this poll.
export async function keepTextSession(session:AiWorkspaceSession, signal:AbortSignal, transport:typeof fetch = fetch) {
  if (!uuid.test(session.session_id)) throw Error("Invalid MCP session ID");
  const base="/ai-copilot/sessions/"+session.session_id;
  const init = {method:"POST",credentials:"same-origin",mode:"same-origin",cache:"no-store",redirect:"error",signal,
    headers:{"Content-Type":"application/json","X-OVG-AI":"1","X-OVG-Bridge":session.browser_token}} as const;
  const poll = await transport(base+"/poll",{...init,body:"{}"});
  if (!poll.ok) throw Error("MCP HTTP "+poll.status);
  const {command} = await poll.json();
  if (command === null) return;
  if (typeof command?.id !== "string" || !uuid.test(command.id)) throw Error("Invalid MCP command");
  const denied = await transport(base+"/commands/"+command.id+"/ack",{...init,body:JSON.stringify({ok:false,result:null})});
  if (!denied.ok || (await denied.json()).accepted !== true) throw Error("MCP acknowledgement unavailable");
}
