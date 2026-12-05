import { expect, type APIRequestContext, type Page } from "@playwright/test";
import type {PackageRecord} from "../../apps/frontend/src/workbenches/features/offline/offline-store";

export const offlineEntry = "/offline-field/10000000-0000-4000-8000-000000000001/20000000-0000-4000-8000-000000000001#package=p1";
export async function configure(request:APIRequestContext,patch:Record<string,unknown>){
  expect((await request.post("/__fixture/config",{data:patch})).ok()).toBe(true);
}
export async function downloadPackage(page:Page){
  page.on("dialog",dialog=>void dialog.accept());
  await page.goto(offlineEntry);
  await expect(page.getByTestId("offline-shell")).toHaveText("đã sẵn sàng",{timeout:15_000});
  await page.getByRole("checkbox",{name:/Tôi xác nhận/}).check();
  await page.getByRole("button",{name:"Tải & xác minh"}).click();
  await expect(page.getByTestId("offline-map")).toBeVisible();
}
export async function persisted(page:Page){
  await expect(page.getByTestId("offline-persistence")).toHaveText("Đã lưu trên thiết bị.",{timeout:10_000});
}
export async function storedPackage(page:Page):Promise<PackageRecord|undefined>{
  return page.evaluate(()=>new Promise<PackageRecord|undefined>((resolve,reject)=>{
    const open=indexedDB.open("ovg-offline-v1",1);
    open.onerror=()=>reject(open.error);
    open.onsuccess=()=>{
      const db=open.result,tx=db.transaction("packages","readonly"),read=tx.objectStore("packages").get("p1");
      read.onsuccess=()=>{resolve(read.result);db.close()};
      read.onerror=()=>{reject(read.error);db.close()};
    };
  }));
}
export async function createDraft(page:Page,value="offline changed"){
  await page.getByLabel("Chọn đối tượng").selectOption("pole1");
  await page.getByLabel("Status (text)").fill(value);
  await page.getByRole("button",{name:"Lưu bản nháp ngoại tuyến",exact:true}).click();
  await expect(page.getByRole("heading",{name:"Hàng đợi bản nháp · 1",exact:true})).toBeVisible();
  await expect(page.getByRole("heading",{name:/Biểu mẫu đang sửa/})).toHaveCount(0);
}
export async function marker(page:Page){
  return page.evaluate(()=>localStorage.getItem("ovg-offline-actor-v1"));
}
