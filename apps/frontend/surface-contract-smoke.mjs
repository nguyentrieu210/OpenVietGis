import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {mkdirSync} from "node:fs";
import {fileURLToPath} from "node:url";
// Evidence captures go where the E17 workflow uploads (dist/e17), so reviewers see the real built workspace.
const shots=new URL("../../dist/e17/surfaces/",import.meta.url);mkdirSync(shots,{recursive:true});
const browser=await chromium.launch({headless:true,executablePath:process.env.OVG_CHROMIUM_PATH||undefined,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const context=await browser.newContext({viewport:{width:1280,height:850}});
 const page=await context.newPage(),errors=[];
 // Surface-contract coverage must not depend on the unrelated chat pane covering map controls.
 await context.addInitScript(()=>{localStorage.setItem("ovg:chat-open","0");localStorage.setItem("ovg:chat-rail-min","1")});
 page.setDefaultTimeout(30000);page.on("pageerror",e=>{errors.push(e.message);console.error("PAGE ERROR",e.message)});
 const org="fixture-org",pid="fixture-project",id="drawing-id",feature={feature_id:"building",geometry_state:"present",attributes:{height_m:25},geometry:{type:"Polygon",coordinates:[[[106.66,10.76],[106.662,10.76],[106.662,10.762],[106.66,10.762],[106.66,10.76]]],coordinate_reference:{code:4326}}};
 const layer={id:"layer1",source_id:"source1",name:"Buildings",lifecycle:"active",capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{feature_count:1,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:"Polygon",fields:[]}}};
 const saved=[];let restricted=false,pluginActive=false,pluginCompatible=true,holdSave=false,releaseSave;
 const ver=()=>({id,filename:"building.dxf",format:"dxf",version:saved.length+1,byte_size:40,sha256:"a".repeat(64),created_at:"2026-01-01T00:00:00Z"});
 await context.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
 await context.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,m=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Spatial Test",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Spatial project",status:"active"}];
  else if(p.endsWith("/access/mine"))body={restricted};
  else if(p.endsWith("/map"))body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/extensions/activations"))body={items:pluginActive?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:pluginCompatible?"2.0.0":"1.0.0",runtime_compatible:pluginCompatible,status:"active"}]:[]};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/layers"))body={items:[layer],next_after_id:null};
  else if(p.endsWith("/features"))body={context:{organization_id:org,source_id:"source1",layer_id:layer.id,project_id:pid,content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,geometry_included:true,response_crs:{code:4326}},items:[feature],next_after_feature_id:null};
  else if(p.endsWith("/cad/documents")||p.endsWith("/cad/documents/"+id+"/versions")){
    if(m==="POST"){if(holdSave)await new Promise(resolve=>{releaseSave=resolve});const x=ver();saved.unshift(x);body=x}
    else body={items:p.endsWith("/versions")?saved:saved.slice(0,1)};
  }
  else if(p.includes("/cad/documents/")&&p.endsWith("/download"))return route.fulfill({body:"0\nSECTION\n",headers:{"content-type":"application/octet-stream"}});
  else body={items:[],next_after_id:null};
  return route.fulfill({json:body});
 });
 await page.goto(process.env.OVG_TEST_URL||"http://127.0.0.1:4187/rewrite/?live=1",{waitUntil:"domcontentloaded"});
 const workspaceModes=tab=>tab.getByRole("navigation",{name:"Phân hệ nghiệp vụ"}).or(tab.getByRole("group",{name:"Không gian làm việc"})).first();
 const modes=workspaceModes(page);
 await modes.waitFor({timeout:30000});
 // Waves 8–12: the real Web workspace follows the surface contracts (packages/ui-react workbench/surfaces.ts).
 const name=page.locator('[data-layer-id="layer1"] .qgis-layer-name');await name.waitFor();
 // Layer properties is a modeless inspector window: no backdrop, the workbench behind it stays usable.
 await name.dblclick();
 const props=page.getByRole("dialog",{name:/Thuộc tính lớp/});await props.waitFor();
 assert.equal(await props.getAttribute("aria-modal"),"false");
 const host=page.locator('[data-surface-id="gis.layer-properties"]');
 assert.equal(await host.getAttribute("data-surface"),"modeless");
 assert.equal(await page.locator(".live-shade").count(),0,"a modeless window must not add a backdrop");
 const visible=page.locator('[data-layer-id="layer1"]').getByRole("checkbox").first();
 const before=await visible.isChecked();await visible.click();
 assert.equal(await visible.isChecked(),!before,"the layer dock behind a modeless window must stay usable");
 assert.ok(await props.isVisible(),"interacting with the workbench must not close the modeless window");
 await visible.click();
 console.log("PASS modeless layer properties keeps the workbench usable");
 // Escape belongs to the window only while it has focus.
 await page.locator(".qgis-crs").focus();await page.keyboard.press("Escape");
 assert.ok(await props.isVisible(),"Escape outside a modeless window must not close it");
 await props.getByRole("button",{name:"Hủy",exact:true}).focus();await page.keyboard.press("Escape");
 await props.waitFor({state:"detached"});
 console.log("PASS modeless Escape scope");
 // A decision is a blocking modal: backdrop, aria-modal, Escape cancels and focus returns to the opener.
 const crsButton=page.locator(".qgis-crs");await crsButton.click();
 const crs=page.getByRole("dialog",{name:"Hệ tọa độ hiển thị"});await crs.waitFor();
 assert.equal(await crs.getAttribute("aria-modal"),"true");
 await page.locator('.live-shade[data-surface=modal]').waitFor();
 await page.keyboard.press("Tab");assert.ok(await crs.evaluate(el=>el.contains(document.activeElement)),"Tab stays inside the modal");
 await page.keyboard.press("Escape");await crs.waitFor({state:"detached"});
 await page.waitForFunction(()=>document.activeElement?.classList.contains("qgis-crs"));
 console.log("PASS modal decision: backdrop, trap, Escape, focus return");
 // Stacking bands: no surface escalates past the confirmation band.
 const z=await page.evaluate(()=>{const r=getComputedStyle(document.documentElement);return ["floating","modal","confirm","popover"].map(k=>Number(r.getPropertyValue("--ovg-z-"+k)))});
 assert.ok(z.every((v,i)=>i===0||v>z[i-1]),"stacking bands are ordered: "+z.join(" < "));
 // Phone: the same inspector is a bottom sheet, not a shrunken desktop dialog.
 // Opened on desktop, then the viewport narrows: the open window becomes a sheet (no dependency on the phone dock).
 await name.dblclick();await props.waitFor();
 await page.setViewportSize({width:390,height:844});
 const sheet=await props.boundingBox();
 assert.ok(sheet.x<=1&&sheet.width>=388&&Math.abs(sheet.y+sheet.height-844)<=1,"phone inspector is a bottom sheet: "+JSON.stringify(sheet));
 // Nothing (activity rail, header) is drawn over the sheet: its left edge and title are hit-testable.
 assert.ok(await props.evaluate(el=>{const r=el.getBoundingClientRect();return [[r.left+8,r.top+20],[r.left+8,r.top+r.height/2],[r.right-8,r.top+20]].every(([x,y])=>el.contains(document.elementFromPoint(x,y)))}),"phone sheet is not covered by the rail or header");
 assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),"no horizontal overflow");
 await props.getByRole("button",{name:"Hủy",exact:true}).click();await props.waitFor({state:"detached"});
 console.log("PASS phone inspector bottom sheet");
 // Wave 11: representative viewports. The map keeps a usable area, nothing overflows sideways and no top-bar
 // control is clipped off-screen; captures of each state are kept as evidence.
 const shoot=(n)=>page.screenshot({path:fileURLToPath(new URL(n+".jpg",shots)),type:"jpeg",quality:70});
 const viewports=[["desktop-1920",1920,1080],["desktop-1440",1440,900],["tablet-landscape",1024,768],["tablet-portrait",768,1024],["phone-portrait",390,844],["phone-landscape",844,390]];
 const metrics=[];
 for(const [label,width,height] of viewports){
  await page.setViewportSize({width,height});
  // The container lays out with the viewport at once; the canvas follows on a resize frame. Measure once both agree.
  await page.waitForFunction(()=>{const c=document.querySelector(".maplibregl-canvas"),p=c?.closest(".maplibregl-map");if(!c||!p)return false;const r=c.getBoundingClientRect(),q=p.getBoundingClientRect();return q.right<=innerWidth+1&&q.bottom<=innerHeight+1&&Math.abs(r.width-q.width)<2&&Math.abs(r.height-q.height)<2},null,{timeout:15000});
  const m=await page.evaluate(()=>{
   const r=document.querySelector(".maplibregl-canvas").closest(".maplibregl-map").getBoundingClientRect();
   // Off-screen controls are acceptable only inside a horizontally scrollable strip (toolbar rows): reachable.
   const scroller=b=>{for(let e=b.parentElement;e;e=e.parentElement){const o=getComputedStyle(e).overflowX;if((o==="auto"||o==="scroll")&&e.scrollWidth>e.clientWidth+1)return true}return false};
   const off=[...document.querySelectorAll("button")].filter(b=>{const x=b.getBoundingClientRect();return x.width>0&&x.height>0&&x.top<110&&x.bottom>0&&getComputedStyle(b).visibility!=="hidden"&&(x.left<-1||x.right>innerWidth+1)});
   const clipped=off.filter(b=>!scroller(b)).map(b=>b.getAttribute("aria-label")||b.textContent.trim().slice(0,30));
   return {map:[Math.round(r.width),Math.round(r.height)],mapShare:Math.round(r.width*r.height/(innerWidth*innerHeight)*100),overflow:document.documentElement.scrollWidth-innerWidth,scrolledControls:off.length-clipped.length,clipped};
  });
  metrics.push({label,width,height,...m});
  assert.ok(m.overflow<=1,label+": horizontal overflow "+m.overflow+"px");
  assert.deepEqual(m.clipped,[],label+": top-bar controls clipped off-screen");
  assert.ok(m.map[0]>=200&&m.map[1]>=150,label+": map viewport too small "+m.map.join("x"));
  await shoot(label);
 }
 console.log("SURFACE_VIEWPORTS "+JSON.stringify(metrics));
 // Captures of the surface kinds on desktop: modeless inspector beside the usable map, then a blocking decision.
 await page.setViewportSize({width:1440,height:900});
 await name.dblclick();await props.waitFor();await shoot("desktop-1440-modeless-properties");
 await page.setViewportSize({width:390,height:844});await shoot("phone-properties-sheet");
 await page.setViewportSize({width:1440,height:900});await props.getByRole("button",{name:"Hủy",exact:true}).click();await props.waitFor({state:"detached"});
 await crsButton.click();await crs.waitFor();await shoot("desktop-1440-modal-crs");
 await page.keyboard.press("Escape");await crs.waitFor({state:"detached"});
 console.log("PASS Wave 11 viewports 1920/1440/tablet/phone portrait+landscape with captures");
 assert.equal(errors.length,0,errors.join(" | "));
}finally{await browser.close()}
