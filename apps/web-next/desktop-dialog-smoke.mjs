import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {readFileSync,existsSync} from "node:fs";
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({serviceWorkers:"block",viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",layer_revision:1,capabilities:[{name:"feature_read",available:true,actor_authorized:true},{name:"edit",available:true,actor_authorized:true,technical_supported:true}],source:{feature_count:100,content_revision:i===2?revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:i===2?"LineString":"Point",dimensions:"XY",fields:[{field_id:"fld_name",name:"Tên hiển thị",type:"text",nullable:false}]}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{fld_name:"Điểm "+i,name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:part===2?"LineString":"Point",coordinates:part===2?[[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],[106.60+(i%10)*.006+.002,10.58+part*.03+Math.floor(i/10)*.006+.002]]:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=false,pluginCalls=0,chunkCalls=0,manual,commits=[],revision="a".repeat(64),history=[],reverts=[];
 const manifestPath=new URL('./dist/.vite/manifest.json',import.meta.url);
 const manifest=existsSync(manifestPath)?JSON.parse(readFileSync(manifestPath,'utf8')):{};
 const pluginAsset=manifest['../../modules/house_numbering/frontend/studio.tsx']?.file;
 page.on("request",r=>{const path=new URL(r.url()).pathname;if(pluginAsset&&path.endsWith('/'+pluginAsset)||path.endsWith('/modules/house_numbering/frontend/studio.tsx'))chunkCalls++});
 await page.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,method=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Test UI",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"keycloak",display_name:"Keycloak"}];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Bình Hưng",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Khảo sát số nhà xã Bình Hưng",status:"active"}];
  else if(p.endsWith("/map")&&method==="GET")body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/map")&&method==="PUT"){const payload=route.request().postDataJSON();body={operation_id:payload.operation_id,configuration_revision:2};}
  else if(p.endsWith("/changesets")&&method==="POST"){const payload=route.request().postDataJSON();commits.push(payload);body={operation_id:payload.operation_id,source_id:p.includes("source2")?"source2":"source1",base_content_revision:payload.base_content_revision};if(p.includes("source2")){revision="c".repeat(64);history=[{id:"commit-1",source_id:"source2",actor_display_snapshot:"Test UI",summary:"Chỉnh đỉnh",operation_count:1,resulting_content_revision:revision,created_at:new Date().toISOString(),reverted_from_changeset_id:null}]}}
  else if(p.endsWith("/changesets")&&method==="GET")body={items:p.includes("source2")?history:[]};
  else if(p.includes("/changesets/")&&method==="GET"){const id=p.split("/").at(-1);const c=history.find(x=>x.id===id);if(!c)return route.fulfill({status:404,json:{}});body={...c,base_catalog_revision:1,resulting_catalog_revision:2,operations:[{id:"op-test",ordinal:1,feature_id:"f0",op_type:"update",before_geometry:null,after_geometry:null,before_properties:{fld_name:"Tên cũ"},after_properties:{fld_name:"Tên mới"}}]}}
  else if(p.endsWith("/revert")&&method==="POST"){const payload=route.request().postDataJSON(),target=p.split("/").at(-2);assert.equal(target,history[0].id);reverts.push(payload);revision=(reverts.length===1?"d":"e").repeat(64);body={...history[0],id:"revert-"+reverts.length,operation_id:payload.operation_id,summary:payload.summary,reverted_from_changeset_id:target,resulting_content_revision:revision};history=[body,...history]}
  else if(p.endsWith("/projects/"+pid))body={id:pid,organization_id:org,name:"Bình Hưng",status:"active"};
  else if(p.endsWith("/layers/manual")){manual=route.request().postDataJSON();body={operation_id:manual.operation_id,layer_id:"new-layer",source_id:"new-source"}}
  else if(p.endsWith("/access/mine"))body={restricted:false,rules:[]};
  else if(p.endsWith("/layers"))body={items:[layer(1),layer(2)],next_after_id:null};
  else if(p.endsWith("/extensions/activations")&&method==="GET")body={items:active?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}]:[]};
  else if(p.endsWith("/extensions/activations")&&method==="POST"){active=true;body={id:"activation",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}}
  else if(p.endsWith("/extensions/manifests"))body={items:[{id:"manifest",extension_key:"house_numbering",version:"2.0.0",api_compatibility:"1.x",enabled:true}]};
  else if(p.endsWith("/extensions/house_numbering/disable")){active=false;body={id:"activation",extension_key:"house_numbering",status:"disabled"}}
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/areas")||p.endsWith("/routes")||p.endsWith("/rules")||p.endsWith("/buildings")){pluginCalls++;body={items:[]};}
  else if(p.endsWith("/features")){const part=p.includes("layer2")?2:1;body={context:{organization_id:org,layer_id:"layer"+part,source_id:"source"+part,project_id:pid,content_revision:layer(part).source.content_revision,schema_revision:layer(part).source.schema_revision,geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};}
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(url,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 if(new URL(url).searchParams.get("dockview")==="1"){
  const workbench=page.getByTestId("studio-dockview"),config=page.locator(".ovg-layout-controls-host").getByRole("button",{name:"Bố cục",exact:true});await config.waitFor({timeout:10000});
  assert.equal(await workbench.locator(".ovg-workbench-tools").count(),0,"Configuration must not consume a second workbench row");
  const map=workbench.locator('[data-slot="map"]');const before=await map.boundingBox();await config.click();
  const controls=page.locator('.ovg-v2-popover').getByRole('button',{name:'Thêm bản đồ',exact:true});await controls.waitFor();
  assert.ok(await controls.evaluate(el=>{const r=el.getBoundingClientRect();return document.elementFromPoint(r.x+r.width/2,r.y+r.height/2)?.closest('.ovg-workbench-tools')!==null}),"Layout dropdown must not be clipped");
  assert.equal((await map.boundingBox()).height,before.height);await page.keyboard.press('Escape');await controls.waitFor({state:'hidden'});
  const sash=workbench.locator('.dv-sash[aria-orientation="vertical"]').first();await sash.waitFor();const r=await sash.boundingBox();const w=(await map.boundingBox()).width;
  await page.mouse.move(r.x+r.width/2,r.y+r.height/2);await page.mouse.down();for(let step=1;step<=7;step++){await page.mouse.move(r.x+r.width/2+step*30,r.y+r.height/2);await page.waitForTimeout(100);assert.ok(Math.abs((await map.boundingBox()).width-(w-step*30))<=3,`Web splitter reset at drag step ${step}`)}const held=(await map.boundingBox()).width;assert.ok(Math.abs(held-w)>100,'Web splitter must follow pointer');await page.mouse.up();await page.waitForTimeout(550);assert.ok(Math.abs((await map.boundingBox()).width-held)<=2,'Web splitter must preserve released size');
  console.log("PASS compact configuration and Web pointer resize without snap-back");
 }
 assert.equal(pluginCalls,0);assert.equal(chunkCalls,0);
 assert.equal(await page.getByRole("button",{name:"Địa bàn",exact:true}).count(),0);
 assert.equal(await page.locator(".live-left label.live-layer").count(),2);

 const command=async(t)=>{const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await input.fill(t);await input.press("Enter")};
 await command("NEWLAYER");
 const d=page.getByRole("dialog",{name:"Tạo layer rỗng"});await d.waitFor();
 await d.getByLabel("Tên layer").fill("Test focus");
 await page.keyboard.press("Tab");
 assert.ok(await d.evaluate(el=>el.contains(document.activeElement)));
 await page.keyboard.press("Escape");await d.waitFor({state:"detached"});
 await command("NEWLAYER");await d.waitFor();
 await d.getByLabel("Tên layer").fill("Tuyến kiểm thử");await d.getByLabel("Hình học").selectOption("LineString");
 await d.getByRole("button",{name:"＋ Thêm trường"}).click();
 await d.getByLabel("Mã trường").fill("fld_name");await d.getByLabel("Tên trường").fill("Tên");
 await d.getByRole("button",{name:"Tạo layer",exact:true}).click();await d.waitFor({state:"detached"});
 assert.equal(manual.geometry_family,"LineString");assert.deepEqual(errors,[]);
 console.log("PASS modal keyboard focus, Escape, reopen, create layer submit");
}finally{await browser.close()}
