// SPEC 102 browser evidence: the GIS map and the read-only CAD ↔ GIS pane side by side in the one
// Studio Workbench, on the built app. The API is a fixture shaped like the real routes (route
// semantics are proven by spec102_cad_reference_http.rs / _cli.rs); the Workbench, Dockview,
// MapLibre overlay, DXF viewer, GIS underlay and raster tiles run for real in Chromium.
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {mkdir} from "node:fs/promises";
import {dirname,join} from "node:path";
import {fileURLToPath} from "node:url";

const evidence=process.env.OVG_EVIDENCE_DIR||join(dirname(fileURLToPath(import.meta.url)),"../../dist/e17");
await mkdir(evidence,{recursive:true});
const R=6378137,lon=105.85,lat=21.03;
const X=R*lon*Math.PI/180,Y=R*Math.log(Math.tan(Math.PI/4+lat*Math.PI/360));
const org="fixture-org",pid="fixture-project",docId="7f9a7c3e-1d1e-4d38-9a51-6a1a2a3b4c5d",rasterId="0b7c6c2e-5d4a-4f3e-9c1b-2a3d4e5f6a7b";
const dxf=Buffer.from("0\nSECTION\n2\nENTITIES\n0\nPOINT\n5\nA1\n8\nSURVEY\n10\n0\n20\n0\n30\n0\n0\nLINE\n5\nB2\n8\nAXIS\n10\n-50\n20\n0\n30\n0\n11\n50\n21\n0\n31\n0\n0\nLINE\n5\nC3\n8\nAXIS\n10\n0\n20\n-50\n30\n0\n11\n0\n21\n50\n31\n0\n0\nENDSEC\n0\nEOF\n");
const doc={id:docId,filename:"mat-bang.dxf",format:"dxf",version:1,byte_size:dxf.length,sha256:createHash("sha256").update(dxf).digest("hex"),created_at:"2026-12-07T00:00:00Z"};
const placement={algorithm:"similarity-grid-2d-v1",cad_document_id:docId,cad_document_version:1,crs_code:3857,units:"meter",origin_m:[0,0],translation:[X,Y],scale:1,rotation_radians:0,rmse_grid_m:0,max_residual_grid_m:0,survey_grade:false};
const reference={ok:true,read_only:true,crs_code:3857,document_id:docId,version:1,sha256:doc.sha256,survey_grade:false,placement,placement_source:"reviewed_conversion",units:"meter",published_family:"lines",
 loss_report:{unsupported_entities:{},dropped_secondary_families:{},requires_acknowledgement:false},
 features:[{handle:"A1",layer:"SURVEY",entity:"POINT",geometry:{type:"Point",coordinates:[X,Y]}},
  {handle:"B2",layer:"AXIS",entity:"LINE",geometry:{type:"LineString",coordinates:[[X-50,Y],[X+50,Y]]}},
  {handle:"C3",layer:"AXIS",entity:"LINE",geometry:{type:"LineString",coordinates:[[X,Y-50],[X,Y+50]]}}]};
const rev="a".repeat(64),schema="b".repeat(64),allowed=n=>({name:n,available:true,actor_authorized:true});
const layer={id:"layer-parcels",source_id:"source-parcels",name:"Parcels",organization_id:org,project_id:pid,lifecycle:"active",layer_revision:1,capabilities:["render","feature_read"].map(allowed),
 source:{id:"source-parcels",lifecycle:"active",validation_state:"ready",feature_count:1,content_revision:rev,schema_revision:schema,stored_crs:{code:4326,unit:"degree"},schema:{geometry_family:"Polygon",fields:[]}}};
