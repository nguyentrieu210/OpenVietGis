import {expect, request, test, type BrowserContext, type Page} from "@playwright/test";
import {randomUUID} from "node:crypto";
import {mkdtemp, rm} from "node:fs/promises";
import {tmpdir} from "node:os";
import {join} from "node:path";
import type {OfflinePackage, SpatialLayer} from "../../packages/client-sdk/src";
import {
  authenticate,cookies,current,edit,issue,mutate,offlineMap,openOffline,
  persisted,projectApi,rankInput,read,readFixture,statusInput,stored
} from "./fixture";

type Receipt={
  id:string;package_id:string;operation_id:string;status:string;
  applied_changeset_ids:string[];conflicts:unknown[];
  operation_receipts:{client_operation_id:string;local_feature_id:string;core_feature_id:string|null;status:string;changeset_id:string|null}[];
};

test("two real actors: durable offline form, exact retry, conflict, revocation and tenant isolation",async({playwright},testInfo)=>{
  const fixture=readFixture(),api=projectApi(fixture),suffix=randomUUID().slice(0,8);
  const profiles=await mkdtemp(join(tmpdir(),"ovg-real-offline-"));
  const launch=(profile:string,offline=false)=>playwright.chromium.launchPersistentContext(join(profiles,profile),{
    baseURL:fixture.web_base_url,viewport:{width:1280,height:900},offline,serviceWorkers:"allow",headless:true,
    ...(process.env.OPENVIETGIS_CHROMIUM_EXECUTABLE?{executablePath:process.env.OPENVIETGIS_CHROMIUM_EXECUTABLE}:{})
  });
  let a:BrowserContext|undefined,b:BrowserContext|undefined;
  let pageA:Page,pageB:Page,layer:SpatialLayer,initial:OfflinePackage,observer:OfflinePackage;
  let applied:Receipt|undefined,submitted:unknown,firstRevision="";
  let permissionRollback:{membership:string;viewerId?:string}|undefined;
  const evidence:Record<string,unknown>={runtime:"Chromium + Axum + PostGIS",identity:"two distinct seeded users, normal session and CSRF middleware"};
  try {
    a=await launch("actor-a");b=await launch("actor-b");
    await authenticate(a,fixture,fixture.actors[0]);
    await authenticate(b,fixture,fixture.actors[1]);
    pageA=a.pages()[0]??await a.newPage();
    pageB=b.pages()[0]??await b.newPage();
    await openOffline(pageA,fixture);
    await openOffline(pageB,fixture);
    await test.step("Create a typed WGS84 layer through the real edit APIs",async()=>{
      const created=await mutate<{layer_id:string;source_id:string}>(a!.request,api+"/layers/manual",{
        operation_id:randomUUID(),name:"Real offline "+suffix,geometry_family:"Point",
        fields:[{field_id:"status",name:"Status",type:"text",nullable:false},{field_id:"rank",name:"Rank",type:"integer",nullable:false}]
      });
      expect(created.status).toBe(201);
      layer=await read<SpatialLayer>(a!.request,api+"/layers/"+created.body!.layer_id);
      const seeded=await mutate(a!.request,api+"/sources/"+created.body!.source_id+"/changesets",{
        operation_id:randomUUID(),base_content_revision:layer.source.content_revision,base_schema_revision:layer.source.schema_revision,
        summary:"Isolated two-actor offline acceptance",
        operations:[
          {op_type:"create",feature_id:"point_a",geometry:{type:"Point",coordinates:[106.65,10.75]},properties:{status:"Original A",rank:3}},
          {op_type:"create",feature_id:"point_b",geometry:{type:"Point",coordinates:[106.67,10.77]},properties:{status:"Original B",rank:4}}
        ]
      });
      expect(seeded.status).toBe(201);
      layer=(await current(a!.request,fixture,layer.id)).layer;
      expect(layer.source.stored_crs?.code).toBe(4326);
      expect((await current(b!.request,fixture,layer.id)).features).toHaveLength(2);
      await pageA.reload();await pageB.reload();
      initial=await issue(pageA,fixture,layer.id,"A durable "+suffix);
      expect(initial.feature_count).toBe(2);
      const download=await a!.request.get(api+"/field/packages/"+initial.id+"/download");
      expect(download.status()).toBe(200);
      expect((await download.body()).subarray(0,16).toString()).toBe("SQLite format 3\x00");
      evidence.layer_id=layer.id;evidence.source_id=layer.source.id;evidence.initial_package_id=initial.id;
    });

    await test.step("Persist raw partial input and viewport across a full offline browser restart",async()=>{
      await a!.setOffline(true);
      await expect(pageA.getByTestId("offline-connectivity")).toHaveText("Mất kết nối");
      await expect(offlineMap(pageA)).toBeVisible();
      await pageA.getByLabel("Chọn đối tượng").selectOption("point_a");
      await statusInput(pageA).fill("Unfinished after saved checkpoint");
      await rankInput(pageA).fill("-");
      await persisted(pageA);
      await expect(rankInput(pageA)).toBeFocused();
      const originalView=await offlineMap(pageA).getAttribute("viewBox");
      await pageA.getByRole("button",{name:"Dịch sang phải",exact:true}).click();
      await pageA.getByRole("button",{name:"Phóng to +",exact:true}).click();
      await persisted(pageA);
      const view=await offlineMap(pageA).getAttribute("viewBox");
      expect(view).not.toBe(originalView);
      expect((await stored(pageA,initial.id)).workingForms?.[0].values.rank).toBe("-");
      await a!.close();a=await launch("actor-a",true);
      pageA=a.pages()[0]??await a.newPage();
      await openOffline(pageA,fixture,initial.id);
      await expect(offlineMap(pageA)).toBeVisible();
      await expect(pageA.getByLabel("Chọn đối tượng")).toHaveValue("point_a");
      await expect(statusInput(pageA)).toHaveValue("Unfinished after saved checkpoint");
      await expect(rankInput(pageA)).toHaveValue("-");
      await expect(offlineMap(pageA)).toHaveAttribute("viewBox",view!);
      await testInfo.attach("offline-reopened-form",{body:await pageA.screenshot(),contentType:"image/png"});
      await rankInput(pageA).fill("7");
      await statusInput(pageA).fill("Offline actor A");
      await pageA.getByRole("button",{name:"Lưu bản nháp ngoại tuyến",exact:true}).click();
      await expect(pageA.getByRole("heading",{name:"Hàng đợi bản nháp · 1",exact:true})).toBeVisible();
      await pageA.getByRole("button",{name:"Điểm mới",exact:true}).click();
      await pageA.getByLabel("Tọa độ X",{exact:true}).fill("106.66");
      await pageA.getByLabel("Tọa độ Y",{exact:true}).fill("10.76");
      await statusInput(pageA).fill("Captured actor A");await rankInput(pageA).fill("9");
      await pageA.getByRole("button",{name:"Xác nhận tọa độ và lưu bản nháp",exact:true}).click();
      await expect(pageA.getByRole("heading",{name:"Hàng đợi bản nháp · 2",exact:true})).toBeVisible();
      await expect(pageA.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true})).toBeDisabled();
      expect((await current(b!.request,fixture,layer.id)).features).toHaveLength(2);
      evidence.cold_offline_resume={feature_id:"point_a",raw_integer:"-",view_box:view};
    });

    await test.step("Discard only the ACK after a real commit, then replay the same batch after reopening",async()=>{
      await a!.setOffline(false);await expect(offlineMap(pageA)).toBeVisible();
      const syncPath=api+"/field/packages/"+initial.id+"/sync";
      await a!.route("**"+syncPath,async route=>{
        submitted=route.request().postDataJSON();
        const committed=await route.fetch();
        expect(committed.status(),"upstream genuine sync response").toBe(201);
        applied=await committed.json() as Receipt;
        // No synthesized receipt or fake successful response. PostGIS has already
        // committed; the transport loses the actual response before the page sees it.
        await route.abort("connectionreset");
      });
      await pageA.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
      await expect.poll(()=>applied?.status).toBe("applied");
      await expect(pageA.getByRole("button",{name:"Thử lại đúng nhóm đã gửi",exact:true})).toBeEnabled();
      await expect(pageA.getByTestId("offline-receipt")).toHaveCount(0);
      const attempted=await stored(pageA,initial.id);
      expect(attempted.batch?.attempted).toBe(true);expect(attempted.batch?.receipt).toBeUndefined();
      const observed=await current(b!.request,fixture,layer.id);
      expect(observed.features).toHaveLength(3);
      expect(observed.features.find(f=>f.feature_id==="point_a")?.attributes).toEqual({status:"Offline actor A",rank:7});
      const captured=observed.features.find(f=>f.attributes.status==="Captured actor A")!;
      expect(captured.geometry).toMatchObject({type:"Point",coordinates:[106.66,10.76]});
      const captureReceipt=applied!.operation_receipts.find(r=>r.core_feature_id===captured.feature_id)!;
      expect(captureReceipt.core_feature_id).toMatch(/^field-core-/);
      expect(captureReceipt.local_feature_id).not.toBe(captureReceipt.core_feature_id);
      expect(applied!.operation_receipts).toHaveLength(2);
      firstRevision=observed.layer.source.content_revision;
      await a!.setOffline(true);await expect(offlineMap(pageA)).toBeVisible();
      await a!.close();a=await launch("actor-a",true);
      pageA=a.pages()[0]??await a.newPage();
      await openOffline(pageA,fixture,initial.id);
      await expect(offlineMap(pageA)).toBeVisible();
      await expect(pageA.getByRole("button",{name:"Thử lại đúng nhóm đã gửi",exact:true})).toBeDisabled();
      expect((await stored(pageA,initial.id)).batch).toEqual(attempted.batch);
      await a!.setOffline(false);await expect(offlineMap(pageA)).toBeVisible();
      const replay=pageA.waitForRequest(r=>new URL(r.url()).pathname===syncPath&&r.method()==="POST");
      await pageA.getByRole("button",{name:"Thử lại đúng nhóm đã gửi",exact:true}).click();
      expect((await replay).postDataJSON()).toEqual(submitted);
      await expect(pageA.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
      expect((await stored(pageA,initial.id)).batch?.receipt).toEqual(applied);
      const afterReplay=await current(b!.request,fixture,layer.id);
      expect(afterReplay.layer.source.content_revision).toBe(firstRevision);
      expect(afterReplay.features).toHaveLength(3);
      observer=await issue(pageB,fixture,layer.id,"B observing "+suffix);
      expect(observer.feature_count).toBe(3);
      await pageB.getByLabel("Chọn đối tượng").selectOption("point_a");
      await expect(statusInput(pageB)).toHaveValue("Offline actor A");
      await expect(rankInput(pageB)).toHaveValue("7");
      evidence.lost_ack={receipt:applied,identical_replay:true,feature_count:3,content_revision:firstRevision};
    });

    await test.step("Independent actor edit produces a retained conflict; a fresh package allows explicit recovery",async()=>{
      const stale=await issue(pageA,fixture,layer.id,"A concurrent "+suffix);
      await a!.setOffline(true);await expect(offlineMap(pageA)).toBeVisible();
      await edit(pageA,"Stale actor A",11);
      await edit(pageB,"Concurrent actor B",13);
      await pageB.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
      await expect(pageB.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
      const concurrent=await current(b!.request,fixture,layer.id);
      await a!.setOffline(false);await expect(offlineMap(pageA)).toBeVisible();
      await pageA.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
      await expect(pageA.getByTestId("offline-receipt")).toContainText("Nhóm không được xuất bản");
      await expect(statusInput(pageA)).toHaveValue("Stale actor A");await expect(statusInput(pageA)).toBeDisabled();
      const storedConflict=await stored(pageA,stale.id);
      expect(storedConflict.batch?.receipt?.status).toBe("conflict");
      expect(storedConflict.drafts[0].properties).toEqual({status:"Stale actor A",rank:11});
      await pageA.getByRole("button",{name:"Đối chiếu dữ liệu hiện tại",exact:true}).click();
      await expect(pageA.getByTestId("offline-receipt")).toContainText("Concurrent actor B");
      expect((await current(b!.request,fixture,layer.id)).layer.source.content_revision).toBe(concurrent.layer.source.content_revision);
      await testInfo.attach("two-actor-conflict",{body:await pageA.screenshot(),contentType:"image/png"});
      const fresh=await issue(pageA,fixture,layer.id,"A explicit recovery "+suffix);
      await pageA.getByLabel("Chọn đối tượng").selectOption("point_a");
      await expect(statusInput(pageA)).toHaveValue("Concurrent actor B");
      await expect(rankInput(pageA)).toHaveValue("13");
      await edit(pageA,"Explicit recovery actor A",17);
      await pageA.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
      await expect(pageA.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
      const recovered=await current(b!.request,fixture,layer.id);
      expect(recovered.features).toHaveLength(3);
      expect(recovered.features.find(f=>f.feature_id==="point_a")?.attributes).toEqual({status:"Explicit recovery actor A",rank:17});
      expect((await stored(pageA,stale.id)).batch?.receipt).toEqual(storedConflict.batch?.receipt);
      evidence.conflict={package_id:stale.id,receipt:storedConflict.batch?.receipt,unpublished_revision:concurrent.layer.source.content_revision,recovered_package_id:fresh.id};
    });

    await test.step("Other actors and another tenant cannot download the private package",async()=>{
      const revision=(await current(a!.request,fixture,layer.id)).layer.source.content_revision;
      const owned=await read<{items:OfflinePackage[]}>(b!.request,api+"/field/packages");
      expect(owned.items.some(p=>p.id===initial.id)).toBe(false);
      for(const suffix of ["/download","/snapshot"]){
        expect([403,404]).toContain((await b!.request.get(api+"/field/packages/"+initial.id+suffix)).status());
      }
      expect([403,404]).toContain((await mutate(b!.request,api+"/field/packages/"+initial.id+"/sync",submitted)).status);
      const external=await request.newContext({baseURL:fixture.web_base_url,storageState:{cookies:cookies(fixture,fixture.outsider),origins:[]}});
      try{
        expect(await read(external,"/api/v1/me")).toMatchObject({id:fixture.outsider.id,status:"active"});
        for(const path of ["/layers/"+layer.id,"/field/packages","/field/packages/"+initial.id+"/download","/field/packages/"+initial.id+"/snapshot"]){
          expect([403,404]).toContain((await external.get(api+path)).status());
        }
        expect([403,404]).toContain((await mutate(external,api+"/field/packages/"+initial.id+"/sync",submitted)).status);
      }finally{await external.dispose();}
      expect((await current(a!.request,fixture,layer.id)).layer.source.content_revision).toBe(revision);
      evidence.scope_isolation={other_actor_download_and_replay_denied:true,other_tenant_reads_and_replay_denied:true};
    });

    await test.step("Server revocation while offline locks the package and preserves its draft",async()=>{
      const revoked=await issue(pageA,fixture,layer.id,"A revoked "+suffix);
      await a!.setOffline(true);await expect(offlineMap(pageA)).toBeVisible();
      await edit(pageA,"Retained after package revocation",19);
      expect((await mutate(b!.request,api+"/field/packages/"+revoked.id+"/revoke")).status).toBe(200);
      await a!.setOffline(false);
      const local=pageA.getByRole("listitem").filter({hasText:revoked.name});
      await expect(local).toContainText("Bị khóa");
      await expect(local.getByRole("button",{name:"Mở gói",exact:true})).toBeDisabled();
      expect((await a!.request.get(api+"/field/packages/"+revoked.id+"/snapshot")).status()).toBe(403);
      await a!.setOffline(true);await pageA.reload();
      await expect(local).toContainText("Bị khóa");
      await expect(local.getByRole("button",{name:"Mở gói",exact:true})).toBeDisabled();
      const retained=await stored(pageA,revoked.id);
      expect(retained.locked).toBe(true);
      expect(retained.drafts[0].properties.status).toBe("Retained after package revocation");
      await a!.setOffline(false);await expect(pageA.getByLabel("Tên gói",{exact:true})).toBeVisible();
      evidence.revocation={package_id:revoked.id,retained_draft:true,locked_after_offline_reload:true};
    });

    await test.step("Editor downgrade keeps ordinary reads but rejects offline access, including after reauthorization",async()=>{
      const grantId=fixture.actors[1].grant_id;
      if(!grantId)throw Error("Synthetic editor must have a project grant for permission acceptance.");
      const grantsPath="/api/v1/organizations/"+fixture.organization_id+"/grants";
      const grants=await read<{id:string;subject_id:string;project_id:string|null;scope_kind:string;role:string;revoked_at:string|null}[]>(a!.request,grantsPath);
      const membership=grants.find(g=>g.id===grantId)?.subject_id;
      expect(membership,"seeded membership grant exists").toBeTruthy();
      const activeGrant=grants.find(g=>g.subject_id===membership && g.project_id===fixture.project_id && g.scope_kind==="project" && g.role==="editor" && !g.revoked_at);
      expect(activeGrant,"current editor grant exists, including on a repeated run").toBeTruthy();
      const pack=await issue(pageB,fixture,layer.id,"B permission "+suffix);
      await b!.setOffline(true);await expect(offlineMap(pageB)).toBeVisible();
      await edit(pageB,"Retained after permission removal",23);
      const baseline=await current(a!.request,fixture,layer.id);
      expect((await mutate(a!.request,grantsPath+"/"+activeGrant!.id+"/revoke")).status).toBe(204);
      permissionRollback={membership:membership!};
      const viewer=await mutate<{id:string}>(a!.request,grantsPath,{
        subject_kind:"membership",subject_id:membership,scope_kind:"project",project_id:fixture.project_id,role:"viewer"
      });
      expect(viewer.status).toBe(201);
      permissionRollback.viewerId=viewer.body!.id;
      await b!.setOffline(false);
      await expect(offlineMap(pageB)).toHaveCount(0);
      await expect.poll(()=>pageB.evaluate(()=>localStorage.getItem("ovg-offline-actor-v1"))).toBeNull();
      await expect.poll(async()=>(await stored(pageB,pack.id)).locked).toBe(true);
      expect((await b!.request.get(api+"/layers/"+layer.id)).status()).toBe(200);
      for(const path of ["/field/packages","/field/packages/"+pack.id+"/download","/field/packages/"+pack.id+"/snapshot"])
        expect((await b!.request.get(api+path)).status()).toBe(403);
      const denied=await mutate(b!.request,api+"/field/packages/"+pack.id+"/sync",{
        operation_id:randomUUID(),operations:[{op_type:"update",feature_id:"point_a",properties:{status:"Forbidden edit",rank:99}}]
      });
      expect(denied.status).toBe(403);
      await b!.setOffline(true);await pageB.reload();await expect(offlineMap(pageB)).toHaveCount(0);
      expect((await stored(pageB,pack.id)).drafts[0].properties.status).toBe("Retained after permission removal");
      expect((await mutate(a!.request,grantsPath+"/"+viewer.body!.id+"/revoke")).status).toBe(204);
      expect((await mutate(a!.request,grantsPath,{
        subject_kind:"membership",subject_id:membership,scope_kind:"project",project_id:fixture.project_id,role:"editor"
      })).status).toBe(201);
      permissionRollback=undefined;
      await b!.setOffline(false);await pageB.reload();
      const locked=pageB.getByRole("listitem").filter({hasText:pack.name});
      await expect(locked).toContainText("Bị khóa");
      await pageB.getByRole("button",{name:"Mở khóa ngoại tuyến cho tài khoản này",exact:true}).click();
      await expect(pageB.getByText("Thiết bị đã mở khóa ngoại tuyến.",{exact:true})).toBeVisible();
      await b!.setOffline(true);await pageB.reload();
      await expect(locked.getByRole("button",{name:"Mở gói",exact:true})).toBeDisabled();
      await expect(offlineMap(pageB)).toHaveCount(0);
      expect((await current(a!.request,fixture,layer.id)).layer.source.content_revision).toBe(baseline.layer.source.content_revision);
      evidence.permission_downgrade={package_id:pack.id,read_allowed:true,write_and_package_denied:true,local_lock_survives_reauthorization:true};
      evidence.final_features=baseline.features;
      evidence.final_content_revision=baseline.layer.source.content_revision;
    });
    await testInfo.attach("real-server-evidence",{body:Buffer.from(JSON.stringify(evidence,null,2)),contentType:"application/json"});
  }catch(error){
    for(const [name,context] of [["actor-a",a],["actor-b",b]] as const){
      try{
        const page=context?.pages()[0];
        if(page&&!page.isClosed()){
          await testInfo.attach(name+"-failure-ui",{body:await page.screenshot(),contentType:"image/png"});
          await testInfo.attach(name+"-failure-aria",{body:Buffer.from(await page.locator("body").ariaSnapshot()),contentType:"text/plain"});
        }
      }catch{/* Keep the original failure when the browser itself has stopped. */}
    }
    throw error;
  }finally{
    if(permissionRollback && a){
      const path="/api/v1/organizations/"+fixture.organization_id+"/grants";
      try{
        if(permissionRollback.viewerId)await mutate(a.request,path+"/"+permissionRollback.viewerId+"/revoke");
        await mutate(a.request,path,{subject_kind:"membership",subject_id:permissionRollback.membership,scope_kind:"project",project_id:fixture.project_id,role:"editor"});
      }catch{/* The isolated fixture may be unavailable after an infrastructure failure. */}
    }
    await a?.close();await b?.close();
    // Synthetic auth cookies and local GIS records are removed, never included in evidence.
    await rm(profiles,{recursive:true,force:true});
  }
});
