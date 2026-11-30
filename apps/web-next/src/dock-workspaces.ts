import {layoutKey,legacyLayoutKey,type Scope} from "@openvietgis/ui-react/workbench";
export type WorkspaceEntry={id:string;name:string};
export type WorkspaceCatalog={version:1;active:string;entries:WorkspaceEntry[]};
type StorageLike=Pick<Storage,"getItem"|"setItem">&Partial<Pick<Storage,"removeItem">>;
const safeName=(x:unknown):x is string=>typeof x==="string"&&x.trim()===x&&x.length>0&&x.length<=80&&!/[\u0000-\u001f\u007f]/.test(x);
const safeId=(x:unknown):x is string=>typeof x==="string"&&/^ws-[a-f0-9]{32}$/.test(x);
export const workspaceCatalogKey=(scope:Scope)=>layoutKey(scope)+":catalog";
export const legacyWorkspaceCatalogKey=(scope:Scope)=>legacyLayoutKey(scope)+":catalog";
export function defaultWorkspaceCatalog(scope:Scope):WorkspaceCatalog{return {version:1,active:scope.workspace,entries:[{id:scope.workspace,name:"Mặc định"}]}}
export function decodeWorkspaceCatalog(raw:string|null,scope:Scope):WorkspaceCatalog{
 const fallback=defaultWorkspaceCatalog(scope);
 if(!raw||raw.length>8192)return fallback;
 try{
  const value=JSON.parse(raw);
  if(value?.version!==1||!Array.isArray(value.entries)||value.entries.length<1||value.entries.length>20)return fallback;
  const seen=new Set<string>(),names=new Set<string>(),entries:WorkspaceEntry[]=[];
  for(const e of value.entries){
   if(!e||typeof e.id!=="string"||(e.id!==scope.workspace&&!safeId(e.id))||!safeName(e.name)||seen.has(e.id)||names.has(e.name.toLocaleLowerCase("vi")))return fallback;
   seen.add(e.id);names.add(e.name.toLocaleLowerCase("vi"));entries.push({id:e.id,name:e.name});
  }
  if(!seen.has(scope.workspace)||!seen.has(value.active))return fallback;
  return {version:1,active:value.active,entries};
 }catch{return fallback}
}
export function loadWorkspaceCatalog(storage:StorageLike,scope:Scope){try{const key=workspaceCatalogKey(scope),current=storage.getItem(key);if(current!==null)return decodeWorkspaceCatalog(current,scope);const legacy=storage.getItem(legacyWorkspaceCatalogKey(scope));if(legacy===null)return defaultWorkspaceCatalog(scope);const value=decodeWorkspaceCatalog(legacy,scope),raw=JSON.stringify(value);storage.setItem(key,raw);storage.removeItem?.(legacyWorkspaceCatalogKey(scope));return value}catch{return defaultWorkspaceCatalog(scope)}}
export function saveWorkspaceCatalog(storage:StorageLike,scope:Scope,value:WorkspaceCatalog){
 const raw=JSON.stringify(value);
 if(JSON.stringify(decodeWorkspaceCatalog(raw,scope))!==raw)return false;
 try{storage.setItem(workspaceCatalogKey(scope),raw);return true}catch{return false}
}
export function addWorkspace(value:WorkspaceCatalog,id:string,name:string):WorkspaceCatalog|null{
 name=name.trim();
 if(!safeId(id)||!safeName(name)||value.entries.length>=20||value.entries.some(e=>e.id===id||e.name.toLocaleLowerCase("vi")===name.toLocaleLowerCase("vi")))return null;
 return {...value,active:id,entries:[...value.entries,{id,name}]};
}
export function renameWorkspace(value:WorkspaceCatalog,id:string,name:string):WorkspaceCatalog|null{
 name=name.trim();
 if(!safeName(name)||!value.entries.some(e=>e.id===id)||value.entries.some(e=>e.id!==id&&e.name.toLocaleLowerCase("vi")===name.toLocaleLowerCase("vi")))return null;
 return {...value,entries:value.entries.map(e=>e.id===id?{...e,name}:e)};
}
export function selectWorkspace(value:WorkspaceCatalog,id:string):WorkspaceCatalog|null{return value.entries.some(e=>e.id===id)?{...value,active:id}:null}
export function deleteWorkspace(value:WorkspaceCatalog,scope:Scope,id:string):WorkspaceCatalog|null{
 if(id===scope.workspace||!value.entries.some(e=>e.id===id))return null;
 return {...value,active:value.active===id?scope.workspace:value.active,entries:value.entries.filter(e=>e.id!==id)};
}
