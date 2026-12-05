import assert from "node:assert/strict";
import {mkdir} from "node:fs/promises";
import {existsSync} from "node:fs";
import {fileURLToPath} from "node:url";
import {chromium} from "@playwright/test";
const base=process.env.OVG_LAB_URL || "http://127.0.0.1:8080";
const windowsChrome="C:/Program Files/Google/Chrome/Application/chrome.exe";
const executablePath=process.env.CHROME_PATH||(process.platform==="win32"&&existsSync(windowsChrome)?windowsChrome:undefined);
const browser=await chromium.launch({headless:true,...(executablePath?{executablePath}:{}),args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const output=new URL("../test-results/",import.meta.url);
await mkdir(output,{recursive:true});
const context=await browser.newContext({viewport:{width:1440,height:900},locale:"vi-VN",colorScheme:"light"});
const page=await context.newPage();
const errors=[];
const requests=[];
page.on("pageerror",e=>errors.push(e.message));
page.on("request",r=>requests.push(r.url()));
const wait=()=>page.waitForTimeout(250);
try{
 await page.goto(base,{waitUntil:"networkidle",timeout:60000});
 await page.getByRole("heading",{level:1}).waitFor();
 assert.match(await page.getByRole("heading",{level:1}).innerText(),/Một nền tảng/);
 assert.equal(await page.locator(".landing-feature-card").count(),7);
 assert.equal(await page.locator(".landing-platform-card").count(),3);
 await page.locator(".hero-image-button img").evaluate(img=>img.decode());
 assert.equal(await page.locator(".hero-image-button img").evaluate(img=>img.naturalWidth),1440);
 assert(!requests.some(u=>/\/src\/App\.tsx(?:\?|$)|maplibre-gl.*\.js/i.test(u)), "Workbench/MapLibre must not load on the landing page");
 const hero=await page.locator(".hero-image-button").boundingBox();
 assert(hero&&hero.width>500,"Real product screenshot must dominate desktop hero");
 await page.screenshot({path:fileURLToPath(new URL("landing-desktop.png",output)),animations:"disabled"});
 console.log("Desktop hero, actual assets, capability registry, lazy Workbench PASS");

 for(const width of [1920,1440,1280,1121,1024,850,768,520,390,320]){
   await page.setViewportSize({width,height:900});
   await wait();
   const overflow=await page.evaluate(()=>({width:document.documentElement.scrollWidth,viewport:window.innerWidth}));
   assert(overflow.width<=overflow.viewport+1,"Horizontal overflow at "+width+"px: "+JSON.stringify(overflow));
 }
 console.log("No horizontal overflow at 320–1920px (10 viewports) PASS");
 await page.setViewportSize({width:390,height:844});
 await page.screenshot({path:fileURLToPath(new URL("landing-mobile.png",output)),animations:"disabled"});
 await page.getByRole("button",{name:"Menu điều hướng",exact:true}).click();
 assert.equal(await page.getByRole("button",{name:"Menu điều hướng",exact:true}).getAttribute("aria-expanded"),"true");
 await page.keyboard.press("Escape");
 await page.waitForFunction(()=>document.querySelector(".landing-menu-toggle")?.getAttribute("aria-expanded")==="false");
 console.log("Mobile menu / Escape PASS");
 await page.setViewportSize({width:1440,height:900});
 await page.getByRole("button",{name:"Chọn giao diện sáng tối",exact:true}).click();
 await page.getByText("Giao diện tối",{exact:true}).click();
 await page.waitForFunction(()=>document.body.getAttribute("arco-theme")==="dark");
 await page.screenshot({path:fileURLToPath(new URL("landing-dark.png",output)),animations:"disabled"});
 await page.getByRole("button",{name:"Chọn giao diện sáng tối",exact:true}).click();
 await page.getByText("Giao diện sáng",{exact:true}).click();
 await page.waitForFunction(()=>document.body.getAttribute("arco-theme")==="light");
 await page.getByRole("button",{name:"Chuyển sang tiếng Anh",exact:true}).click();
 assert.match(await page.getByRole("heading",{level:1}).innerText(),/One platform/);
 await page.getByRole("button",{name:"Switch to Vietnamese",exact:true}).click();
 assert.match(await page.getByRole("heading",{level:1}).innerText(),/Một nền tảng/);
 console.log("Light/dark theme and VI/EN locale PASS");
 await page.getByRole("button",{name:"Ủng hộ OpenVietGIS",exact:true}).click();
 await page.locator(".landing-donation-modal img").waitFor({state:"visible"});
 assert.equal(await page.locator(".landing-donation-modal img").evaluate(img=>img.naturalWidth>0),true);
 await page.keyboard.press("Escape");
 await page.locator(".landing-donation-modal").waitFor({state:"hidden"});
 await page.getByRole("button",{name:"Phóng to ảnh chụp GIS Studio",exact:true}).click();
 await page.locator(".landing-full-capture img").waitFor({state:"visible"});
 await page.keyboard.press("Escape");
 await page.locator(".landing-full-capture").waitFor({state:"hidden"});
 console.log("Donation QR and real capture dialogs PASS");
 const session=await context.request.get(base+"/api/v1/me");
 const actor=session.ok()?await session.json().catch(()=>null):null;
 assert(!actor?.id,"This smoke exercises a fresh anonymous browser context.");
 await page.getByRole("button",{name:"Thử giao diện mới"}).click();
 if(session.status()===401){
   await page.waitForURL(url=>url.pathname==="/login"&&url.searchParams.get("return_to")==="/app");
   await page.getByRole("dialog").waitFor();
   await page.keyboard.press("Escape");
 }else{
   const title=session.status()===403?"Không có quyền truy cập":"Chưa kết nối dịch vụ";
   await page.getByRole("heading",{name:title}).waitFor();
   assert.equal(await page.locator(".ovg-unified-workspace,.lab-shell").count(),0);
   await page.getByRole("link",{name:"Trang chủ",exact:true}).click();
 }
 await page.waitForURL(base+"/");
 await page.getByRole("heading",{level:1}).waitFor();
 console.log("Landing → protected workspace entry → home PASS");
 assert.equal(errors.length,0,"Browser errors: "+errors.join("\n"));
 console.log("Browser page errors: 0");
}finally{
 await browser.close();
}
