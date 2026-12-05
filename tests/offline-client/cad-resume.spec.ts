import {test,expect} from "@playwright/test";
import {readFileSync} from "node:fs";
const buildManifest=JSON.parse(readFileSync("apps/frontend/dist/.vite/manifest.json","utf8")) as Record<string,{file:string}>;
const prefix="/api/v1", project=prefix+"/organizations/10000000-0000-4000-8000-000000000001/projects/20000000-0000-4000-8000-000000000001";
async function setup(page:import("@playwright/test").Page,restricted=false,resumeCad=true,state?:{denyMe:boolean}){
 const requests:string[]=[];
 if(resumeCad)await page.addInitScript(()=>localStorage.setItem("ovg:resume-mode:v1:actor1:10000000-0000-4000-8000-000000000001:20000000-0000-4000-8000-000000000001","cad"));
 await page.route("**/*",r=>new URL(r.request().url()).origin==="https://127.0.0.1:5184"?r.fallback():r.abort());
 await page.route("**/api/v1/**",async route=>{
  const path=new URL(route.request().url()).pathname;requests.push(path);
  let data:unknown={items:[]};
  if(path===prefix+"/me"){if(state?.denyMe)return route.fulfill({status:401,json:{code:"UNAUTHENTICATED"}});data={id:"actor1",status:"active",display_name:"Fixture",email_snapshot:null};}
  else if(path===prefix+"/auth/providers")data=[];
  else if(path===prefix+"/me/organizations")data=[{id:"10000000-0000-4000-8000-000000000001",name:"Org",slug:"org",role:"viewer",status:"active"}];
  else if(path===prefix+"/organizations/10000000-0000-4000-8000-000000000001/projects")data=[{id:"20000000-0000-4000-8000-000000000001",organization_id:"10000000-0000-4000-8000-000000000001",workspace_id:null,name:"Project",slug:"project",status:"active"}];
  else if(path===prefix+"/organizations/10000000-0000-4000-8000-000000000001/effective-permissions")data={permissions:["project.read"]};
  else if(path===project+"/access/mine")data={restricted};
  else if(path===project+"/cad/documents")data={items:[]};
  else if(path===project+"/layers")data={items:[]};
  else if(path===project+"/map")data={configuration_revision:1,configuration:{layers:[]}};
  await route.fulfill({json:data,headers:{"Cache-Control":"no-store"}});
 });
 return requests;
}
test("saved CAD opens without initializing a GIS canvas or reading GIS layers; GIS starts on demand",async({page})=>{
 const requests=await setup(page);
 await page.goto("/app");
 await expect(page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"})).toBeVisible();
 await expect(page.locator(".ovg-spatial-workspace")).toHaveAttribute("data-workspace-mode","cad");
 expect(requests).toContain(project+"/cad/documents");
 expect(requests).not.toContain(project+"/layers");
 expect(requests).not.toContain(project+"/map");
 expect(requests).not.toContain(project+"/raster/layers");
 await expect(page.locator(".maplibregl-canvas")).toHaveCount(0);
 requests.length=0;
 await page.reload();
 await expect(page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"})).toBeVisible();
 expect(requests).not.toContain(project+"/layers");
 expect(requests).not.toContain(project+"/raster/layers");
 await expect(page.locator(".maplibregl-canvas")).toHaveCount(0);
 await page.getByRole("navigation",{name:"Phân hệ nghiệp vụ"}).getByRole("button",{name:"GIS",exact:true}).click();
 await expect(page.locator(".ovg-spatial-workspace")).toHaveAttribute("data-workspace-mode","gis");
 await expect.poll(()=>requests.includes(project+"/layers")).toBe(true);
});
test("saved CAD preference cannot bypass restricted project authorization",async({page})=>{
 const requests=await setup(page,true);
 await page.goto("/app");
 await expect(page.locator(".ovg-spatial-workspace")).toHaveAttribute("data-workspace-mode","gis");
 await expect(page.getByRole("heading",{name:"Kho bản vẽ CAD của dự án"})).toHaveCount(0);
 expect(requests).not.toContain(project+"/cad/documents");
});


test("default GIS does not eagerly initialize CAD or fetch the optional Cesium engine",async({page,context})=>{
 const loaded=new Set<string>();context.on("request",r=>loaded.add(new URL(r.url()).pathname));
 const requests=await setup(page,false,false);
 await page.goto("/app");
 await expect(page.locator(".ovg-spatial-workspace")).toHaveAttribute("data-workspace-mode","gis");
 await expect(page.locator(".maplibregl-canvas")).toBeVisible();
 expect(requests).toContain(project+"/layers");
 expect(requests).not.toContain(project+"/cad/documents");
 const cesium=Object.values(buildManifest).find(entry=>entry.file.startsWith("assets/cesium3d-")&&entry.file.endsWith(".js"))?.file;
 expect(cesium).toBeTruthy();
 expect(loaded.has("/"+cesium)).toBe(false);
});


test("session expiry clears the previous actor spatial cache before returning to sign-in",async({page})=>{
 const state={denyMe:false};
 await setup(page,false,false,state);
 await page.goto("/app");
 await expect(page.locator(".maplibregl-canvas")).toBeVisible();
 await page.evaluate(async()=>{
   await new Promise<void>((resolve,reject)=>{
     const r=indexedDB.open("ovg-spatial-cache-v1",1);
     r.onupgradeneeded=()=>{if(!r.result.objectStoreNames.contains("layers"))r.result.createObjectStore("layers",{keyPath:"key"})};
     r.onsuccess=()=>{const tx=r.result.transaction("layers","readwrite");tx.objectStore("layers").put({key:JSON.stringify(["actor1","10000000-0000-4000-8000-000000000001","20000000-0000-4000-8000-000000000001","layer-x"]),scope:{account:"actor1",org:"10000000-0000-4000-8000-000000000001",project:"20000000-0000-4000-8000-000000000001"},layer:{},rows:[],saved:Date.now(),bytes:0,permissionKey:"fixture"});tx.oncomplete=()=>{r.result.close();resolve()};tx.onerror=()=>reject(tx.error)};
     r.onerror=()=>reject(r.error);
   });
 });
 await page.evaluate(async()=>{
   await new Promise<void>((resolve,reject)=>{
     const r=indexedDB.open("ovg-cad-drafts-v1",1);
     r.onupgradeneeded=()=>{if(!r.result.objectStoreNames.contains("drafts"))r.result.createObjectStore("drafts",{keyPath:"key"})};
     r.onsuccess=()=>{const tx=r.result.transaction("drafts","readwrite");tx.objectStore("drafts").put({key:JSON.stringify(["actor1","10000000-0000-4000-8000-000000000001","20000000-0000-4000-8000-000000000001","doc-x",1]),scope:{accountId:"actor1",organizationId:"10000000-0000-4000-8000-000000000001",projectId:"20000000-0000-4000-8000-000000000001"},documentId:"doc-x",version:1,sha256:"a".repeat(64),text:"fixture",saved:Date.now(),bytes:7});tx.oncomplete=()=>{r.result.close();resolve()};tx.onerror=()=>reject(tx.error)};
     r.onerror=()=>reject(r.error);
   });
 });
 state.denyMe=true;
 await page.evaluate(()=>window.dispatchEvent(new Event("focus")));
 await expect(page).toHaveURL(/\/login(?:\?|$)/);
 await expect(page.getByRole("dialog")).toContainText(/Đăng nhập|Sign in/);
 await expect(page.locator(".ovg-spatial-workspace")).toHaveCount(0);
 await expect.poll(()=>page.evaluate(async()=>await new Promise<number>((resolve,reject)=>{
   const r=indexedDB.open("ovg-spatial-cache-v1");
   r.onsuccess=()=>{const tx=r.result.transaction("layers","readonly"),q=tx.objectStore("layers").count();q.onsuccess=()=>{r.result.close();resolve(q.result)};q.onerror=()=>reject(q.error)};
   r.onerror=()=>reject(r.error);
 }))).toBe(0);
 await expect.poll(()=>page.evaluate(async()=>await new Promise<number>((resolve,reject)=>{
   const r=indexedDB.open("ovg-cad-drafts-v1");
   r.onsuccess=()=>{const tx=r.result.transaction("drafts","readonly"),q=tx.objectStore("drafts").count();q.onsuccess=()=>{r.result.close();resolve(q.result)};q.onerror=()=>reject(q.error)};
   r.onerror=()=>reject(r.error);
 }))).toBe(0);
});
