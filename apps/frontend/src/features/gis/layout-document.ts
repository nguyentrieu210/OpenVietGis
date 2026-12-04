import type {Camera} from "../../../../web-next/src/cartography/LayoutRender";

export type LayoutItem = {
  id:string; kind:"map"|"text"|"legend"|"north"|"scale"|"rect"; x:number; y:number; w:number; h:number;
  text:string; font_size:number; color:string; border:boolean; grid:boolean; locked?:boolean; camera:Camera|null; map_id:string|null;
};
export type LayoutDocument = {version:1; paper:"A0"|"A1"|"A2"|"A3"|"A4"; landscape:boolean; dpi:150|300; items:LayoutItem[]};
export type SavedLayoutDocument = {id:string;name:string;document:LayoutDocument;revision:number};
const uuid=(v:unknown):v is string=>typeof v==="string" && /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i.test(v);
const record=(v:unknown):v is Record<string,unknown>=>!!v && typeof v==="object" && !Array.isArray(v);
const only=(v:Record<string,unknown>,keys:string[])=>Object.keys(v).every(k=>keys.includes(k));
const numeric=(v:unknown):v is number=>typeof v==="number" && Number.isFinite(v);
function validItem(v:unknown):v is LayoutItem {
  if(!record(v) || !only(v,["id","kind","x","y","w","h","text","font_size","color","border","grid","locked","camera","map_id"]) ||
    !uuid(v.id) || typeof v.kind!=="string" || !["map","text","legend","north","scale","rect"].includes(v.kind) || !["x","y","w","h","font_size"].every(k=>numeric(v[k])) ||
    typeof v.text!=="string" || [...v.text].length>500 || typeof v.color!=="string" || !/^#[0-9a-f]{6}$/i.test(v.color) ||
    typeof v.border!=="boolean" || typeof v.grid!=="boolean" || (v.locked!==undefined && typeof v.locked!=="boolean") ||
    !(v.map_id===null || uuid(v.map_id)))return false;
  const c=v.camera, keys=["lng","lat","zoom","bearing","reference_width"];
  return v.kind==="map" ? record(c) && only(c,keys) && keys.every(k=>numeric(c[k])) : c===null;
}

/** Accept the LayoutDesigner JSON handoff. Rust owns page geometry, inter-frame references and the normalized persisted record. */
export function parseLayoutDocument(value:unknown):LayoutDocument {
  if(!record(value) || !only(value,["version","paper","landscape","dpi","items"]) || value.version!==1 ||
    typeof value.paper!=="string" || !["A0","A1","A2","A3","A4"].includes(value.paper) || typeof value.landscape!=="boolean" ||
    (value.dpi!==150 && value.dpi!==300) || !Array.isArray(value.items) || !value.items.length || value.items.length>40 ||
    !value.items.every(validItem) || new Set(value.items.map(i=>i.id)).size!==value.items.length)
    throw Error("Tài liệu phải theo định dạng mẫu JSON của Layout Designer.");
  const frames=value.items.filter(i=>i.kind==="map");
  if(!frames.length || frames.length>4)throw Error("Mẫu cần từ một đến bốn khung bản đồ.");
  return value as LayoutDocument;
}

/** JSONB may reorder object keys and Rust omits locked=false. Keep the comparison independent of serialization order. */
export function sameLayoutDocument(a:LayoutDocument,b:LayoutDocument) {
  return a.paper===b.paper && a.landscape===b.landscape && a.dpi===b.dpi && a.items.length===b.items.length &&
    a.items.every((i,n)=>{
      const j=b.items[n], c=i.camera, d=j.camera;
      return (["id","kind","x","y","w","h","text","font_size","color","border","grid","map_id"] as const).every(k=>i[k]===j[k]) &&
        !!i.locked===!!j.locked && (c && d ? (["lng","lat","zoom","bearing","reference_width"] as const).every(k=>c[k]===d[k]) : c===d);
    });
}

export function parseSavedLayout(value:unknown):SavedLayoutDocument {
  if(!record(value) || !uuid(value.id) || typeof value.name!=="string" || !value.name.trim() ||
    !numeric(value.revision) || !Number.isSafeInteger(value.revision) || value.revision<1)throw Error("Phiếu mẫu dàn trang không hợp lệ.");
  return {id:value.id,name:value.name,revision:value.revision,document:parseLayoutDocument(value.document)};
}
export function parseLayoutCatalog(value:unknown):SavedLayoutDocument[] {
  if(!record(value) || !Array.isArray(value.items) || value.items.length>50)throw Error("Danh mục mẫu dàn trang không hợp lệ.");
  const rows=value.items.map(parseSavedLayout);
  if(new Set(rows.map(r=>r.id)).size!==rows.length)throw Error("Trùng mã mẫu dàn trang.");
  return rows;
}
