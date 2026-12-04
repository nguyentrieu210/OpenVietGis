import assert from "node:assert/strict";
import {expect} from "@playwright/test";

/** Exercise the layout library while the print panel is open. */
export async function exerciseLayoutTemplates(page,projectPath){
  const base=projectPath+"/cartography/designer",match=url=>url.pathname===base || url.pathname.startsWith(base+"/");
  const records=new Map(),writes=[];
  let conflict=false;
  await page.route(match,async route=>{
    const method=route.request().method(),path=new URL(route.request().url()).pathname;
    if(method==="GET")return route.fulfill({json:{items:[...records.values()]}});
    const input=route.request().postDataJSON();
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    writes.push({method,input});
    if(conflict)return route.fulfill({status:409,json:{detail:"Layout changed or removed; reload"}});
    const id=method==="POST"?crypto.randomUUID():path.slice(base.length+1);
    if(method==="PUT")assert.equal(input.revision,records.get(id).revision);
    const row={id,name:input.name,document:input.document,revision:(records.get(id)?.revision ?? 0)+1};records.set(id,row);
    return route.fulfill({json:row});
  });
  try{
    await page.getByText("Thư viện mẫu dàn trang",{exact:true}).click();
    const lib=page.getByRole("group",{name:"Mẫu Layout Designer của dự án",exact:true});
    await lib.getByRole("button",{name:"Mẫu mới từ camera hiện tại"}).click();
    await lib.getByLabel("Lưới tọa độ của khung").check();
    const save=lib.getByRole("button",{name:"Lưu mẫu dàn trang",exact:true});
    await save.click();await expect(lib.getByRole("status")).toHaveText("Đã lưu mẫu · v1");
    const original=writes[0].input.document.items[0];
    assert.equal(original.grid,true);assert.equal(typeof original.camera.lng,"number");
    assert.deepEqual(Object.keys(original.camera).sort(),["bearing","lat","lng","reference_width","zoom"]);
    await lib.getByLabel("Rộng",{exact:true}).fill("150");
    conflict=true;
    await save.click();await expect(lib.getByRole("alert")).toContainText("Mẫu đã đổi trên máy chủ");
    assert.equal(writes[1].input.revision,1);
    await expect(lib.getByLabel("Rộng",{exact:true})).toHaveValue("150");
    await lib.getByRole("button",{name:"Bỏ nháp và tải lại danh mục"}).click();
    conflict=false;
    const locked={...original,id:crypto.randomUUID(),locked:true,w:50,h:50};
    const document={...writes[0].input.document,items:[original,locked]};
    await lib.getByLabel("Nhập mẫu Layout Designer JSON").setInputFiles({name:"layout.json",mimeType:"application/json",
      buffer:Buffer.from(JSON.stringify({name:"Hai khung",document}))});
    await lib.getByRole("combobox",{name:"Khung bản đồ",exact:true}).selectOption(locked.id);
    await expect(lib.getByLabel("Lưới tọa độ của khung")).toBeDisabled();
    await lib.getByRole("combobox",{name:"Khung bản đồ",exact:true}).selectOption(original.id);
    await lib.getByLabel("Lưới tọa độ của khung").uncheck();
    await save.click();await expect(lib.getByRole("status")).toHaveText("Đã lưu mẫu · v1");
    assert.equal(writes[2].method,"POST");assert.deepEqual(writes[2].input.document.items[1],locked);
    await lib.getByLabel("Rộng",{exact:true}).fill("160");
    await lib.getByRole("button",{name:"Gán camera hiện tại cho khung",exact:true}).click();
    await save.click();await expect(lib.getByRole("status")).toHaveText("Đã lưu mẫu · v2");
    assert.equal(writes[3].method,"PUT");assert.equal(writes[3].input.document.items[0].w,160);
    assert.deepEqual(writes[3].input.document.items[1],locked);
  }finally{await page.unroute(match);}
}
