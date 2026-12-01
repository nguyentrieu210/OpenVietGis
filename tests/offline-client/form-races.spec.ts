import {expect,test} from "@playwright/test";
import {configure,createDraft,downloadPackage,persisted,storedPackage,marker} from "./offline-fixture";
test.beforeEach(async({request})=>{await request.post("/__fixture/reset")});
test.afterEach(async({request})=>{await request.post("/__fixture/reset")});

test("dropping a new draft during autosave cannot orphan its working form or block the queue",async({page,context,request})=>{
  await downloadPackage(page);await context.setOffline(true);
  await page.getByRole("button",{name:"Điểm mới",exact:true}).click();
  await page.getByLabel("Tọa độ X").fill("105.55");
  await page.getByLabel("Tọa độ Y").fill("20.55");
  await page.getByLabel("Status (text)").fill("created point");
  await page.getByRole("button",{name:"Xác nhận tọa độ và lưu bản nháp",exact:true}).click();
  await expect(page.getByRole("heading",{name:"Hàng đợi bản nháp · 1",exact:true})).toBeVisible();
  const before=await storedPackage(page),id=before!.drafts[0].feature_id;
  const drop=page.getByRole("button",{name:"Bỏ nháp",exact:true}),box=await drop.boundingBox();
  expect(box).not.toBeNull();
  await page.getByLabel("Status (text)").fill("unfinished new point");
  // Send the real mouse click immediately; unlike locator.click this does not wait out disabled state.
  await page.mouse.click(box!.x+box!.width/2,box!.y+box!.height/2);
  await persisted(page);
  const after=await storedPackage(page);
  expect(after?.drafts).toHaveLength(1);
  expect(after?.workingForms?.find(f=>f.featureId===id)?.values.status).toBe("unfinished new point");
  await expect(page.getByLabel("Status (text)")).toBeEditable();
  await expect(drop).toBeDisabled();
  await page.getByRole("button",{name:"Bỏ phần đang sửa",exact:true}).click();
  await expect(drop).toBeEnabled();
  await drop.click();
  await expect(page.getByRole("heading",{name:"Hàng đợi bản nháp · 0",exact:true})).toBeVisible();
  await expect(page.getByLabel("Chọn đối tượng")).toHaveValue("");
  const removed=await storedPackage(page);
  expect(removed?.workingForms??[]).toHaveLength(0);
  expect(removed?.resume?.featureId??"").toBe("");
  await createDraft(page,"queue still usable");
  await configure(request,{syncMode:"applied"});await context.setOffline(false);
  const sync=page.getByRole("button",{name:"Đồng bộ nhóm bản nháp",exact:true});
  await expect(sync).toBeEnabled();await sync.click();
  await expect(page.getByTestId("offline-receipt")).toContainText("Đã chấp nhận toàn bộ nhóm");
});

for(const scenario of [
  {name:"download 403",config:{downloadStatus:403}},
  {name:"snapshot 404",config:{snapshotStatus:404}},
]){
  test(`${scenario.name} locks existing local scope when another package transfer is rejected`,async({page,context,request})=>{
    await downloadPackage(page);await createDraft(page,"existing draft retained");
    await configure(request,{secondPackage:true,...scenario.config});
    await page.getByRole("button",{name:"Kiểm tra lại quyền và gói"}).click();
    await expect(page.getByText("Another synthetic bundle",{exact:false})).toBeVisible();
    await page.getByRole("checkbox",{name:/Tôi xác nhận/}).check();
    await page.getByRole("button",{name:"Tải & xác minh",exact:true}).click();
    await expect.poll(()=>marker(page)).toBeNull();
    await expect.poll(async()=>(await storedPackage(page))?.locked).toBe(true);
    await expect(page.getByTestId("offline-map")).toHaveCount(0);
    expect((await storedPackage(page))?.drafts[0].properties.status).toBe("existing draft retained");
    await context.setOffline(true);await page.reload();
    await expect(page.getByTestId("offline-map")).toHaveCount(0);
    await expect(page.getByRole("alert")).toContainText("chưa được mở khóa ngoại tuyến");
  });
}
