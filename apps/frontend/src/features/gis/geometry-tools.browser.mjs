import assert from "node:assert/strict";
import {expect} from "@playwright/test";

async function verifyManualLayer(page) {
  const catalog=page.locator(".desk-source-catalog"),opened=await catalog.evaluate(el=>el.open);
  if(!opened)await catalog.locator(":scope > summary").click();
  const form=catalog.locator("details").filter({has:page.locator(":scope > summary",{hasText:"Tạo lớp vector trống"})});
  const ctx=new URL(page.url()).pathname.match(/\/organizations\/([^/]+)\/projects\/([^/]+)/);
  const scope={organization_id:ctx[1],project_id:ctx[2]};
  let operation="",posts=0;
  const matcher=url=>url.pathname.endsWith("/layers/manual")||url.pathname.endsWith("/layers/created-fixture");
  const handler=async route=>{
    const req=route.request();
    if(req.method()==="GET")return route.fulfill({json:{...scope,id:"created-fixture",lifecycle:"active",name:"Survey fixture",source_id:"survey-src",
      source:{...scope,id:"survey-src",schema:{geometry_family:"Point"}}}});
    const body=req.postDataJSON();
    assert.equal(await req.headerValue("x-openvietgis-csrf"),"fixture");
    assert.equal(body.name,"Survey fixture");assert.deepEqual(body.fields,[]);
    if(!posts++) {operation=body.operation_id;return route.abort("connectionreset");}
    assert.equal(body.operation_id,operation);
    return route.fulfill({json:{operation_id:operation,source_id:"survey-src",layer_id:"created-fixture"}});
  };
  await page.route(matcher,handler);
  try{
    await form.locator(":scope > summary").click();
    await form.getByLabel("Tên lớp mới").fill("Survey fixture");
    await form.getByRole("button",{name:"Tạo hoặc đối soát lớp"}).click();
    await expect(form.getByRole("status")).toBeVisible();
    await form.getByLabel("Tên lớp mới").fill("Different request");
    await form.getByRole("button",{name:"Tạo hoặc đối soát lớp"}).click();
    await expect(form.getByRole("status")).toContainText("chưa xác nhận");
    assert.equal(posts,1);
    await form.getByLabel("Tên lớp mới").fill("Survey fixture");
    await form.getByRole("button",{name:"Tạo hoặc đối soát lớp"}).click();
    await expect(form.getByRole("status")).toContainText("Đã xác nhận lớp Survey fixture");
    assert.equal(posts,2);
    await form.locator(":scope > summary").click();
    if(!opened)await catalog.locator(":scope > summary").click();
  }finally{await page.unroute(matcher,handler);}
}

