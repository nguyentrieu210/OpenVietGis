import {completeSnapshot} from "../../frontend/src/platform/snapshot-guard";
import type {SpatialLayer,SpatialFeature} from "@openvietgis/client-sdk";
import type {StudioRow} from "./studio-contract";
import {featureKey} from "./studio-contract";
import type {CacheScope,CacheEntry,CachedRow} from "../../frontend/src/platform/snapshot-storage";
export type {CacheScope,CacheEntry} from "../../frontend/src/platform/snapshot-storage";

export {cacheAuthorized,cacheMatches,cacheScopeMatches,permissionFingerprint} from "../../frontend/src/platform/snapshot-policy";
import {permissionFingerprint,cacheAuthorized,cacheScopeMatches} from "../../frontend/src/platform/snapshot-policy";
export function restoreRows(entry:CacheEntry,l:SpatialLayer,color:string):StudioRow[]{
  return entry.rows.map(r=>({key:featureKey(l.source_id,r.feature.feature_id),layer:l,feature:r.feature as SpatialFeature,geometry:r.geometry,color}));
}

type Command={kind:"read";scope:CacheScope;layerId:string}|{kind:"write";scope:CacheScope;layer:SpatialLayer;rows:CachedRow[];permissionKey:string}|{kind:"clear";account:string;scope?:CacheScope};
let worker:Worker|null=null,disabled=false,sequence=0;
const MAX_PENDING_JOBS=24,JOB_TIMEOUT_MS=15000;
const jobs=new Map<number,{resolve:(value:unknown)=>void;timer:number}>();
function stopWorker(disable:boolean){
  worker?.terminate();worker=null;if(disable)disabled=true;
  for(const j of jobs.values()){window.clearTimeout(j.timer);j.resolve(null);}
  jobs.clear();
}
function execute(command:Command):Promise<unknown>{
  if(disabled||typeof Worker==="undefined")return Promise.resolve(null);
  try{
    if(!worker){
      worker=new Worker(new URL("../../frontend/src/platform/snapshot-worker.ts",import.meta.url),{type:"module"});
      worker.onmessage=e=>{const j=jobs.get(e.data.id);if(j){jobs.delete(e.data.id);window.clearTimeout(j.timer);j.resolve(e.data.value)}};
      worker.onerror=()=>stopWorker(true);
      worker.onmessageerror=()=>stopWorker(true);
    }
    if(jobs.size>=MAX_PENDING_JOBS)return Promise.resolve(null);
    const id=++sequence;
    return new Promise(resolve=>{
      const timer=window.setTimeout(()=>{if(jobs.has(id))stopWorker(false)},JOB_TIMEOUT_MS);
      jobs.set(id,{resolve,timer});
      try{worker!.postMessage({id,command})}catch{stopWorker(true)}
    });
  }catch{stopWorker(true);return Promise.resolve(null)}
}
export async function readCache(scope:CacheScope,layerId:string):Promise<CacheEntry|null>{
  return await execute({kind:"read",scope,layerId}) as CacheEntry|null;
}
/** Call only with freshly fetched authority; cache misses never grant access. */
export async function readAuthorizedCache(scope:CacheScope,layer:SpatialLayer,restricted:boolean,permissions:readonly string[],current:()=>boolean){
 if(!current()||!cacheAuthorized(restricted,permissions,layer))return null;
 const entry=await readCache(scope,layer.id);
 return current()&&entry&&cacheScopeMatches(entry,layer,scope,permissions)?entry:null;
}
export async function writeCache(scope:CacheScope,layer:SpatialLayer,rows:StudioRow[],permissions:readonly string[]){
  if(rows.length>20000||!completeSnapshot(rows,layer.source.feature_count)||rows.some(r=>r.layer.id!==layer.id||r.layer.source_id!==layer.source_id||r.layer.source.content_revision!==layer.source.content_revision||r.layer.source.schema_revision!==layer.source.schema_revision))return;
  await execute({kind:"write",scope,layer,permissionKey:permissionFingerprint(permissions),rows:rows.map(({feature,geometry})=>({feature,geometry}))});
}
export async function clearSpatialCache(account:string,scope?:CacheScope){
  // Revocation/logout must not wait behind stale worker reads or writes.
  // Terminating the generation first prevents queued work from repopulating
  // a cache after the security-critical clear has completed.
  stopWorker(false);
  const storage=await import("../../frontend/src/platform/snapshot-storage");
  await storage.clearSpatialCache(account,scope);
}
