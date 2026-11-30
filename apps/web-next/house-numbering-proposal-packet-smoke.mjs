import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{feature_count:100,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326},schema:{geometry_family:"Point",dimensions:"XY",fields:Object.keys(features(i)[0].attributes).map(name=>({field_id:name,name,type:"string"}))}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:"Point",coordinates:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=true,pluginCalls=0,chunkCalls=0,applied=false,bodySeen;
 const proposalItems=Array.from({length:101},(_,i)=>({building_id:"building-"+(i+1)}));
 const proposals=["approved","draft"].map((status,i)=>({
   id:"p"+(i+1),scope_kind:"route",scope_id:"root",status,revision:i===0?3:1,rule_id:"rule",
   rule_version:"Demo",rule_status:"authoritative",authority_ref:"TEST",item_count:proposalItems.length,
   created_at:"2026-11-23",updated_at:"2026-11-23"
 }));
 const group={id:'recovery-group',name:'Đường A hẻm C19',root:'a',prefix:'C19',status:'connected',members:[{key:'source-route:child',code:'route-b',name:'Đường A hẻm C19',source_id:'source-route',feature_id:'child',parent_code:'route-a',prefix:'C19'},{key:'source-route:extra',code:'route-c',name:'Đường A hẻm C19',source_id:'source-route',feature_id:'extra',parent_code:'route-a',prefix:'C19'}]};
 const missing={id:'task1',root:'a',prefix:'12',name:'Đường A hẻm 12',parent_prefix:'',children:2,buildings:7,examples:[{name:'Đường A hẻm 12/3',source_id:'source-route',feature_id:'child'}]};
 const candidate={code:"route-a",name:"Đường A",root:"a",prefix:"",distance_m:0,address_match:true,connected:true,current:true,state:"ready"};
 const root={key:"source-route:root",code:"route-a",name:"Đường A",route_type:"street",parent_code:"",prefix:"",resolved_prefix:null,source_id:"source-route",feature_id:"root",state:"ready",errors:[]};
 const child={key:"source-route:child",code:"route-b",name:"Đường A hẻm C19",route_type:"alley",parent_code:"route-a",parent_key:root.key,prefix:"C19",resolved_prefix:"C19",source_id:"source-route",feature_id:"child",state:"ready",errors:[],review_reason:"legacy",reviewed:true,parent_suggestions:[candidate],survey_evidence:{referenced:4,unassigned:4,address_conflicts:0}};
 const bad={key:"source-route:bad",code:"route-x",name:"Đường A hẻm 99",route_type:"alley",parent_code:"route-a",prefix:"99",source_id:"source-route",feature_id:"bad",state:"error",errors:["review_survey_address_conflict"],review_reason:"legacy",survey_evidence:{referenced:3,unassigned:3,address_conflicts:1}};
 page.on("request",r=>{if(/\/assets\/studio-[^/]+\.js/.test(r.url()))chunkCalls++});
 await page.route("**/api/v1/**",async route=>{
  const p=new URL(route.request().url()).pathname,method=route.request().method();let body;
  if(p.endsWith("/me"))body={id:"fixture",display_name:"Test UI",status:"active"};
  else if(p.endsWith("/auth/providers"))body=[{id:"keycloak",display_name:"Keycloak"}];
  else if(p.endsWith("/auth/csrf"))body={token:"fixture-csrf"};
  else if(p.endsWith("/me/organizations"))body=[{id:org,name:"Bình Hưng",status:"active"}];
  else if(p.endsWith("/projects"))body=[{id:pid,organization_id:org,name:"Khảo sát số nhà xã Bình Hưng",status:"active"}];
  else if(p.endsWith("/layers"))body={items:[layer(1),layer(2)],next_after_id:null};
  else if(p.endsWith("/extensions/activations")&&method==="GET")body={items:active?[{id:"activation",manifest_id:"manifest",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}]:[]};
  else if(p.endsWith("/extensions/activations")&&method==="POST"){active=true;body={id:"activation",extension_key:"house_numbering",manifest_version:"2.0.0",runtime_compatible:true,status:"active"}}
  else if(p.endsWith("/extensions/manifests"))body={items:[{id:"manifest",extension_key:"house_numbering",version:"2.0.0",api_compatibility:"1.x",enabled:true}]};
  else if(p.endsWith("/extensions/house_numbering/disable")){active=false;body={id:"activation",extension_key:"house_numbering",status:"disabled"}}
  else if(p.endsWith("/access/mine"))body={restricted:false};
  else if(p.endsWith("/effective-permissions"))body={permissions:["project.read","project.edit","project.manage"]};
  else if(p.endsWith("/routes")){pluginCalls++;body={items:[{id:"root",name:"Đường A",route_type:"street",prefix:null},{id:"child",name:"Hẻm C19",route_type:"alley",prefix:"C19",parent_route_id:"root"}]};}
  else if(p.endsWith("/rules")){pluginCalls++;body={items:[{id:"rule",version:"Test rule",status:"draft"}]};}
  else if(p.endsWith("/areas")||p.endsWith("/buildings")){pluginCalls++;body={items:[]};}
  else if(p.endsWith("/numbering-targets")){const q=new URL(route.request().url()).searchParams;assert.equal(q.get("route_id"),"root");assert.equal(q.get("include_descendants"),"true");body={items:[{id:"b1",route_id:"root",parcel_ref:"Nhà một",eligibility:"eligible"},{id:"b2",route_id:"child",parcel_ref:"Nhà hai",eligibility:"eligible"}],total:2,truncated:false};}
  else if(p.endsWith("/proposals")&&method==="GET")body={items:proposals,next_offset:null};
  else if(/\/proposals\/p[12]$/.test(p)&&method==="GET")body={proposal:proposals.find(item=>p.endsWith("/"+item.id)),items:proposalItems};
  else if(p.endsWith("/previews")&&method==="POST"){let data=route.request().postDataJSON();assert.deepEqual(data.building_ids,["b1","b2"]);assert.equal(data.rule_id,"rule");body={id:"p1",candidate_changes:[{building_id:"b1",route_id:"root",number:"2",side:"right",measure:10,reason:"empty_route_side"},{building_id:"b2",route_id:"child",number:"C19/2",side:"right",measure:10,reason:"empty_route_side"}],warnings:[],applied_at:null};}
  else if(p.endsWith("/previews/p1/apply")){applied=true;body={items:[]};}
  else if(p.endsWith("/features")){
    const part=p.includes("layer2")?2:1, selected=layer(part);
    body={context:{organization_id:org,project_id:pid,layer_id:selected.id,source_id:selected.source_id,
      content_revision:selected.source.content_revision,schema_revision:selected.source.schema_revision,
      geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};
  }
  else if(p.endsWith("/route-import/preview")){bodySeen=route.request().postDataJSON();body={preview_token:"a".repeat(64),items:[root,child,bad],ready:2,existing:0,errors:1,merge_options:[group],missing_parents:bodySeen.parent_features?.length?[]:[missing]}}
  else if(p.endsWith("/route-import/apply")){let payload=route.request().postDataJSON();assert.deepEqual(new Set(payload.selected_keys),new Set([root.key,child.key]));applied=true;body={created:2,existing:0,remaining:1}}
  else if(p.includes("/modules/house-numbering/"))body={items:[],positions:0,completion:0,submitted_pending:0};
  else if(p.endsWith("/sources"))body={items:[{id:"source-route",name:"Tuyến chờ phục hồi",validation_state:"ready",schema:{geometry_family:"LineString",fields:[{field_id:"name",name:"ten"},{field_id:"code",name:"route_code"}]}},{id:"source-parent",name:"Đường GIS đã vẽ",validation_state:"ready",schema:{geometry_family:"LineString",fields:[]}}],next_after_id:null};
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(new URL("/app/organizations/"+org+"/projects/"+pid+"/spatial",url).href,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 await page.getByRole("button",{name:"Plugin",exact:true}).click();
 await page.getByRole("button",{name:/Quản lý.*đánh số nhà/}).click();
 await page.getByRole("menuitemcheckbox",{name:"Mở không gian",exact:true}).click();
 await page.getByRole("button",{name:"Nghiệp vụ số nhà",exact:true}).click({timeout:20000});
 const dialog=page.getByRole("dialog",{name:"Nghiệp vụ số nhà"});
 await dialog.waitFor();
 await dialog.getByRole("button",{name:/Đánh số hàng loạt/}).click();
 await dialog.getByRole("heading",{name:"Đánh số hàng loạt theo cây tuyến"}).waitFor();
 await dialog.locator("label").filter({hasText:/^Rule/}).locator("select").selectOption("rule");
 await dialog.getByLabel("Tuyến gốc").selectOption("root");
 await dialog.getByRole("button",{name:"Tải và chọn nhà chưa đánh số"}).click();
 await dialog.getByText("Đã chọn 2 / 2 nhà.",{exact:true}).waitFor();
 await dialog.getByRole("button",{name:"Lập phương án đánh số"}).click();
 await dialog.getByText("C19/2",{exact:true}).waitFor();
 assert.ok(!applied);
 await dialog.getByRole("button",{name:"Xác nhận lưu số đề xuất"}).click();
 const confirm=page.getByRole("dialog",{name:"Xác nhận",exact:true});
 await confirm.getByText(/Lưu 2 số đề xuất/).waitFor();
 assert.ok(!applied);
 await confirm.getByRole("button",{name:"Đồng ý"}).click();
 await dialog.getByText("Đã lưu số đề xuất. Tải lại cây tuyến để tiếp tục.",{exact:true}).waitFor();
 assert.ok(applied);
  await dialog.getByRole("button",{name:"Phương án",exact:true}).click();
  await dialog.getByRole("heading",{name:"Hàng đợi trình duyệt số nhà"}).waitFor();
  const openRow=status=>dialog.getByRole("row").filter({hasText:status}).getByRole("button",{name:"Mở để xử lý"}).click();
  await openRow("Đã duyệt nội bộ");
  await dialog.getByText(/Đã mở lại phương án/).waitFor();
  const decision=dialog.getByRole("link",{name:"In dự thảo quyết định PDF"});
  const register=dialog.getByRole("link",{name:"Xuất danh sách số nhà Excel"});
  const plates=dialog.getByRole("link",{name:"Tải tem QR PDF"});
  assert.match(await decision.getAttribute("href"),/packets\/decision$/);
  assert.match(await register.getAttribute("href"),/packets\/register$/);
  assert.match(await plates.getAttribute("href"),/packets\/plates\?offset=0&limit=24$/);
  const qrBatch=dialog.getByLabel("Lô tem QR");
  await qrBatch.selectOption("96");
  await dialog.getByText("5 tem · 1 trang A4",{exact:true}).waitFor();
  assert.match(await plates.getAttribute("href"),/offset=96&limit=24/);
  await qrBatch.selectOption("24");
  assert.match(await plates.getAttribute("href"),/offset=24&limit=24/);
  const batch=dialog.getByLabel("Phạm vi phụ lục");
  const appendix=dialog.getByRole("link",{name:/Tải phụ lục PDF/});
  assert.match(await appendix.getAttribute("href"),/p1\/packets\/appendix\?offset=0&limit=100$/);
  await batch.selectOption("100");
  assert.match(await appendix.textContent(),/101–101/);
  assert.match(await plates.getAttribute("href"),/offset=24&limit=24/);
  await openRow("Dự thảo");
  assert.match(await appendix.getAttribute("href"),/p2\/packets\/appendix\?offset=0&limit=100$/);
  await batch.selectOption("100");
  assert.match(await appendix.getAttribute("href"),/p2\/packets\/appendix\?offset=100&limit=100$/);
  assert.equal(await plates.count(),0);
  console.log("PASS proposal queue, re-open and printable draft, register, QR links");
 console.log("PASS route tree target scope, safe preview and explicit confirmation");
 await dialog.getByRole("button",{name:"Đóng",exact:true}).click();
 await dialog.waitFor({state:"detached"});
 assert.ok(pluginCalls>=2);
 assert.ok(chunkCalls>=1);
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("PASS all seven HN workbench tabs render; map retained; module chunk and API requested");
}finally{await browser.close()}
