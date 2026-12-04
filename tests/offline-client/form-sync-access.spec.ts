import {expect,test} from "@playwright/test";
import {configure,createDraft,downloadPackage,marker,offlineEntry,persisted,storedPackage} from "./offline-fixture";

test.beforeEach(async({request})=>{await request.post("/__fixture/reset")});
test.afterEach(async({request})=>{await request.post("/__fixture/reset")});

test("an attempted batch stays identical across a closed offline tab and a lost response retry",async({page,context,request})=>{
  await downloadPackage(page);
  await context.setOffline(true);
  await createDraft(page,"one immutable edit");
  await context.setOffline(false);
  const sync=page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true});
  await expect(sync).toBeEnabled();await sync.click();
  await expect(page.getByRole("alert")).toContainText("503");
  const frozen=await storedPackage(page);
  expect(frozen?.batch?.attempted).toBe(true);
  await context.setOffline(true);
  await page.close();
  const reopened=await context.newPage();reopened.on("dialog",d=>void d.accept());
  await reopened.goto(offlineEntry);
  await expect(reopened.getByLabel("Status (text)")).toHaveValue("one immutable edit");
  await expect(reopened.getByLabel("Status (text)")).toBeDisabled();
  await expect(reopened.getByRole("button",{name:"Thử lại đúng nhóm đã gửi"})).toBeDisabled();
  await context.setOffline(false);
  const retry=reopened.getByRole("button",{name:"Thử lại đúng nhóm đã gửi"});
  await expect(retry).toBeEnabled();await retry.click();
  await expect(reopened.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
  const submissions=await(await request.get("/__fixture/submits")).json();
  expect(submissions).toHaveLength(2);expect(submissions[0]).toEqual(submissions[1]);
  expect(submissions[0].operation_id).toBe(frozen?.batch?.id);
  expect((await storedPackage(reopened))?.drafts).toEqual(frozen?.drafts);
  await reopened.reload();
  await expect(reopened.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
});

for(const status of [409,422]){
  test(`HTTP ${status} without a verified receipt retains the exact batch for retry`,async({page,request})=>{
    await configure(request,{syncMode:String(status)});
    await downloadPackage(page);await createDraft(page);
    await page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
    await expect(page.getByRole("alert")).toContainText(String(status));
    const frozen=await storedPackage(page);
    expect(frozen?.batch?.attempted).toBe(true);expect(frozen?.batch?.receipt).toBeUndefined();
    await configure(request,{syncMode:"applied"});
    await page.getByRole("button",{name:"Thử lại đúng nhóm đã gửi"}).click();
    await expect(page.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
    const submissions=await(await request.get("/__fixture/submits")).json();
    expect(submissions).toHaveLength(2);expect(submissions[0]).toEqual(submissions[1]);
    expect(submissions[1].operation_id).toBe(frozen?.batch?.id);
  });
}

test("verified conflict receipt is retained without publishing or silently replacing local edits",async({page,request})=>{
  await configure(request,{syncMode:"conflict"});
  await downloadPackage(page);await createDraft(page,"local conflict value");
  await page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
  const receipt=page.getByTestId("offline-receipt");
  await expect(receipt).toContainText("Nhóm không được xuất bản");
  await expect(page.getByLabel("Status (text)")).toHaveValue("local conflict value");
  await expect(page.getByLabel("Status (text)")).toBeDisabled();
  await expect(page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true})).toHaveCount(0);
  expect(await(await request.get("/__fixture/published")).json()).toEqual({published:0});
  await page.getByRole("button",{name:"Đối chiếu dữ liệu hiện tại"}).click();
  await expect(receipt).toContainText("baseline");
  const stored=await storedPackage(page);
  expect(stored?.batch?.receipt?.status).toBe("conflict");
  expect(stored?.drafts[0].properties.status).toBe("local conflict value");
  await page.reload();
  await expect(receipt).toContainText("Nhóm không được xuất bản");
});

