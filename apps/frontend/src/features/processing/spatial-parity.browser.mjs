import assert from "node:assert/strict";
import {createHash} from "node:crypto";
import {expect} from "@playwright/test";
import {exerciseEtlReview} from "../platform/etl-parity.browser.mjs";
import {exerciseLayoutTemplates} from "../gis/layout-templates.browser.mjs";

/** Run inside the existing project browser fixture with its authenticated actor. */
export async function exerciseSpatialParity(page,projectPath){
  const org=projectPath.split("/organizations/")[1].split("/")[0],project=projectPath.split("/projects/")[1].split("/")[0];
  const raster={id:"00000000-0000-4000-8000-000000000010",name:"DEM test",method:"elevation",
    width:1,height:1,bands:1,epsg:4326,bounds:[105,15,107,17],maxzoom:15,tile_count:1,byte_size:123,
    legend:[5,5],stats:{valid:1,nodata:0,min:5,max:5,mean:5,std:0}};
  const rasterRoute="**"+projectPath+"/raster/layers**",projectionRoute="**"+projectPath+"/spatial/vn2000-projections";
  const georefRoute="**"+projectPath+"/raster/georeference";
  const jobsRoute="**"+projectPath+"/processing/jobs",printRoute="**"+projectPath+"/cartography/**";
  let createdLayout;
  await page.route(jobsRoute,route=>route.fulfill({json:{items:[{id:"job-verified",operation_id:"job-op",organization_id:org,project_id:project,
    output_name:"Roads verified output",status:"succeeded",algorithm_id:"clip",attempt_count:1,output_crs:4326,
    output_layer_id:"roads",output_source_id:"source",output_content_revision:"c1",feature_count:3}]}}));
  await page.route(printRoute,route=>{
    if(route.request().method()==="POST"){
      assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
      createdLayout=route.request().postDataJSON();return route.fulfill({json:{id:"local-print",...createdLayout}});
    }
    return route.fulfill({json:{items:createdLayout && new URL(route.request().url()).pathname.endsWith("/layouts")?[{id:"local-print",...createdLayout}]:[]}});
  });
  const dxfRoute="**"+projectPath+"/integration-hub/adapters/autocad**";
  const dxf="0\r\nSECTION\r\n2\r\nENTITIES\r\n0\r\nPOINT\r\n10\r\n500000\r\n20\r\n1769123\r\n0\r\nENDSEC\r\n0\r\nEOF\r\n";
  const hash=createHash("sha256").update(dxf).digest("hex");
  let permit=false,dxfs=0;
  await page.route(dxfRoute,route=>{
    if(new URL(route.request().url()).pathname.endsWith("/export")){
      dxfs++;return route.fulfill({body:dxf,headers:{"content-type":"application/dxf","content-disposition":"attachment; filename=roads.dxf",
        "x-content-sha256":hash,"x-openvietgis-crs":"EPSG:32648","x-openvietgis-content-revision":"c1","x-openvietgis-schema-revision":"s1",
        "x-openvietgis-feature-count":"1","x-openvietgis-attribute-loss":"true"}});
    }
    return route.fulfill({json:{schema_version:1,organization_id:org,project_id:project,default_write_policy:"deny",scoped_access:false,
      adapter:{key:"autocad",actions:[{action:"data.export",allowed:permit,executable_in_hub:true}]},execution_status:"read_only_profile_ready",
      layers:[{layer_id:"roads",source_id:"source",layer_revision:1,content_revision:"c1",schema_revision:"s1",crs_explicit:true,stored_crs_code:4326,
        validation_state:"ready",export_permitted:permit}]}});
  });
  const tiff=Buffer.from("SUkqAAgAAAAJAAABAwABAAAAAgAAAAEBAwABAAAAAgAAAAIBAwABAAAACAAAAAMBAwABAAAAAQAAAAYBAwABAAAAAQAAABEBAwABAAAAegAAABUBAwABAAAAAQAAABYBAwABAAAAAgAAABcBAwABAAAABAAAAAAAAAAEBAQE","base64");
  const png=await page.evaluate(()=>{const canvas=document.createElement("canvas");canvas.width=canvas.height=2;return canvas.toDataURL().split(",")[1];});
  await page.route(georefRoute,route=>{
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    return route.fulfill({json:{mode:"inspect",persisted:false,width:2,height:2,bands:1,source_sha256:createHash("sha256").update(tiff).digest("hex"),png}});
  });
  let tileCount=0,projectionRequest;
  await page.route(rasterRoute,route=>{
    const path=new URL(route.request().url()).pathname;
    if(path===projectPath+"/raster/layers")return route.fulfill({json:{items:[raster]}});
    if(path.startsWith(projectPath+"/raster/layers/"+raster.id+"/tiles/")){
      tileCount++;
      return route.fulfill({contentType:"image/png",body:Buffer.from(png,"base64")});
    }
    return route.fulfill({status:404});
  });
  await page.route(projectionRoute,route=>{
    if(route.request().method()==="GET")return route.fulfill({json:{organization_id:org,project_id:project,geographic_code:4756,
      scope:"mathematical_same_datum_projection_only",zones:[{code:9212,central_meridian:106,scale_factor:.9999,bounds:[105,15,107,17]}]}});
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    projectionRequest=route.request().postDataJSON();
    return route.fulfill({json:{organization_id:org,project_id:project,source_epsg:4756,target_epsg:9212,
      scope:"mathematical_same_datum_projection_only",coordinates:[{x:500000,y:1769123}]}});
  });
  async function open(label) {
    await page.locator("#desk-trigger-processing").click();
    await page.locator("#desk-menu-processing").getByRole("button",{name:label,exact:true}).click();
  }
  try {
    await open("Raster và địa hình");
    await page.getByRole("button",{name:"Hiện raster trên bản đồ"}).click();
    await expect.poll(()=>tileCount).toBeGreaterThan(0);
    await page.getByRole("button",{name:"Ẩn raster trên bản đồ"}).click();
    const rasterPanel=page.locator(".ovg-raster-panel");
    await rasterPanel.getByRole("combobox").first().selectOption("georeference");
    await rasterPanel.getByLabel("Ảnh TIFF",{exact:true}).setInputFiles({name:"local.tif",mimeType:"image/tiff",buffer:tiff});
    await rasterPanel.getByRole("button",{name:"Đọc ảnh và kích thước"}).click();
    await rasterPanel.getByRole("button",{name:/Lấy tọa độ tâm bản đồ/}).click();
    await expect(rasterPanel.getByLabel("GCP 1 x",{exact:true})).not.toHaveValue("");
    await page.getByRole("button",{name:"Đóng Raster và địa hình",exact:true}).click();

    await open("Sổ tính trắc địa");
    await page.getByText(/Chuyển tọa độ trong cùng datum VN-2000/).click();
    await page.getByPlaceholder("106.70 11.50").fill("106 16");
    const convert=page.getByRole("button",{name:"Chuyển tọa độ",exact:true});
    await expect(convert).toBeDisabled();
    await page.getByRole("checkbox",{name:/Xác nhận toàn bộ tọa độ/}).check();
    await convert.click();
    await expect(page.getByLabel("Kết quả chuyển tọa độ")).toHaveValue(/500000/);
    assert.deepEqual(projectionRequest,{source_epsg:4756,target_epsg:9212,acknowledge_native_datum:true,coordinates:[{x:106,y:16}]});
    await page.getByRole("button",{name:"Đóng Sổ tính trắc địa",exact:true}).click();
    await open("Nhập / xuất dữ liệu");
    await page.getByRole("button",{name:"Xuất lớp",exact:true}).click();
    await page.getByText("Bản vẽ AutoCAD DXF 2D",{exact:true}).click();
    const exportDxf=page.getByRole("button",{name:"Kiểm tra và tải DXF"});
    await expect(exportDxf).toBeDisabled();
    await page.getByRole("checkbox",{name:/Tôi chấp nhận xuất hình học/}).check();
    await exportDxf.click();
    await expect(page.getByText("Lớp chưa đủ quyền hoặc revision để xuất DXF.")).toBeVisible();
    assert.equal(dxfs,0);
    permit=true;
    const download=page.waitForEvent("download");await exportDxf.click();
    assert.equal((await download).suggestedFilename(),"roads.dxf");assert.equal(dxfs,1);
    await expect(page.getByText(new RegExp(hash))).toBeVisible();
    await page.getByRole("button",{name:"Đóng Nhập / xuất dữ liệu",exact:true}).click();
    await open("Lịch sử xử lý");
    await page.getByText("Roads verified output",{exact:true}).click();
    await page.getByRole("button",{name:"Xem lớp kết quả",exact:true}).click();
    await expect(page.getByRole("cell",{name:"A",exact:true})).toBeVisible();
    await page.getByRole("button",{name:"Đóng Lịch sử xử lý",exact:true}).click();

    await page.locator("#desk-trigger-view").click();
    await page.getByRole("button",{name:"In & xuất bản",exact:true}).click();
    const mapTab=page.locator(".dv-tab").filter({has:page.locator(".ovg-workbench-tab-title").filter({hasText:/^Bản đồ$/})});
    await expect(mapTab).toBeVisible();
    await page.getByLabel("Tên bản in",{exact:true}).fill("Fixture print");
    await page.getByRole("checkbox",{name:"Mũi tên Bắc",exact:true}).uncheck();
    await page.getByRole("button",{name:/Tạo mẫu · [1-9]/}).click();
    await expect.poll(()=>createdLayout?.show_north_arrow).toBe(false);
    assert.equal(createdLayout.show_legend,true);assert.equal(createdLayout.show_scale_bar,true);
    await exerciseLayoutTemplates(page,projectPath);
    await page.getByRole("button",{name:"Đóng Bố cục in",exact:true}).click();
    await expect(mapTab).toBeHidden();

    await open("Không gian 3D");
    await page.getByRole("button",{name:"Hiển thị bằng Cesium",exact:true}).click();
    const viewer=page.locator(".ovg-processing-renderer canvas");
    await expect(viewer.first()).toBeVisible({timeout:35000});
    await page.getByRole("button",{name:"Đến tâm bản đồ 2D trong cảnh",exact:true}).click();
    await page.getByRole("button",{name:"Đóng khung 3D",exact:true}).click();
    await expect(viewer).toHaveCount(0);
    await page.getByRole("button",{name:"Đóng Cảnh 3D",exact:true}).click();
    await exerciseEtlReview(page,projectPath);
  } finally {
    await page.unroute(rasterRoute);await page.unroute(projectionRoute);await page.unroute(georefRoute);await page.unroute(dxfRoute);
    await page.unroute(jobsRoute);await page.unroute(printRoute);
  }
}
