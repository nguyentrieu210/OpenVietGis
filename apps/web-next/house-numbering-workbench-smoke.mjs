import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const url=process.env.OVG_TEST_URL||"http://127.0.0.1:4176/rewrite/?live=1";
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});const errors=[];page.on("pageerror",e=>errors.push(e.message));
 const org="fixture-org",pid="fixture-project",layer=(i)=>({id:"layer"+i,source_id:"source"+i,name:"Khảo sát số nhà · Phần 0"+i,lifecycle:"active",capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{schema:{geometry_family:"Point",fields:[{field_id:"so_nha",name:"Số nhà",type:"string"}]},feature_count:100,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),stored_crs:{code:4326}}});
 const features=part=>Array.from({length:100},(_,i)=>({feature_id:"f"+i,geometry_state:"present",attributes:{name:"Điểm "+i,ap:"Ấp "+part,ten_duong:i<50?"Đường A":"Đường B",hem:i%2===0?"12":"",so_nha:String(1000+i),hien_trang:"Nhà ở",trang_thai:"khop"},geometry:{type:"Point",coordinates:[106.60+(i%10)*.006,10.58+part*.03+Math.floor(i/10)*.006],coordinate_reference:{code:4326}}}));
 let active=true,pluginCalls=0,chunkCalls=0;
 const exports = [];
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
  else if(p.endsWith("/areas")||p.endsWith("/routes")||p.endsWith("/rules")||p.endsWith("/buildings")){pluginCalls++;body={items:[]};}
  else if(p.endsWith("/features")){const part=p.includes("layer2")?2:1;body={context:{organization_id:org,layer_id:"layer"+part,source_id:"source"+part,project_id:pid,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),geometry_included:true,response_crs:{code:4326}},items:features(part),next_after_feature_id:null};}
  else if(p.endsWith("/house-numbering/exports")&&method==="POST"){
    const payload=route.request().postDataJSON();
    exports.push(payload);
    body={artifact_id:"artifact-"+exports.length,filename:"so-nha."+payload.output_format,sha256:"a".repeat(64),
      byte_size:100,record_count:2,include_private:payload.include_private};
  }
  else if(p.includes("/modules/house-numbering/"))body={items:[],positions:0,completion:0,submitted_pending:0};
  else if(p.endsWith("/sources"))body={items:[]};
  else return route.fulfill({status:404,json:{}});
  return route.fulfill({json:body});
 });
 await page.goto(url,{waitUntil:"domcontentloaded"});
 await page.getByText(/200 đang hiển thị/).waitFor({timeout:20000});
 await page.getByRole("button",{name:"Plugin",exact:true}).click();
 await page.getByRole("button",{name:/Quản lý.*đánh số nhà/}).click();
 await page.getByRole("menuitemcheckbox",{name:"Mở không gian",exact:true}).click();
 await page.getByRole("button",{name:"Nghiệp vụ số nhà",exact:true}).click({timeout:20000});
 const dialog=page.getByRole("dialog",{name:"Nghiệp vụ số nhà"});
 await dialog.waitFor();
 const tabs=[
 ["Địa bàn & công trình","Cấu trúc địa bàn"],
 ["Đánh số hàng loạt","Đánh số hàng loạt theo cây tuyến"],
 ["Phương án","Phương án và phê duyệt"],
 ["Nhập & đối soát","Nhập nguồn chứng cứ"],
 ["Khảo sát & tiến độ","Khảo sát hiện trường offline"],
 ["Hồ sơ & biển số","Hồ sơ, biểu mẫu và biển số"],
 ["Tra cứu & bàn giao","Xuất và bàn giao"]
 ];
 for(const [tab,heading] of tabs){
  await dialog.getByRole("button",{name:tab,exact:true}).click();
  await dialog.getByRole("heading",{name:heading,exact:true}).waitFor();
  console.log("PASS "+tab);
 }
 const form=dialog.getByRole("region",{name:"Xuất và bàn giao"});
 const submit=form.getByRole("button",{name:"Tạo gói xuất"});
 await form.getByLabel("Định dạng tệp").selectOption("dxf");
 await submit.click();
 await form.getByRole("link",{name:"Tải so-nha.dxf"}).waitFor();
 assert.deepEqual(exports[0],{fields:["building_id","house_number","route_name","parcel_number"],output_format:"dxf",include_private:false,purpose:null});
 await form.getByLabel("Xuất dữ liệu hộ dân hạn chế").check();
 assert.equal(await form.getByRole("link").count(),0);
 assert.equal(await submit.isDisabled(),true);
 await form.getByLabel("Định dạng tệp").selectOption("csv");
 await form.getByLabel("Mã công trình").uncheck();
 await form.getByLabel("Thông tin liên hệ").check();
 await form.getByLabel("Mục đích xuất dữ liệu hạn chế").fill("Bàn giao theo yêu cầu");
 await submit.click();
 const link=form.getByRole("link",{name:"Tải so-nha.csv"});
 await link.waitFor();
 assert.match(await link.getAttribute("href"),/\/exports\/artifact-2\/download$/);
 assert.deepEqual(exports[1],{fields:["contact"],output_format:"csv",include_private:true,purpose:"Bàn giao theo yêu cầu"});
 await form.getByLabel("Xuất dữ liệu hộ dân hạn chế").uncheck();
 assert.equal(await form.getByRole("link").count(),0);
 assert.equal(await form.getByLabel("Mã công trình").isChecked(),true);
 console.log("PASS public DXF and explicit private CSV fields, purpose and download scope");
 await dialog.getByRole("button",{name:"Đóng",exact:true}).click();
 await dialog.waitFor({state:"detached"});
 assert.ok(pluginCalls>=4);
 assert.ok(chunkCalls>=1);
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("PASS all seven HN workbench tabs render; map retained; module chunk and API requested");
}finally{await browser.close()}