const square=(cx,cy,h)=>[[[cx-h,cy-h],[cx+h,cy-h],[cx+h,cy+h],[cx-h,cy+h],[cx-h,cy-h]]];
const d=30/(R*Math.PI/180);
const page3857={context:{organization_id:org,project_id:pid,layer_id:layer.id,source_id:layer.source_id,content_revision:rev,schema_revision:schema,geometry_included:true,response_crs:{code:3857}},items:[{feature_id:"parcel-1",geometry_state:"present",attributes:{},geometry:{type:"Polygon",coordinates:square(X,Y,30)}}],next_after_feature_id:null};
const page4326={context:{...page3857.context,response_crs:{code:4326}},items:[{feature_id:"parcel-1",geometry_state:"present",attributes:{},geometry:{type:"Polygon",coordinates:square(lon,lat,d),coordinate_reference:{code:4326}}}],next_after_feature_id:null};
const stats={valid:4,nodata:0,min:0,max:255,mean:128,std:64};
const raster={id:rasterId,name:"Ảnh nền thử",method:"upload",width:2,height:2,epsg:3857,bands:1,bounds:[lon-0.01,lat-0.01,lon+0.01,lat+0.01],maxzoom:18,tile_count:1,byte_size:2048,legend:[0,255],stats,created_at:"2026-12-07T00:00:00Z"};
// 1×1 opaque PNG.
const png=Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYPj/HwADAgH/eL9GtQAAAABJRU5ErkJggg==","base64");
let referenceCalls=0,tileCalls=0;
const writes=[];

