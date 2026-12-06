import {expect,request,test,type BrowserContext} from "@playwright/test";
import {randomUUID} from "node:crypto";
import {mkdtemp,rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import type {SpatialLayer} from "../../packages/client-sdk/src";
import {authenticate,cookies,current,issue,mutate,offlineMap,offlinePath,openOffline,projectApi,rankInput,read,readFixture,statusInput,stored} from "./fixture";

test("real Web attribute editor hands unfinished values, selection and actual viewport to durable Offline",async({playwright},testInfo)=>{
  const f=readFixture(),api=projectApi(f),profile=await mkdtemp(join(tmpdir(),"ovg-real-handoff-"));
  const launch=(offline=false)=>playwright.chromium.launchPersistentContext(profile,{
    baseURL:f.web_base_url,viewport:{width:1280,height:900},offline,headless:true,serviceWorkers:"allow",
    ...(process.env.OPENVIETGIS_CHROMIUM_EXECUTABLE?{executablePath:process.env.OPENVIETGIS_CHROMIUM_EXECUTABLE}:{})
  });
  let context:BrowserContext|undefined;
  try{
    context=await launch();await authenticate(context,f,f.actors[0]);
    await context.addInitScript(()=>{
      localStorage.setItem("ovg:chat-open","0");localStorage.setItem("ovg:chat-rail-min","1");
    });
    let page=context.pages()[0]??await context.newPage();
    await openOffline(page,f);
    const created=await mutate<{layer_id:string;source_id:string}>(context.request,api+"/layers/manual",{
      operation_id:randomUUID(),name:"Handoff "+randomUUID().slice(0,8),geometry_family:"Point",
      fields:[{field_id:"status",name:"Status",type:"text",nullable:false},{field_id:"rank",name:"Rank",type:"integer",nullable:false}]
    });
    expect(created.status).toBe(201);
    const layer=await read<SpatialLayer>(context.request,api+"/layers/"+created.body!.layer_id);
    expect((await mutate(context.request,api+"/sources/"+created.body!.source_id+"/changesets",{
      operation_id:randomUUID(),base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,
      summary:"Isolated real Web to Offline handoff",
      operations:[{op_type:"create",feature_id:"point_a",geometry:{type:"Point",coordinates:[106.65,10.75]},properties:{status:"Before Web handoff",rank:3}}]
    })).status).toBe(201);
    const baseline=await current(context.request,f,layer.id);
    const configuration=await read<{configuration_revision:number}>(context.request,api+"/map");
    expect((await mutate(context.request,api+"/map",{
      operation_id:randomUUID(),expected_revision:configuration.configuration_revision,
      layers:[{layer_id:layer.id,visible:true,style:{color:"#166534",opacity:1,width:2,radius:6}}],
      basemap:"grid",default_viewpoint:{mode:"set",value:{longitude:106.65,latitude:10.75,zoom:12,bearing:0,pitch:0,crs:4326}}
    },"PUT")).status).toBe(200);
    await page.reload();
    const pack=await issue(page,f,layer.id,"Web handoff "+randomUUID().slice(0,8));
    const packageView=await offlineMap(page).getAttribute("viewBox");

    await page.getByLabel("Chế độ dự án: Offline",{exact:true}).click();
    await page.getByRole("link",{name:"Mở dự án online",exact:true}).click();
    await expect(page.getByTestId("map-engine-ready")).toHaveAttribute("data-ready","true",{timeout:30_000});
    await expect(page.locator(".qgis-map-region .maplibregl-canvas").first()).toBeVisible();
    const layerRow=page.locator('[data-layer-id="'+layer.id+'"] .qgis-layer-name');
    await expect(layerRow).toBeVisible();await layerRow.click();
    await page.keyboard.press("Control+k");
    const command=page.getByRole("textbox",{name:"Dòng lệnh GIS",exact:true});
    await command.fill("ATTR");await command.press("Enter");
    const table=page.locator("section.qgis-table");
    await table.getByLabel("Lớp của bảng thuộc tính",{exact:true}).selectOption(layer.id);
    const row=table.locator("tbody tr").filter({has:page.getByRole("cell",{name:"point_a",exact:true})});
    await expect(row).toHaveCount(1);await row.press("Enter");
    const edit=table.getByRole("button",{name:"Sửa thuộc tính",exact:true});
    await expect(edit).toBeEnabled();

    // These are the same visible coordinate/zoom controls available to the user.
    await page.getByTitle("Tọa độ con trỏ · bấm để xem tâm bản đồ",{exact:true}).click();
    const center=page.getByLabel("Tọa độ kinh độ, vĩ độ · Enter để di chuyển tới",{exact:true});
    await center.fill("106.65, 10.75");await center.press("Enter");
    const zoom=page.getByLabel("Phóng đại (%)",{exact:true});
    await zoom.fill("175");await zoom.press("Enter");
    await page.getByTitle("Tâm bản đồ · bấm để xem phạm vi",{exact:true}).click();
    const extent=page.getByLabel("Hai góc Tây Nam : Đông Bắc (không phải bao chiếu)",{exact:true});
    let boundsText="";
    await expect.poll(async()=>{
      const next=await extent.inputValue(),stable=next===boundsText&&next.includes(":");boundsText=next;return stable;
    }).toBe(true);
    await edit.click();
    const editor=page.getByRole("dialog",{name:"Sửa biểu mẫu đối tượng",exact:true});
    await expect(editor).toBeVisible();
    await editor.getByRole("textbox",{name:"Status",exact:true}).fill("Unfinished real Web form");
    await editor.getByRole("textbox",{name:"Rank",exact:true}).fill("-");
    await expect(editor.getByRole("button",{name:"Lưu toàn bộ thuộc tính",exact:true})).toBeDisabled();
    boundsText=await extent.inputValue();
    const [west,south,east,north]=boundsText.split(/[,: ]+/).filter(Boolean).map(Number);
    expect([west,south,east,north].every(Number.isFinite)).toBe(true);
    expect(east).toBeGreaterThan(west);expect(north).toBeGreaterThan(south);
    await testInfo.attach("web-form-before-handoff",{body:await page.screenshot(),contentType:"image/png"});
    await editor.getByRole("button",{name:"Lưu trên thiết bị và mở Offline",exact:true}).click();
    await expect(page).toHaveURL(f.web_base_url+offlinePath(f)+"#package="+pack.id);
    await expect(offlineMap(page)).toBeVisible();
    await expect(page.getByLabel("Chọn đối tượng")).toHaveValue("point_a");
    await expect(statusInput(page)).toHaveValue("Unfinished real Web form");await expect(rankInput(page)).toHaveValue("-");
    const handed=await stored(page,pack.id);
    expect(handed.resume?.featureId).toBe("point_a");
    const bounds=handed.resume!.view!;
    expect(bounds.min_x).toBeCloseTo(west,5);expect(bounds.min_y).toBeCloseTo(south,5);
    expect(bounds.max_x).toBeCloseTo(east,5);expect(bounds.max_y).toBeCloseTo(north,5);
    const handoffView=await offlineMap(page).getAttribute("viewBox");
    expect(handoffView).not.toBe(packageView);
    expect(handed.drafts).toHaveLength(0);
    expect(handed.workingForms?.[0].values).toEqual({status:"Unfinished real Web form",rank:"-"});
    expect((await current(context.request,f,layer.id)).layer.source.content_revision).toBe(baseline.layer.source.content_revision);

    await context.setOffline(true);await expect(offlineMap(page)).toBeVisible();
    await context.close();context=await launch(true);
    page=context.pages()[0]??await context.newPage();
    await openOffline(page,f,pack.id);
    await expect(offlineMap(page)).toBeVisible();
    await expect(page.getByLabel("Chọn đối tượng")).toHaveValue("point_a");
    await expect(statusInput(page)).toHaveValue("Unfinished real Web form");await expect(rankInput(page)).toHaveValue("-");
    await expect(offlineMap(page)).toHaveAttribute("viewBox",handoffView!);
    await rankInput(page).fill("21");
    await page.getByRole("button",{name:"Lưu bản nháp ngoại tuyến",exact:true}).click();
    await expect(page.getByRole("heading",{name:"Hàng đợi bản nháp · 1",exact:true})).toBeVisible();
    await context.setOffline(false);await expect(offlineMap(page)).toBeVisible();
    await page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
    await expect(page.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
    const observer=await request.newContext({baseURL:f.web_base_url,storageState:{
      cookies:cookies(f,f.actors[1]),origins:[]
    }});
    try{
      expect(await read(observer,"/api/v1/me")).toMatchObject({id:f.actors[1].id,status:"active"});
      const final=await current(observer,f,layer.id);
      expect(final.features).toHaveLength(1);
      expect(final.features[0]).toMatchObject({feature_id:"point_a",attributes:{status:"Unfinished real Web form",rank:21},geometry:{type:"Point",coordinates:[106.65,10.75]}});
      await testInfo.attach("web-handoff-evidence",{body:Buffer.from(JSON.stringify({
        layer_id:layer.id,package_id:pack.id,visible_web_extent:{west,south,east,north},offline_view:bounds,
        cold_offline_resume:true,receipt:(await stored(page,pack.id)).batch?.receipt,
        server_revision:final.layer.source.content_revision,server_feature:final.features[0]
      },null,2)),contentType:"application/json"});
    }finally{await observer.dispose();}
  }catch(error){
    try{
      const page=context?.pages()[0];
      if(page&&!page.isClosed()){
        await testInfo.attach("handoff-failure-ui",{body:await page.screenshot(),contentType:"image/png"});
        await testInfo.attach("handoff-failure-aria",{body:Buffer.from(await page.locator("body").ariaSnapshot()),contentType:"text/plain"});
      }
    }catch{/* Preserve the original browser/test failure. */}
    throw error;
  }finally{
    await context?.close();await rm(profile,{recursive:true,force:true});
  }
});
