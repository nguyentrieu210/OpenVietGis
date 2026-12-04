import {describe,it,expect} from "vitest";
import {addWorkspace,renameWorkspace,deleteWorkspace,selectWorkspace,defaultWorkspaceCatalog,decodeWorkspaceCatalog,workspaceCatalogKey,saveWorkspaceCatalog,loadWorkspaceCatalog,legacyWorkspaceCatalogKey} from "@openvietgis/ui-react/workbench/catalog";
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
  const storage={getItem:(k:string)=>store.get(k)??null,setItem:(k:string,v:string)=>{store.set(k,v)},removeItem:(k:string)=>{store.delete(k)}};
  const value=addWorkspace(defaultWorkspaceCatalog(scope),id,"CAD")!;
  expect(saveWorkspaceCatalog(storage,scope,value)).toBe(true);
  expect(loadWorkspaceCatalog(storage,scope)).toEqual(value);
  const other={...scope,project:"org:other"};
  expect(workspaceCatalogKey(scope)).not.toBe(workspaceCatalogKey(other));
  expect(loadWorkspaceCatalog(storage,other)).toEqual(defaultWorkspaceCatalog(other));
  store.delete(workspaceCatalogKey(scope));store.set(legacyWorkspaceCatalogKey(scope),JSON.stringify(value));
  expect(loadWorkspaceCatalog(storage,scope)).toEqual(value);expect(store.has(workspaceCatalogKey(scope))).toBe(true);expect(store.has(legacyWorkspaceCatalogKey(scope))).toBe(false);
 });
});

// Portable projection is tested independently of user storage and file picker.
import {portableLayout,type PanelSpec} from "@openvietgis/ui-react/workbench";
it("exports only geometry and rejects unauthorized popouts and components",()=>{
 const specs:PanelSpec[]=[{id:"map",title:"Bản đồ",persistent:true,render:()=>null}];
 const raw={version:1,layout:{grid:{width:900,height:600,orientation:"HORIZONTAL",root:{type:"leaf",data:{id:"g1",views:["map"],activeView:"map",secret:"not exported"}}},panels:{map:{id:"map",contentComponent:"map",title:"Bản đồ",renderer:"always",secret:"not exported"}},activeGroup:"g1",token:"not exported"}};
 const safe=portableLayout(JSON.stringify(raw),specs);
 expect(safe).toBeTruthy();expect(safe).not.toContain("not exported");
 expect(portableLayout(JSON.stringify({...raw,layout:{...raw.layout,popoutGroups:[{url:"https://example.invalid"}]}}),specs)).toBeNull();
 expect(portableLayout(JSON.stringify({...raw,layout:{...raw.layout,panels:{map:{...raw.layout.panels.map,contentComponent:"other"}}}}),specs)).toBeNull();
});