const browser=await chromium.launch({headless:true,executablePath:process.env.OVG_CHROMIUM_PATH||undefined,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const context=await browser.newContext({viewport:{width:1600,height:900}});
 // The workspace key is "ovg-workspace:v1:<user id>:<org>:<project>" (workspace-presentation.ts); /me returns id "fixture".
 // A resumed camera disables the data auto-fit, so the drawing origin is exactly at the canvas centre.
 const workspaceKey="ovg-workspace:v1:fixture:"+org+":"+pid,cameraKey=workspaceKey+":camera";
 await context.addInitScript(([key,camera])=>{localStorage.setItem("ovg:chat-open","0");localStorage.setItem("ovg:chat-rail-min","1");
  if(!sessionStorage.getItem("ovg:smoke-camera")){localStorage.setItem(key,camera);sessionStorage.setItem("ovg:smoke-camera","1")}},
  [cameraKey,JSON.stringify({center:[lon,lat],zoom:17,bearing:0,pitch:0})]);
 const page=await context.newPage(),errors=[];
 page.setDefaultTimeout(30000);page.on("pageerror",e=>{errors.push(e.message);console.error("PAGE ERROR",e.message)});
 await context.route("**/*",route=>new URL(route.request().url()).hostname==="127.0.0.1"?route.continue():route.abort());
 await context.route("**/api/v1/**",async route=>{
  const u=new URL(route.request().url()),p=u.pathname,m=route.request().method();let body;
  // Every write is recorded except the read-only reference POST and the Workbench layout sync.
  if(m!=="GET"&&m!=="HEAD"&&!p.endsWith("/reference")&&!p.includes("/workbench-layout"))writes.push(m+" "+p);
  if(p.endsWith("/me"))body={id:"fixture",display_name:"CAD GIS Test",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Fixture",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"CAD GIS project",status:"active"}];
  else if(p.endsWith("/access/mine"))body={restricted:false};
  else if(p.endsWith("/map"))body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit"]};
  // Raster routes first: "/raster/layers" also ends with "/layers".
  else if(p.endsWith("/raster/layers"))body={items:[raster]};
  else if(/\/raster\/layers\/[^/]+\/tiles\/\d+\/\d+\/\d+\.png$/.test(p)){tileCalls++;return route.fulfill({body:png,headers:{"content-type":"image/png"}})}
  else if(p.endsWith("/layers"))body={items:[layer],next_after_id:null};
  else if(p.endsWith("/features"))body=u.searchParams.get("response_crs")==="3857"?page3857:page4326;
  else if(p.endsWith("/cad/documents"))body={items:[doc]};
  else if(p.endsWith("/cad/documents/"+docId+"/versions"))body={items:[doc]};
  else if(p.endsWith("/cad/documents/"+docId+"/versions/1/download"))return route.fulfill({body:dxf,headers:{"content-type":"application/octet-stream"}});
  else if(p.endsWith("/cad/documents/"+docId+"/versions/1/reference")){
   assert.equal(m,"POST");assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture-csrf");assert.deepEqual(route.request().postDataJSON(),{},"the client never sends placement");
   referenceCalls++;body=reference;
  }
  else if(p.endsWith("/cad/documents/"+docId+"/versions/1/links"))body={items:[]};
  else body={items:[],next_after_id:null};
  return route.fulfill({json:body});
 });
 const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4187/app";
 await page.goto(url,{waitUntil:"domcontentloaded"});
 const canvas=page.locator(".maplibregl-canvas").first();
 await canvas.waitFor();
 // Self-check: the app uses this workspace key, and it resumed the seeded camera instead of fitting the data.
 await page.waitForFunction(k=>localStorage.getItem(k)!==null,workspaceKey);
 await page.waitForTimeout(1000);
 const seeded=JSON.parse(await page.evaluate(k=>localStorage.getItem(k),cameraKey));
 assert.ok(Math.abs(seeded.center[0]-lon)<1e-6&&Math.abs(seeded.center[1]-lat)<1e-6&&seeded.zoom===17,"camera resumed over the drawing: "+JSON.stringify(seeded));
 // Mark the live map canvas: the same element must survive opening and closing the pane.
 await canvas.evaluate(el=>{el.dataset.ovgSmokeMark="map"});

 await page.getByRole("button",{name:"CAD ↔ GIS",exact:true}).click();
 const pane=page.getByRole("region",{name:"Tham chiếu CAD và GIS"});
 await pane.waitFor();
 const status=text=>pane.getByRole("status").filter({hasText:text}).first();
 await pane.locator("label",{hasText:"Bản vẽ DXF"}).locator("select").selectOption(docId);
 await pane.locator('svg[aria-label="Bản vẽ DXF 2D"]').waitFor();
 await status("Đã hiện 3 đối tượng CAD (chỉ đọc).").waitFor();
 assert.equal(referenceCalls,1,"one canonical reference lookup per version");

 // Side by side: both panes visible, not overlapping, the map not remounted.
 const mapBox=await canvas.boundingBox(),paneBox=await pane.boundingBox();
 assert.ok(mapBox&&paneBox&&mapBox.width>300&&paneBox.width>300&&mapBox.height>300,"both panes have room");
 assert.ok(mapBox.x+mapBox.width<=paneBox.x+1||paneBox.x+paneBox.width<=mapBox.x+1,"panes do not overlap");
 assert.equal(await page.locator('canvas[data-ovg-smoke-mark="map"]').count(),1,"map canvas kept");
 console.log("PASS GIS map and CAD reference pane side by side; map canvas kept");

 // CAD in GIS: the drawing is shown as a read-only overlay on the map.
 await pane.getByRole("button",{name:"Hiện trên bản đồ GIS"}).click();
 await pane.getByRole("checkbox",{name:/mat-bang\.dxf · v1 · 3 đối tượng/}).waitFor();

 // GIS in CAD: the layer is drawn under the drawing in drawing units.
 // The box is ticked only after the pinned feature read succeeds, so click and wait for the answer.
 const parcels=pane.getByRole("checkbox",{name:"Parcels"});
 await parcels.click();
 await status("Đã vẽ lớp Parcels dưới bản vẽ (chỉ đọc).").waitFor();
 assert.equal(await parcels.isChecked(),true);
 const under=pane.locator('svg[aria-label="Bản vẽ DXF 2D"] > g[aria-hidden="true"]');
 assert.ok(await under.locator("path").count()>=1,"GIS polygon drawn under the drawing");
 console.log("PASS GIS layer drawn under the DXF");

 // Raster underlay: tiles through the existing tile route, planned for the measured viewer size.
 await pane.locator("label",{hasText:"Ảnh nền"}).locator("select").selectOption(rasterId);
 await under.locator("image").first().waitFor({state:"attached"});
 const pixels=Number(await under.locator("[data-ovg-raster-pixels]").getAttribute("data-ovg-raster-pixels"));
 // Drawn width of a letterboxed (xMidYMid meet) viewer: bounded by both sides of the measured box.
 const drawn=await pane.locator('svg[aria-label="Bản vẽ DXF 2D"]').evaluate(svg=>{const v=svg.viewBox.baseVal;return Math.min(svg.clientWidth,svg.clientHeight*v.width/v.height)});
 assert.ok(pixels>0&&Math.abs(pixels-drawn)<=1,"tile zoom uses the measured drawn width "+drawn+", got "+pixels);
 assert.ok(drawn>=200,"the drawing has usable room in the pane: "+drawn+" px");
 const hrefs=await under.locator("image").evaluateAll(els=>els.map(e=>e.getAttribute("href")));
 assert.ok(hrefs.length>=1&&hrefs.length<=64&&hrefs.every(h=>h.includes("/api/v1/organizations/"+org+"/projects/"+pid+"/raster/layers/"+rasterId+"/tiles/")),"bounded tiles from the tile route: "+hrefs.join(" "));
 // The browser really loaded them through the authorized tile route.
 for(let i=0;i<40&&tileCalls<hrefs.length;i++)await page.waitForTimeout(250);
 assert.ok(tileCalls>=hrefs.length,"tiles fetched: "+tileCalls+" of "+hrefs.length);
 console.log("PASS raster underlay: "+hrefs.length+" tiles at "+pixels+" px");

 await page.screenshot({path:join(evidence,"spec102-two-pane.png")});
 console.log("EVIDENCE "+join(evidence,"spec102-two-pane.png"));
 await pane.locator('svg[aria-label="Bản vẽ DXF 2D"]').screenshot({path:join(evidence,"spec102-drawing-underlay.png")});
 console.log("EVIDENCE "+join(evidence,"spec102-drawing-underlay.png"));

 // CAD in GIS identify: clicking the CAD point on the map reports its handle and existing links (read-only).
 let identified=false;
 // Each click restarts the read-only links lookup, so wait for its answer before clicking again
 // (the overlay source may still be uploading to the GPU on the first click).
 for(let i=0;i<5&&!identified;i++){
  const b=await canvas.boundingBox();await page.mouse.click(b.x+b.width/2,b.y+b.height/2);
  identified=await status(/Handle CAD A1 · lớp SURVEY · POINT · chưa liên kết GIS/).waitFor({timeout:3000}).then(()=>true,()=>false);
 }
 assert.ok(identified,"clicking the CAD point on the map identifies handle A1; pane said "+JSON.stringify(await pane.getByRole("status").allTextContents())+", camera "+await page.evaluate(k=>localStorage.getItem(k),cameraKey));
 console.log("PASS CAD overlay on the GIS map identifies handle A1");

 // Closing the pane keeps the same map and camera and removes the CAD overlay sources.
 const before=JSON.parse(await page.evaluate(k=>localStorage.getItem(k),cameraKey));
 assert.deepEqual(before,seeded,"opening the pane and identifying did not move the camera");
 await page.getByRole("button",{name:"CAD ↔ GIS",exact:true}).click();
 await pane.waitFor({state:"detached"});
 assert.equal(await page.locator('canvas[data-ovg-smoke-mark="map"]').count(),1,"map canvas kept after closing the pane");
 await page.waitForTimeout(500);
 const after=JSON.parse(await page.evaluate(k=>localStorage.getItem(k),cameraKey));
 assert.ok(Math.abs(after.center[0]-before.center[0])<1e-6&&Math.abs(after.center[1]-before.center[1])<1e-6&&after.zoom===before.zoom,"camera kept");
 assert.deepEqual(writes,[],"a read-only reference writes nothing");
 assert.deepEqual(errors,[]);
 console.log("PASS pane closed: same map canvas and camera, no writes, no page errors");
}finally{await browser.close()}