export async function verifyBulkAttributes(page) {
  await verifyManualLayer(page);
  const section=page.locator("details").filter({has:page.locator(":scope > summary",{hasText:"Tính trường, ghép Excel"})});
  const ids=["A","C"];
  let commits=0,leases=0,releases=0;
  const matcher=url=>/\/(editing\/capabilities|edit-locks\/batch(?:\/release)?|feature-versions|changesets)$/.test(url.pathname);
  const handler=async route=>{
    const req=route.request(),p=new URL(req.url()).pathname;
    if(p.endsWith("/editing/capabilities"))return route.fulfill({json:{lease_token:true,feature_revision_preconditions:true,
      limits:{max_operations_per_commit:100,max_feature_versions_per_request:100},feature_set_lease:{max_features_per_request:100}}});
    const input=req.postDataJSON();
    assert.equal(await req.headerValue("x-openvietgis-csrf"),"fixture");
    if(p.endsWith("/edit-locks/batch")){
      assert.deepEqual([...input.feature_ids].sort(),ids);leases++;
      return route.fulfill({json:{items:ids.map(feature_id=>({feature_id,source_id:"source",actor_id:"tester",expires_at:new Date(Date.now()+45000).toISOString()}))}});
    }
    if(p.endsWith("/batch/release")){releases++;return route.fulfill({json:{released:true,count:2}});}
    if(p.endsWith("/feature-versions"))return route.fulfill({json:{source_id:"source",content_revision:"c1",schema_revision:"s1",
      items:ids.map(feature_id=>({feature_id,tombstone:false,exists:true,feature_revision:"rev-"+feature_id}))}});
    assert.ok(input.lease_token);
    assert.deepEqual(input.operations.map(op=>[op.feature_id,op.properties.amount,op.expected_feature_revision]),ids.map(id=>[id,12,"rev-"+id]));
    assert.ok(input.operations.every(op=>op.op_type==="update" && op.properties.observed));
    commits++;
    return route.fulfill({json:{id:"confirmed-bulk",operation_id:input.operation_id,source_id:"source",actor_id:"tester",status:"committed",
      operation_count:2,base_content_revision:"c1",resulting_content_revision:"c2"}});
  };
  await page.route(matcher,handler);
  try{
    await section.locator(":scope > summary").click();
    await section.getByRole("combobox",{name:/^Trường đích/}).selectOption("amount");
    await section.getByLabel("Biểu thức",{exact:true}).fill("[amount] * 6");
    await section.getByRole("button",{name:"Tính trước cho 2 FID"}).click();
    await expect(section.getByText("A · 12",{exact:true})).toBeVisible();
    await section.getByRole("button",{name:"Xác nhận ghi thuộc tính"}).click();
    await expect.poll(()=>releases).toBe(1);
    assert.equal(commits,1);assert.equal(leases,1);
    await section.getByLabel("Phép cập nhật").selectOption("join");
    await section.getByLabel("Bảng Excel hoặc TSV").setInputFiles({name:"amount.tsv",mimeType:"text/tab-separated-values",
      buffer:Buffer.from("lookup\tnew\n2\t35\n")});
    await section.getByLabel("Trường khóa của lớp").selectOption("amount");
    await section.getByRole("button",{name:"Tính trước cho 2 FID"}).click();
    await expect(section.getByText("C · 35",{exact:true})).toBeVisible();
    await section.locator(":scope > summary").click();
  }finally{await page.unroute(matcher,handler);}
}

