import {isDomainStudioRequest} from "./smoke-domain-chunk.mjs";
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",layer_revision:1,capabilities:[{name:"feature_read",available:true,actor_authorized:true},{name:"edit",available:true,actor_authorized:true,technical_supported:true}],source:{feature_count:100,content_revision:i===2?revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:i===2?"LineString":"Point",dimensions:"XY",fields:[{field_id:"fld_name",name:"Tên hiển thị",type:"text",nullable:false}]}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{fld_name:"Điểm "+i,name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:part===2?"LineString":"Point",coordinates:part===2?[[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],[106.60+(i%10)*.006+.002,10.58+part*.03+Math.floor(i/10)*.006+.002]]:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=false,pluginCalls=0,chunkCalls=0,manual,commits=[],revision="a".repeat(64),history=[],reverts=[];
 page.on("request",r=>{if(isDomainStudioRequest(r.url()))chunkCalls++});
 await page.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,method=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Test UI",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"rauthy",display_name:"Rauthy"}];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Bình Hưng",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Khảo sát số nhà xã Bình Hưng",status:"active"}];
  else if(p.endsWith("/map")&&method==="GET")body={configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:null}};
  else if(p.endsWith("/map")&&method==="PUT"){const payload=route.request().postDataJSON();body={operation_id:payload.operation_id,configuration_revision:2};}
  else if(p.endsWith("/changesets")&&method==="POST"){const payload=route.request().postDataJSON();commits.push(payload);body={id:p.includes("source2")?"commit-1":"commit-"+commits.length,status:"committed",operation_count:payload.operations.length,resulting_content_revision:p.includes("source2")?"c".repeat(64):"d".repeat(64),operation_id:payload.operation_id,source_id:p.includes("source2")?"source2":"source1",base_content_revision:payload.base_content_revision};if(p.includes("source2")){revision="c".repeat(64);history=[{id:"commit-1",source_id:"source2",actor_display_snapshot:"Test UI",summary:"Chỉnh đỉnh",operation_count:1,resulting_content_revision:revision,created_at:new Date().toISOString(),reverted_from_changeset_id:null}]}}
  else if(p.endsWith("/changesets")&&method==="GET")body={items:p.includes("source2")?history:[]};
  else if(p.includes("/changesets/")&&method==="GET"){const id=p.split("/").at(-1);const c=history.find(x=>x.id===id);if(!c)return route.fulfill({status:404,json:{}});body={...c,base_catalog_revision:1,resulting_catalog_revision:2,operations:[{id:"op-test",ordinal:1,feature_id:"f0",op_type:"update",before_geometry:null,after_geometry:null,before_properties:{fld_name:"Tên cũ"},after_properties:{fld_name:"Tên mới"}}]}}
  else if(p.endsWith("/revert")&&method==="POST"){const payload=route.request().postDataJSON(),target=p.split("/").at(-2);assert.equal(target,history[0].id);reverts.push(payload);revision=(reverts.length===1?"d":"e").repeat(64);body={...history[0],status:"committed",base_content_revision:history[0].resulting_content_revision,id:"revert-"+reverts.length,operation_id:payload.operation_id,summary:payload.summary,reverted_from_changeset_id:target,resulting_content_revision:revision};history=[body,...history]}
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
  else if(p.endsWith("/features")){const part=p.includes("layer2")?2:1;body={context:{organization_id:org,source_id:"source"+part,layer_id:"layer"+part,project_id:pid,content_revision:layer(part).source.content_revision,schema_revision:layer(part).source.schema_revision,geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};}
  else if(p.endsWith("/collaboration/edit-locks")&&method==="GET")body={items:[]};
  else if(p.endsWith("/collaboration/edit-locks")&&method==="POST")body={ok:true};
  else if(p.endsWith("/collaboration/edit-locks/release")&&method==="POST")body={ok:true};
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(url,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 assert.equal(pluginCalls,0);assert.equal(chunkCalls,0);
 assert.equal(await page.getByRole("button",{name:"Địa bàn",exact:true}).count(),0);
 assert.equal(await page.locator(".live-left label.live-layer").count(),2);

 const command=async(t)=>{const input=page.getByRole("textbox",{name:"Dòng lệnh GIS"});await input.fill(t);await input.press("Enter")};
 await command("NEWLAYER");const newDialog=page.getByRole("dialog",{name:"Tạo layer rỗng"});await newDialog.waitFor();await newDialog.getByLabel("Tên layer").fill("Tuyến kiểm thử");await newDialog.getByLabel("Hình học").selectOption("LineString");await newDialog.getByRole("button",{name:"＋ Thêm trường"}).click();await newDialog.getByLabel("Mã trường").fill("fld_name");await newDialog.getByLabel("Tên trường").fill("Tên");await newDialog.getByRole("button",{name:"Tạo layer",exact:true}).click();await newDialog.waitFor({state:"detached"});assert.equal(manual.geometry_family,"LineString");assert.equal(manual.fields[0].field_id,"fld_name");await page.getByText(/200 đang hiển thị/).waitFor();
 await page.locator('[data-layer-id="layer1"] .qgis-layer-name').click();await command("BULK");const b=page.getByRole("dialog",{name:"Sửa thuộc tính hàng loạt"});await b.waitFor();await b.getByLabel("Phạm vi").selectOption("fld_name");await b.getByLabel("Giá trị điều kiện").fill("Điểm 42");await b.getByLabel("Giá trị mới").fill("Đã sửa");await b.getByLabel(/Tôi xác nhận/).check();await b.getByRole("button",{name:"Lưu changeset"}).click();await b.waitFor({state:"detached"});assert.equal(commits.at(-1).operations.length,1);assert.equal(commits.at(-1).operations[0].properties.fld_name,"Đã sửa");assert.equal(commits.at(-1).operations[0].properties.so_nha,"1042");await page.getByText(/200 đang hiển thị/).waitFor();
 await page.locator('[data-layer-id="layer2"] .qgis-layer-name').click({button:"right"});await page.getByRole("menuitem",{name:"Mở bảng thuộc tính"}).click();await page.locator(".qgis-table tbody tr").first().click();await page.getByRole("button",{name:"Đóng bảng thuộc tính"}).click();
 await command("VERTEX");await page.locator(".advanced-editor").waitFor();await page.getByRole("button",{name:"＋ Chèn đỉnh"}).click();await command("UNDO");await page.waitForFunction(()=>document.querySelector(".advanced-editor select")?.options.length===2);await command("REDO");await page.waitForFunction(()=>document.querySelector(".advanced-editor select")?.options.length===3);await page.getByLabel("Kinh độ đỉnh").fill("106.601");await page.getByRole("button",{name:"Áp dụng tọa độ"}).click();await page.getByRole("button",{name:"Lưu hình học"}).click();await page.locator(".advanced-editor").waitFor({state:"detached"});assert.equal(commits.at(-1).operations[0].geometry.coordinates.length,3);assert.equal(commits.at(-1).operations[0].geometry.coordinates[0][0],106.601);
 await page.getByText(/200 đang hiển thị/).waitFor();await page.locator('[data-layer-id="layer2"] .qgis-layer-name').click();await command("UNDO");const undo=page.getByRole("dialog",{name:"Hoàn tác dữ liệu đã lưu"});await undo.getByRole("button",{name:"Xác nhận hoàn tác"}).click();await undo.waitFor({state:"detached"});await page.getByText(/200 đang hiển thị/).waitFor();await command("REDO");const redo=page.getByRole("dialog",{name:"Làm lại dữ liệu đã lưu"});await redo.getByRole("button",{name:"Xác nhận làm lại"}).click();await redo.waitFor({state:"detached"});assert.equal(reverts.length,2);assert.match(reverts[0].summary,/^UNDO/);assert.match(reverts[1].summary,/^REDO/);
 await page.getByText(/200 đang hiển thị/).waitFor();await command("EDITHISTORY");const audit=page.getByRole("dialog",{name:"Lịch sử biên tập layer"});await audit.getByLabel("Lọc người chỉnh sửa").selectOption("Test UI");await audit.getByLabel("Tìm nhật ký").fill("Chỉnh đỉnh");await audit.getByRole("button",{name:/Chỉnh đỉnh/}).click();await audit.getByText("Cập nhật · f0 · Thuộc tính").click();await audit.getByText("Tên mới",{exact:true}).waitFor();await audit.getByRole("button",{name:"Đóng",exact:true}).click();
 await page.getByText(/200 đang hiển thị/).waitFor();await command("LINE");await command("106.60,10.65");await command("106.61,10.66");await command("U");assert.equal((await page.locator(".core-sketch-measure dd").first().innerText()).trim(),"1");await command("REDO");assert.equal((await page.locator(".core-sketch-measure dd").first().innerText()).trim(),"2");await command("ESC");
 assert.deepEqual(errors,[]);console.log("Advanced editor UI: create, bulk, vertex, sketch and committed undo/redo passed");
}finally{await browser.close()}
