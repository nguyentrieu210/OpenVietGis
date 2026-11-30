import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {readFileSync,existsSync} from "node:fs";
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",layer_revision:1,capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{feature_count:100,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:"Point",dimensions:"XY",fields:[]}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:"Point",coordinates:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=false,pluginCalls=0,chunkCalls=0;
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
  else if(p.endsWith("/map")&&method==="PUT")body={operation_id:route.request().postDataJSON().operation_id,configuration_revision:2};
  else if(p.endsWith("/layers"))body={items:[layer(1),layer(2)],next_after_id:null};
  else if(p.endsWith("/extensions/activations")&&method==="GET")body={items:active?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}]:[]};
  else if(p.endsWith("/extensions/activations")&&method==="POST"){active=true;body={id:"activation",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}}
  else if(p.endsWith("/extensions/manifests"))body={items:[{id:"manifest",extension_key:"house_numbering",version:"2.0.0",api_compatibility:"1.x",enabled:true}]};
  else if(p.endsWith("/extensions/house_numbering/disable")){active=false;body={id:"activation",extension_key:"house_numbering",status:"disabled"}}
  else if(p.endsWith("/access/mine"))body={restricted:false,rules:[]};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/areas")||p.endsWith("/routes")||p.endsWith("/rules")||p.endsWith("/buildings")){pluginCalls++;body={items:[]};}
  else if(p.endsWith("/features")){const part=p.includes("layer2")?2:1;body={context:{organization_id:org,layer_id:"layer"+part,source_id:"source"+part,project_id:pid,content_revision:layer(part).source.content_revision,schema_revision:layer(part).source.schema_revision,geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};}
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(url,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 assert.equal(pluginCalls,0);assert.equal(chunkCalls,0);
 assert.equal(await page.getByRole("button",{name:"Địa bàn",exact:true}).count(),0);
 assert.equal(await page.locator(".live-left label.live-layer").count(),2);
 const market=page.getByRole("dialog",{name:"Chợ ứng dụng"});
 const openMarket=async()=>{await page.getByRole("button",{name:/Chợ ứng dụng/}).first().click();await market.waitFor()};
 await openMarket();await market.getByRole("textbox",{name:"Tìm ứng dụng"}).count().then(async n=>{if(n)await market.getByRole("textbox",{name:"Tìm ứng dụng"}).fill("đánh số nhà");else await market.getByRole("searchbox",{name:"Tìm ứng dụng"}).fill("đánh số nhà")});
 await market.getByRole("button",{name:"Cài vào dự án",exact:true}).click();
 await market.getByRole("button",{name:"Ngừng sử dụng",exact:true}).waitFor({timeout:20000});assert.equal(active,true);
 await market.getByRole("button",{name:"Ngừng sử dụng",exact:true}).click();await market.waitFor({state:"detached"});await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 await openMarket();await market.getByRole("button",{name:/Quản lý và đánh số nhà/}).click();await market.getByRole("button",{name:"Gỡ khỏi dự án",exact:true}).click();
 const confirm=page.getByRole("dialog",{name:"Xác nhận",exact:true});await confirm.getByRole("button",{name:"Gỡ",exact:true}).click();await market.getByRole("button",{name:"Cài vào dự án",exact:true}).waitFor();
 assert.equal(active,false);await market.getByRole("button",{name:"Đóng",exact:true}).click();await page.getByText(/200 đang hiển thị/).waitFor();assert.deepEqual(errors,[]);
 console.log("PASS Core independent, official plugin install, return to Core, revoke and preserve layer data");
}finally{await browser.close()}