/** Exercise the guarded GIS editor against the built UI. The caller supplies its fixture project. */
export async function verifyGeometryTools(page) {
  const section=page.locator("details").filter({has:page.locator(":scope > summary",{hasText:"Tạo và biến đổi hình học"})});
  const ctx=page.url().match(/\/app\/organizations\/([^/]+)\/projects\/([^/]+)/);
  assert.ok(ctx);
  const root="/api/v1/organizations/"+ctx[1]+"/projects/"+ctx[2];
  let commits=0,lockRequests=0,simulateUnknown=true,receipt=null,generated="";
  const line={type:"LineString",coordinates:[[106,16],[106.005,16.005]]};
  const matcher=url=>url.pathname.startsWith(root+"/");
  const handler=async route=>{
    const req=route.request(),path=new URL(req.url()).pathname.slice(root.length);
    if(path==="/editing/relations" && req.method()==="GET")return route.fulfill({json:{items:[]}});
    if(path==="/layers/roads/query"){
      const body=req.postDataJSON();
      assert.equal(await req.headerValue("x-openvietgis-csrf"),"fixture");
      assert.equal(body.expected_content_revision,"c1");assert.equal(body.expected_schema_revision,"s1");
      return route.fulfill({json:{source_id:"source",layer_id:"roads",content_revision:"c1",schema_revision:"s1",attribute_only:true,
        query_fingerprint:"fixture-search",offset:0,limit:100,total_count:1,has_more:false,
        items:[{feature_id:"C",geometry:null,geometry_state:"present",attributes:{amount:2}}]}});
    }
    if(path==="/editing/capabilities")return route.fulfill({json:{lease_token:true,feature_revision_preconditions:true,
      limits:{max_operations_per_commit:100,max_feature_versions_per_request:100},feature_set_lease:{max_features_per_request:100}}});
    if(path.endsWith("/geometry-preview")){
      const input=req.postDataJSON();
      assert.deepEqual(input,{action:"split",content_revision:"c1",schema_revision:"s1",feature_ids:["A"],blade:[[106,16],[106.01,16]]});
      return route.fulfill({json:{source_id:"source",content_revision:"c1",geometries:[line,{type:"LineString",coordinates:[[106.005,16.005],[106.01,16.01]]}]}});
    }
    if(path.endsWith("/pro/geometry")){
      const input=req.postDataJSON();
      assert.equal(input.operation,"rotate");assert.equal(input.angle,45);
      assert.deepEqual(input.primary,{layer_id:"roads",content_revision:"c1",schema_revision:"s1",feature_ids:["A"]});
      return route.fulfill({json:{source_id:"source",content_revision:"c1",items:[{geometry:line}]}});
    }
    if(path.startsWith("/collaboration/edit-locks")){lockRequests++;return route.fulfill({status:409,json:{detail:"unexpected lease on new FID"}});}
    if(path.endsWith("/feature-versions")){
      const {feature_ids:ids}=req.postDataJSON();generated=ids[0];
      return route.fulfill({json:{source_id:"source",content_revision:"c1",schema_revision:"s1",items:ids.map(feature_id=>({feature_id,feature_revision:null,exists:false,tombstone:false}))}});
    }
    if(path.endsWith("/changesets")){
      if(req.method()==="GET")return route.fulfill({json:{items:receipt?[receipt]:[]}});
      const body=req.postDataJSON();commits++;
      assert.equal(await req.headerValue("x-openvietgis-csrf"),"fixture");
      assert.equal(body.operations[0].expected_feature_revision,null);
      assert.equal(body.operations[0].feature_id,generated);assert.equal(body.operations[0].op_type,"create");
      assert.deepEqual(body.operations[0].geometry,{type:"LineString",coordinates:[[106,16],[106.01,16.01]]});
      assert.equal(body.base_content_revision,"c1");assert.equal(body.base_schema_revision,"s1");
      receipt={id:"confirmed-create",source_id:"source",actor_id:"tester",operation_id:body.operation_id,base_content_revision:"c1",
        resulting_content_revision:"c2",status:"committed",operation_count:1};
      if(simulateUnknown){simulateUnknown=false;return route.abort("connectionreset");}
      return route.fulfill({json:receipt});
    }
    return route.fallback();
  };
  await page.route(matcher,handler);
  try{
    const toolbar=page.getByRole("toolbar",{name:"Thanh công cụ GIS 2",exact:true});
    const addLine=toolbar.getByRole("button",{name:"Vẽ đường",exact:true});
    await expect(toolbar.getByRole("button",{name:"Vẽ điểm",exact:true})).toBeDisabled();
    await expect(toolbar.getByRole("button",{name:"Vẽ vùng",exact:true})).toBeDisabled();
    await expect(addLine).toBeEnabled();
    await addLine.click();
    await expect(section).toHaveAttribute("open","");
    const canvas=page.locator(".desk-map-host canvas.maplibregl-canvas"),bounds=await canvas.boundingBox();
    const xy=section.getByLabel(/Tọa độ LineString/);
    const draw=section.getByRole("button",{name:"Lấy đỉnh trên bản đồ",exact:true});
    await expect(addLine).toHaveAttribute("aria-pressed","true");
    await expect(draw).toHaveAttribute("aria-pressed","true");
    const x=bounds.x+bounds.width*.4,y=bounds.y+bounds.height*.4;
    await page.mouse.click(x,y);await page.mouse.click(x+45,y+10);
    const sketch=await xy.inputValue();
    assert.equal(sketch.trim().split(/\s+/).length,2);
    await canvas.focus();await page.keyboard.down("Space");
    await page.mouse.move(x+20,y+25,{steps:3});await page.mouse.click(x+20,y+25);await page.keyboard.up("Space");
    await expect(xy).toHaveValue(sketch);
    await toolbar.getByRole("button",{name:"Hoàn tác bản nháp",exact:true}).click();
    assert.equal((await xy.inputValue()).trim().split(/\s+/).length,1);
    await toolbar.getByRole("button",{name:"Làm lại bản nháp",exact:true}).click();
    await expect(xy).toHaveValue(sketch);
    await canvas.focus();await page.keyboard.press("Enter");
    await expect(draw).toHaveAttribute("aria-pressed","false");
    await expect(section.getByRole("button",{name:"Xác nhận ghi hình học"})).toBeVisible();
    assert.equal(commits,0);
    await addLine.click();await expect(draw).toHaveAttribute("aria-pressed","true");
    await section.locator(":scope > summary").click();
    await section.locator(":scope > summary").click();
    await expect(draw).toHaveAttribute("aria-pressed","false");
    await expect(xy).toHaveValue(sketch);
    assert.equal(commits,0);
    await section.getByLabel(/Tọa độ LineString/).fill("106,16");
    await section.getByRole("button",{name:"Xem trước thao tác hình học"}).click();
    await expect(section.getByRole("button",{name:"Xác nhận ghi hình học"})).toHaveCount(0);
    await section.getByLabel(/Tọa độ LineString/).fill("106,16 106.01,16.01");
    await section.getByRole("button",{name:"Xem trước thao tác hình học"}).click();
    await section.getByRole("button",{name:"Xác nhận ghi hình học"}).click();
    await expect.poll(()=>commits).toBe(1);
    await section.getByRole("button",{name:"Xem trước thao tác hình học"}).click();
    await section.getByRole("button",{name:"Xác nhận ghi hình học"}).click();
    await expect(section.getByRole("status")).toContainText("đối soát");
    assert.equal(commits,1);
    await section.getByRole("button",{name:"Đối soát changeset nguồn"}).click();
    await expect(section.getByRole("status")).toContainText("0");
    assert.equal(lockRequests,0);
    await toolbar.getByRole("button",{name:"Tách đối tượng",exact:true}).click();
    await expect(draw).toHaveAttribute("aria-pressed","true");
    await page.mouse.click(x,y);await page.mouse.click(x+25,y+55);
    assert.equal((await section.getByLabel(/Tọa độ đường cắt/).inputValue()).trim().split(/\s+/).length,2);
    await canvas.focus();await page.keyboard.press("Escape");
    await expect(draw).toHaveAttribute("aria-pressed","false");
    await section.getByLabel(/Tọa độ đường cắt/).fill("106,16 106.01,16");
    await section.getByRole("button",{name:"Xem trước thao tác hình học"}).click();
    await expect(section.getByText("2 thao tác chờ ghi",{exact:true})).toBeVisible();
    await toolbar.getByRole("button",{name:"Xoay đối tượng",exact:true}).click();
    await section.getByLabel(/Góc xoay/).fill("45");
    await section.getByRole("button",{name:"Xem trước thao tác hình học"}).click();
    await expect(section.getByText("1 thao tác chờ ghi",{exact:true})).toBeVisible();
    assert.equal(commits,1);
    await section.locator(":scope > summary").click();
    const relation=page.locator("details").filter({has:page.locator(":scope > summary",{hasText:"Tra cứu và kiểm tra quan hệ thuộc tính"})});
    await relation.locator(":scope > summary").click();
    await relation.getByRole("combobox",{name:/^Trường liên kết/}).selectOption("amount");
    await relation.getByRole("combobox",{name:/^Lớp liên kết/}).selectOption("roads");
    await relation.getByRole("combobox",{name:/^Trường khóa đích/}).selectOption("amount");
    await relation.getByRole("button",{name:"Tra FID liên kết"}).click();
    await expect(relation.getByRole("button",{name:"Roads · C"})).toBeVisible();
    await relation.getByText("Ràng buộc ghi cấp dự án",{exact:true}).click();
    await relation.getByRole("button",{name:"Đọc lại ràng buộc và quyền quản lý"}).click();
    await expect(relation.getByRole("button",{name:"Đọc lại ràng buộc và quyền quản lý"})).toBeEnabled();
    await expect(relation.getByRole("button",{name:"Tạo ràng buộc cho hai trường đã chọn"})).toHaveCount(0);
    await relation.locator(":scope > summary").click();
  }finally{await page.unroute(matcher,handler);}
}
