import {readCamera,type CameraResume} from "../../../../../web-next/src/map-render-plan";
export interface Member {id: string; display_name: string}
export interface Message {
  id: string; author_id: string; recipient_id: string | null; author_name: string;
  created_at: string; body: string; source_id?: string | null; feature_id?: string | null;
}
export type TaskStatus = "todo" | "in_progress" | "done";
export interface Task {
  longitude:number|null; latitude:number|null; creator_name:string;
  id: string; title: string; description: string; priority: string; due_date: string | null;
  assignee_name: string; assignee_id: string; creator_id: string; revision: number; status: TaskStatus;
  source_id?:string|null; feature_id?:string|null;
}
export function messagesFor<T extends Pick<Message, "author_id" | "recipient_id" | "source_id" | "feature_id">>(rows: T[], actor: string, peer: string): T[] {
  return rows.filter(row => row.source_id==null && row.feature_id==null && (peer
    ? (row.author_id === actor && row.recipient_id === peer) || (row.author_id === peer && row.recipient_id === actor)
    : row.recipient_id === null));
}
export function taskTransition(task: Pick<Task, "creator_id" | "assignee_id" | "revision" | "status">, actor: string, status: TaskStatus, base = task.revision) {
  if ((actor !== task.creator_id && actor !== task.assignee_id) || !Number.isSafeInteger(task.revision) ||
    task.revision < 1 || base !== task.revision || !["todo","in_progress","done"].includes(status) || task.status === status) return null;
  return {status, revision: task.revision};
}
export function activeLeases<T extends {expires_at: string}>(rows: T[], now: number) {
  return rows.filter(row => Date.parse(row.expires_at) > now);
}
export interface OnlinePeer {id: string; name: string; self: boolean; cursor?:[number,number]; color?:string; camera?:CameraResume}
export function presenceRoster(packet: unknown): OnlinePeer[] | null {
  if (!packet || typeof packet !== "object" || !("type" in packet) || packet.type !== "presence" ||
      !("self_id" in packet) || typeof packet.self_id !== "string" || !("users" in packet) || !Array.isArray(packet.users) || packet.users.length>2048) return null;
  const peers: OnlinePeer[] = [];
  for (const p of packet.users) {
    if (!p || typeof p.id !== "string" || typeof p.name !== "string" || typeof p.actor !== "string") return null;
    const peer:OnlinePeer={id:p.id,name:p.name,self:p.id===packet.self_id};
    if(Array.isArray(p.cursor) && p.cursor.length===2 && p.cursor.every(Number.isFinite) && Math.abs(p.cursor[0])<=180 && Math.abs(p.cursor[1])<=90){
      peer.cursor=[p.cursor[0],p.cursor[1]];
      peer.color=typeof p.color==="string" && /^#[0-9a-f]{6}$/i.test(p.color) ? p.color : "#087d76";
    }
    if(Array.isArray(p.view) && p.view.length===5){
      const [lng,lat,zoom,bearing,pitch]=p.view;
      const camera=readCamera({center:[lng,lat],zoom,bearing,pitch});
      if(camera)peer.camera=camera;
    }
    peers.push(peer);
  }
  return peers;
}
