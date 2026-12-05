import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import type {CadFileVersion} from "./CadEditorPanel";
import {parseDxf} from "./native-dxf.ts";

const DB="ovg-cad-drafts-v1",STORE="drafts",MAX_BYTES=4*1024*1024,MAX_AGE=7*24*60*60*1000;
export type CadDraft={key:string;scope:ProjectScope;documentId:string;version:number;sha256:string;text:string;saved:number;bytes:number};
type DraftDocument=Pick<CadFileVersion,"id"|"version"|"sha256">;
type DraftRead=
 | {kind:"ready";draft:CadDraft|null;update:(text:string|null)=>Promise<boolean>}
 | {kind:"preserved"|"unavailable"};
const key=(scope:ProjectScope,doc:DraftDocument)=>JSON.stringify([scope.accountId,scope.organizationId,scope.projectId,doc.id,doc.version]);
const accountGeneration=new Map<string,number>();
let opening:Promise<IDBDatabase>|undefined;
function db(){
 if(!opening)opening=new Promise<IDBDatabase>((resolve,reject)=>{
  const r=indexedDB.open(DB,1);
  r.onupgradeneeded=()=>r.result.createObjectStore(STORE,{keyPath:"key"});
  r.onsuccess=()=>{r.result.onversionchange=()=>{r.result.close();opening=undefined};resolve(r.result)};
  r.onerror=()=>reject(r.error);r.onblocked=()=>reject(Error("CAD draft storage busy"));
 }).catch(e=>{opening=undefined;throw e});
 return opening;
}
function valid(entry:CadDraft,scope:ProjectScope,doc:DraftDocument){
 return entry?.key===key(scope,doc)&&entry.scope?.accountId===scope.accountId&&entry.scope.organizationId===scope.organizationId&&entry.scope.projectId===scope.projectId&&
  entry.documentId===doc.id&&entry.version===doc.version&&entry.sha256===doc.sha256&&Number.isFinite(entry.saved)&&Date.now()-entry.saved<=MAX_AGE&&
  typeof entry.text==="string"&&entry.text.length<=MAX_BYTES&&entry.bytes<=MAX_BYTES&&new Blob([entry.text]).size===entry.bytes;
}
export async function readCadDraft(scope:ProjectScope,doc:DraftDocument):Promise<DraftRead>{
 const entryKey=key(scope,doc);
 const generation=accountGeneration.get(scope.accountId);
 const canWrite=()=>accountGeneration.get(scope.accountId)===generation;
 try{
  const database=await db();
  const entry=await new Promise<CadDraft|undefined>((resolve,reject)=>{
   const tx=database.transaction(STORE,"readonly"),request=tx.objectStore(STORE).get(entryKey);
   tx.oncomplete=()=>resolve(request.result);
   tx.onerror=tx.onabort=()=>reject(tx.error);
  });
  if(!canWrite())return {kind:"unavailable"};
  if(entry!==undefined&&!valid(entry,scope,doc))return {kind:"preserved"};

  let expected=entry, pending=Promise.resolve(true);
  // Keep the compare and mutation in one transaction so a stale editor cannot overwrite a newer draft.
  const update=(text:string|null)=>{
   const bytes=text===null?0:new Blob([text]).size;
   if(!doc.id||doc.version<1||bytes>MAX_BYTES)return Promise.resolve(false);
   const next:CadDraft|undefined=text===null?undefined:{key:entryKey,scope,documentId:doc.id,version:doc.version,sha256:doc.sha256,text,saved:Date.now(),bytes};
   pending=pending.then(async()=>{
    if(!canWrite())return false;
    const changed=await new Promise<boolean>((resolve)=>{
     const tx=database.transaction(STORE,"readwrite"),store=tx.objectStore(STORE),request=store.get(entryKey);
     let matches=false;
     request.onsuccess=()=>{
      const current=request.result as CadDraft|undefined;
      matches=canWrite()&&(current===undefined?expected===undefined:
       !!expected&&valid(current,scope,doc)&&current.saved===expected.saved&&current.text===expected.text);
      if(!matches)return;
      if(next)store.put(next);
      else if(current)store.delete(entryKey);
     };
     tx.oncomplete=()=>resolve(matches);
     tx.onerror=tx.onabort=()=>resolve(false);
    });
    if(changed)expected=next;
    return changed;
   }).catch(()=>false);
   return pending;
  };
  return {kind:"ready",draft:entry??null,update};
 }catch{return {kind:"unavailable"}}
}
export async function findCadDraftDocument(scope:ProjectScope,docs:readonly CadFileVersion[]):Promise<CadFileVersion|null>{
 const byKey=new Map(docs.map(d=>[key(scope,d),d]));
 try{const d=await db();return await new Promise((resolve,reject)=>{
  const r=d.transaction(STORE,"readonly").objectStore(STORE).openCursor();
  let latest:{doc:CadFileVersion;saved:number}|undefined;
  r.onsuccess=()=>{
   const cursor=r.result;
   if(!cursor){resolve(latest?.doc??null);return}
   const entry=cursor.value as CadDraft,doc=byKey.get(entry?.key);
   if(doc&&(!latest||entry.saved>latest.saved)&&valid(entry,scope,doc)){
    try{parseDxf(entry.text);latest={doc,saved:entry.saved}}
    catch{/* Keep malformed records for explicit review without reopening them automatically. */}
   }
   cursor.continue();
  };
  r.onerror=()=>reject(r.error);
 })}catch{return null}
}
export async function clearCadDrafts(accountId:string){
 accountGeneration.set(accountId,(accountGeneration.get(accountId)??0)+1);
 try{const d=await db();await new Promise<void>((resolve,reject)=>{const tx=d.transaction(STORE,"readwrite"),r=tx.objectStore(STORE).openCursor();r.onsuccess=()=>{const c=r.result;if(!c)return;const e=c.value as CadDraft;if(e?.scope?.accountId===accountId)c.delete();c.continue()};tx.oncomplete=()=>resolve();tx.onerror=tx.onabort=()=>reject(tx.error)})}catch{/* best effort */}
}
