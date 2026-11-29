import {describe,it,expect} from "vitest";
import {addWorkspace,renameWorkspace,deleteWorkspace,selectWorkspace,defaultWorkspaceCatalog,decodeWorkspaceCatalog,workspaceCatalogKey,saveWorkspaceCatalog,loadWorkspaceCatalog} from "./dock-workspaces";
const scope={account:"a",project:"org:project",workspace:"studio"};
const id="ws-"+"a".repeat(32);
describe("named workbench layouts",()=>{
 it("creates, renames, switches and removes layouts without removing the default",()=>{
  const start=defaultWorkspaceCatalog(scope);
  const next=addWorkspace(start,id,"Phân tích")!;
  expect(next.active).toBe(id);expect(next.entries).toHaveLength(2);
  expect(addWorkspace(next,"ws-"+"b".repeat(32),"phân tích")).toBeNull();
  const renamed=renameWorkspace(next,id,"Bản đồ 3D")!;
  expect(renamed.entries[1]?.name).toBe("Bản đồ 3D");
  expect(selectWorkspace(renamed,"missing")).toBeNull();
  expect(deleteWorkspace(renamed,scope,"studio")).toBeNull();
  expect(deleteWorkspace(renamed,scope,id)).toEqual(start);
 });
 it("rejects malformed storage and unknown active IDs",()=>{
  expect(decodeWorkspaceCatalog('{"version":1,"active":"other","entries":[]}',scope)).toEqual(defaultWorkspaceCatalog(scope));
  const next=addWorkspace(defaultWorkspaceCatalog(scope),id,"CAD")!;
  expect(decodeWorkspaceCatalog(JSON.stringify(next),scope)).toEqual(next);
  expect(decodeWorkspaceCatalog(JSON.stringify({...next,active:"other"}),scope)).toEqual(defaultWorkspaceCatalog(scope));
 });
 it("isolates catalog by account and project",()=>{
  const store=new Map<string,string>();
  const storage={getItem:(k:string)=>store.get(k)??null,setItem:(k:string,v:string)=>{store.set(k,v)}};
  const value=addWorkspace(defaultWorkspaceCatalog(scope),id,"CAD")!;
  expect(saveWorkspaceCatalog(storage,scope,value)).toBe(true);
  expect(loadWorkspaceCatalog(storage,scope)).toEqual(value);
  const other={...scope,project:"org:other"};
  expect(workspaceCatalogKey(scope)).not.toBe(workspaceCatalogKey(other));
  expect(loadWorkspaceCatalog(storage,other)).toEqual(defaultWorkspaceCatalog(other));
 });
});