for(const scenario of [
  {name:"initial session 401 during sync",config:{meStatus:401},locked:false},
  {name:"scoped sync 403",config:{syncMode:"403"},locked:true},
  {name:"scoped sync 404",config:{syncMode:"404"},locked:true},
]){
  test(`${scenario.name} removes offline access while retaining stored drafts`,async({page,context,request})=>{
    await downloadPackage(page);await createDraft(page,"keep denied draft");
    await configure(request,scenario.config);
    await page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true}).click();
    await expect.poll(()=>marker(page)).toBeNull();
    await expect(page.getByTestId("offline-map")).toHaveCount(0);
    const stored=await storedPackage(page);
    expect(stored?.locked).toBe(scenario.locked);
    expect(stored?.drafts[0].properties.status).toBe("keep denied draft");
    await context.setOffline(true);await page.reload();
    await expect(page.getByTestId("offline-map")).toHaveCount(0);
    await expect(page.getByRole("alert")).toContainText("chưa được mở khóa ngoại tuyến");
  });
}

test("package access denial creates a durable scope lock that cannot be undone by another unlock",async({page,context,request})=>{
  await downloadPackage(page);await createDraft(page,"scoped edit");
  await configure(request,{packageStatus:403});
  await page.getByRole("button",{name:"Kiểm tra lại quyền và gói"}).click();
  await expect.poll(()=>marker(page)).toBeNull();
  await expect.poll(async()=>(await storedPackage(page))?.locked).toBe(true);
  await context.setOffline(true);
  // A later identity unlock is not an authorization override for this known denied scope.
  await page.evaluate(()=>localStorage.setItem("ovg-offline-actor-v1","actor1"));
  await page.reload();
  await expect(page.getByRole("button",{name:"Mở gói",exact:true})).toBeDisabled();
  await expect(page.getByTestId("offline-map")).toHaveCount(0);
  expect((await storedPackage(page))?.drafts[0].properties.status).toBe("scoped edit");
});

test("a revoked package locks on reconnect and retains the unpublished local data",async({page,context,request})=>{
  await downloadPackage(page);await context.setOffline(true);
  await createDraft(page,"retained after revocation");
  await configure(request,{revoked:true});
  await context.setOffline(false);
  await expect.poll(async()=>(await storedPackage(page))?.locked).toBe(true);
  await expect(page.getByTestId("offline-map")).toHaveCount(0);
  await context.setOffline(true);await page.reload();
  await expect(page.getByRole("button",{name:"Mở gói",exact:true})).toBeDisabled();
  expect((await storedPackage(page))?.drafts[0].properties.status).toBe("retained after revocation");
  expect(await(await request.get("/__fixture/submits")).json()).toEqual([]);
});

test("switching accounts cannot expose another actor's in-progress form",async({page,context,request})=>{
  await downloadPackage(page);
  await page.getByLabel("Chọn đối tượng").selectOption("pole1");
  await page.getByLabel("Status (text)").fill("private actor1 working value");
  await persisted(page);
  await configure(request,{actor:"actor2"});await page.reload();
  await expect.poll(()=>marker(page)).toBeNull();
  await expect(page.getByTestId("offline-map")).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText("private actor1 working value");
  await context.setOffline(true);await page.reload();
  await expect(page.getByTestId("offline-map")).toHaveCount(0);
  const stored=await storedPackage(page);
  expect(stored?.actorId).toBe("actor1");
  expect(stored?.workingForms?.[0].values.status).toBe("private actor1 working value");
});

test("a different organization or project cannot reopen the same cached package",async({page,context})=>{
  await downloadPackage(page);
  await page.getByLabel("Chọn đối tượng").selectOption("pole1");
  await page.getByLabel("Status (text)").fill("only 10000000-0000-4000-8000-000000000001 20000000-0000-4000-8000-000000000001");
  await persisted(page);
  await context.setOffline(true);
  for(const path of ["/offline-field/10000000-0000-4000-8000-000000000002/20000000-0000-4000-8000-000000000001#package=p1","/offline-field/10000000-0000-4000-8000-000000000001/20000000-0000-4000-8000-000000000002#package=p1"]){
    await page.goto(path);
    await expect(page.getByTestId("offline-field-page")).toBeVisible();
    await expect(page.getByTestId("offline-map")).toHaveCount(0);
    await expect(page.locator("body")).not.toContainText("only 10000000-0000-4000-8000-000000000001 20000000-0000-4000-8000-000000000001");
    await expect(page.getByRole("button",{name:"Mở gói",exact:true})).toHaveCount(0);
  }
});
