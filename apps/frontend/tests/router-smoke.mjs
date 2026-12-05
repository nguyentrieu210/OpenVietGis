import assert from "node:assert/strict";
import {existsSync} from "node:fs";
import {chromium} from "@playwright/test";

const base=process.env.OVG_LAB_URL??"http://127.0.0.1:8080";
const chrome="C:/Program Files/Google/Chrome/Application/chrome.exe";
const browser=await chromium.launch({headless:true,executablePath:process.env.CHROME_PATH||(existsSync(chrome)?chrome:undefined)});
const page=await browser.newPage();
try{
  const errors=[],requests=[],invites=[];
  page.on("pageerror",error=>errors.push(error.message));
  let signedIn=false;
  await page.context().route("**/api/v1/**",async route=>{
    const path=new URL(route.request().url()).pathname.slice("/api/v1".length);
    requests.push(path);
    if(path==="/auth/providers")return route.fulfill({json:[{id:"rauthy",display_name:"Rauthy"}]});
    if(path==="/auth/login/rauthy"){
      const callback=new URL(new URL(route.request().url()).searchParams.get("return_to"),base);
      assert.equal(callback.origin,new URL(base).origin);
      assert.match(callback.searchParams.get("auth_popup"),/^[0-9a-f-]{36}$/);
      signedIn=true;
      return route.fulfill({status:302,headers:{location:callback.href}});
    }
    if(!signedIn)return route.fulfill({status:401,json:{detail:"Unauthorized"}});
    if(path==="/auth/csrf")return route.fulfill({json:{token:"test-csrf"}});
    if(path==="/invitations/check"){invites.push(route.request().postDataJSON());return route.fulfill({json:{status:"eligible"}});}
    if(path==="/auth/logout-all"){signedIn=false;return route.fulfill({status:204});}
    if(path==="/me/identity-links")return route.fulfill({json:[]});
    if(path==="/me")return route.fulfill({json:{id:"alice",display_name:"Alice",status:"active",email_snapshot:null}});
    if(path==="/me/organizations")return route.fulfill({json:[{id:"org-a",name:"Tổ chức A",slug:"org-a",status:"active",role:"member"}]});
    if(path==="/organizations/org-a/projects")return route.fulfill({json:[{id:"project-a",organization_id:"org-a",name:"Dự án A",slug:"du-an-a",status:"active"}]});
    return route.fulfill({status:403,json:{detail:"Forbidden"}});
  });
  await page.goto(base+"/devui/organizations/org-a/projects/project-a/spatial");
  await page.waitForURL(url=>url.pathname==="/login"&&url.searchParams.get("return_to")==="/app/organizations/org-a/projects/project-a/spatial");
  await page.getByRole("button",{name:"Rauthy",exact:true}).waitFor();
  assert.equal(requests.includes("/me/organizations"),false);

  await page.getByRole("button",{name:"Rauthy",exact:true}).click();
  await page.waitForURL(url=>url.pathname==="/app/organizations/org-a/projects/project-a/spatial");
  assert(requests.includes("/auth/login/rauthy"));
  await page.goto(base+"/app/organizations");
  await page.getByRole("heading",{name:"Tổ chức A",exact:true}).waitFor();
  await page.getByRole("link",{name:"Xem dự án"}).click();
  await page.getByRole("heading",{name:"Dự án A",exact:true}).waitFor();
  assert.equal(await page.getByRole("link",{name:"Mở dự án"}).getAttribute("href"),"/app/organizations/org-a/projects/project-a/spatial");
  await page.goto(base+"/app/organizations/denied/projects");
  await page.getByText("Máy chủ từ chối quyền đối với tài nguyên này.").waitFor();
  assert.equal(await page.getByText("Dự án A").count(),0);
  assert.equal(requests.includes("/organizations/denied/projects"),false);

  await page.goto(base+"/app/admin");
  await page.getByText("Bạn chưa có quyền quản trị tổ chức nào.").waitFor();
  assert.equal(requests.some(path=>path.endsWith("/members")),false);
  await page.goto(base+"/app/settings");
  await page.getByRole("heading",{name:"Cài đặt giao diện"}).waitFor();
  assert.equal(await page.locator('meta[name="robots"]').getAttribute("content"),"noindex,nofollow");
  const invitation={organization_id:"0e4b0bb3-c570-4c7f-8250-8c089cd59650",invitation_id:"92be5108-76c9-41d8-937a-a7c1ee9fb2ce",secret:"test-only-invitation-fragment-secret"};
  await page.goto(base+"/#"+new URLSearchParams(invitation));
  await page.getByRole("button",{name:"Tham gia tổ chức",exact:true}).waitFor();
  assert(!page.url().includes(invitation.secret));
  assert.deepEqual(invites.at(-1),invitation);
  await page.getByRole("button",{name:"Bỏ qua lời mời",exact:true}).click();
  assert.equal(await page.evaluate(()=>sessionStorage.getItem("ovg-studio-pending-invitation-v1")),null);
  await page.goto(base+"/identity");
  const signOut=page.getByRole("button",{name:"Đăng xuất mọi thiết bị",exact:true});
  await signOut.waitFor();
  page.once("dialog",dialog=>dialog.dismiss());
  await signOut.click();
  assert(!requests.includes("/auth/logout-all"));
  page.once("dialog",dialog=>dialog.accept());
  await signOut.click();
  await page.waitForURL(url=>url.pathname==="/");
  assert(requests.includes("/auth/logout-all"));
  assert.deepEqual(errors,[]);
  console.log("PASS router with SDK response fixtures: anonymous deep-link return, catalog, scoped project link, admin denial, settings, fragment invitation, multi-device logout.");
}catch(error){console.error("Route",page.url(),"state",(await page.locator("body").innerText()).slice(0,800));throw error;}finally{await browser.close();}
