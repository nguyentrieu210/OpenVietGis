import {readFileSync, statSync} from "node:fs";
import {resolve} from "node:path";
import {expect, type APIRequestContext, type BrowserContext, type Page} from "@playwright/test";
import type {PackageRecord} from "../../apps/web-next/src/workbenches/features/offline/offline-store";
import type {OfflinePackage, SpatialFeaturePage, SpatialLayer} from "../../packages/client-sdk/src";

export interface Actor { id:string; session_cookie:string; role?:string; grant_id?:string }
export interface Fixture {
  web_base_url:string;
  api_base_url:string;
  organization_id:string;
  project_id:string;
  actors:[Actor,Actor];
  outsider:Actor & {organization_id:string;project_id:string};
}

/** The operator supplies only disposable identities from an isolated real database.
 * Authentication still goes through the normal session/CSRF middleware. This
 * suite does not qualify an identity provider or create a production login. */
export function readFixture():Fixture {
  const path=process.env.OPENVIETGIS_OFFLINE_REAL_FIXTURE;
  if(!path)throw Error("Set OPENVIETGIS_OFFLINE_REAL_FIXTURE to the isolated fixture JSON outside the repository.");
  const file=resolve(path);
  if(process.platform!=="win32" && (statSync(file).mode & 0o077)!==0)throw Error("The fixture file must be private (mode 0600).");
  let fixture:Fixture;
  try{fixture=JSON.parse(readFileSync(file,"utf8"));}catch{throw Error("Unable to read isolated fixture JSON.");}
  for(const key of ["web_base_url","api_base_url"] as const){
    const url=new URL(fixture[key]);
    if(url.protocol!=="http:" || url.hostname!=="127.0.0.1" || !url.port || url.username || url.password || url.search || url.hash || url.pathname!=="/")
      throw Error("Real-server acceptance is restricted to explicitly provisioned loopback services.");
    fixture[key]=url.origin;
  }
  const uuid=/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
  if(!uuid.test(fixture.organization_id)||!uuid.test(fixture.project_id)||fixture.actors?.length!==2||
    fixture.actors[0].id===fixture.actors[1].id)throw Error("Two distinct synthetic actors and one scoped project are required.");
  for(const actor of [...fixture.actors,fixture.outsider]){
    if(!actor || !uuid.test(actor.id) || !/^ovgs_(?:[0-9a-f]{32}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\.[A-Za-z0-9_-]+$/i.test(actor.session_cookie))
      throw Error("Invalid synthetic session fixture.");
  }
  return fixture;
}

export function cookies(f:Fixture,actor:Actor){
  return [{name:"ovg_session",value:actor.session_cookie,domain:new URL(f.web_base_url).hostname,path:"/",
    httpOnly:true,secure:false,sameSite:"Lax" as const,expires:Math.floor(Date.now()/1000)+3600}];
}
export const projectApi=(f:Fixture)=>"/api/v1/organizations/"+f.organization_id+"/projects/"+f.project_id;
export const offlinePath=(f:Fixture)=>"/offline-field/"+f.organization_id+"/"+f.project_id;
export const offlineMap=(p:Page)=>p.getByTestId("offline-map");
export const statusInput=(p:Page)=>p.getByLabel("Status (text)",{exact:true});
export const rankInput=(p:Page)=>p.getByLabel("Rank (integer)",{exact:true});

export async function authenticate(context:BrowserContext,f:Fixture,actor:Actor){
  await context.addCookies(cookies(f,actor));
  const me=await context.request.get(f.web_base_url+"/api/v1/me");
  expect(me.status(),"normal session middleware accepts the isolated actor").toBe(200);
  expect(await me.json()).toMatchObject({id:actor.id,status:"active"});
}
export async function read<T>(request:APIRequestContext,path:string):Promise<T>{
  const response=await request.get(path);
  expect(response.status(),"authorized real API read: "+path).toBe(200);
  return response.json() as Promise<T>;
}
export async function mutate<T>(request:APIRequestContext,path:string,data?:unknown,method:"POST"|"PUT"|"PATCH"="POST"){
  const csrf=await request.get("/api/v1/auth/csrf");
  expect(csrf.status(),"normal CSRF endpoint").toBe(200);
  const body=await csrf.json() as {token:string};
  // Never log/attach the CSRF body, request headers, cookies or storageState.
  const response=await request.fetch(path,{method,headers:{"x-openvietgis-csrf":body.token},...(data===undefined?{}:{data})});
  const text=await response.text();
  return {status:response.status(),body:text?JSON.parse(text) as T:null};
}
export async function current(request:APIRequestContext,f:Fixture,layerId:string){
  const api=projectApi(f);
  const layer=await read<SpatialLayer>(request,api+"/layers/"+layerId);
  const pin=new URLSearchParams({content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,include_geometry:"true",limit:"100"});
  return {layer,features:(await read<SpatialFeaturePage>(request,api+"/layers/"+layerId+"/features?"+pin)).items};
}
export async function openOffline(page:Page,f:Fixture,packageId?:string){
  page.on("dialog",dialog=>void dialog.accept());
  await page.goto(offlinePath(f)+(packageId?"#package="+packageId:""));
  await expect(page.getByTestId("offline-shell")).toHaveText("đã sẵn sàng",{timeout:30_000});
}
export async function issue(page:Page,f:Fixture,layerId:string,name:string){
  await page.getByLabel("Tên gói",{exact:true}).fill(name);
  await page.getByLabel("Lớp được cấp quyền").selectOption(layerId);
  for(const [key,value] of Object.entries({min_x:"106.5",min_y:"10.6",max_x:"106.8",max_y:"10.9"}))
    await page.getByLabel(key,{exact:true}).fill(value);
  await page.getByLabel(/Tôi xác nhận/).check();
  const issued=page.waitForResponse(r=>new URL(r.url()).pathname===projectApi(f)+"/field/packages" && r.request().method()==="POST");
  await page.getByRole("button",{name:"Tạo & tải gói đã xác minh",exact:true}).click();
  const response=await issued;
  expect(response.status(),"real package creation").toBe(201);
  const pack=await response.json() as OfflinePackage;
  await expect(page.getByText("Gói đã kiểm tra checksum và lưu trên thiết bị.",{exact:true})).toBeVisible({timeout:30_000});
  await expect(offlineMap(page)).toBeVisible();
  expect(pack.feature_count).toBeGreaterThan(0);
  expect(pack.sha256).toMatch(/^[a-f0-9]{64}$/);
  return pack;
}
export async function persisted(page:Page){
  await expect(page.getByTestId("offline-persistence")).toHaveText("Đã lưu trên thiết bị.");
}
export async function edit(page:Page,value:string,rank=7){
  await page.getByLabel("Chọn đối tượng").selectOption("point_a");
  await statusInput(page).fill(value);
  await rankInput(page).fill(String(rank));
  await page.getByRole("button",{name:"Lưu bản nháp ngoại tuyến",exact:true}).click();
  await expect(page.getByRole("heading",{name:"Hàng đợi bản nháp · 1",exact:true})).toBeVisible();
}
export async function stored(page:Page,id:string){
  return page.evaluate(packageId=>new Promise<Pick<PackageRecord,"id"|"actorId"|"locked"|"drafts"|"batch"|"workingForms"|"resume">>((resolve,reject)=>{
    const open=indexedDB.open("ovg-offline-v1",1);
    open.onerror=()=>reject(Error("Cannot open offline store."));
    open.onsuccess=()=>{
      const db=open.result,read=db.transaction("packages","readonly").objectStore("packages").get(packageId);
      read.onerror=()=>{db.close();reject(Error("Cannot read offline record."));};
      read.onsuccess=()=>{
        db.close();
        const r=read.result as PackageRecord|undefined;
        if(!r){reject(Error("Missing expected offline record."));return;}
        resolve({id:r.id,actorId:r.actorId,locked:r.locked,drafts:r.drafts,batch:r.batch,workingForms:r.workingForms,resume:r.resume});
      };
    };
  }),id);
}
