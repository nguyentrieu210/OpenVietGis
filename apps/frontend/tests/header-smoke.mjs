import assert from "node:assert/strict";
import {existsSync} from "node:fs";
import {mkdir} from "node:fs/promises";
import {fileURLToPath} from "node:url";
import {chromium} from "@playwright/test";
const base=process.env.OVG_LAB_URL||"http://127.0.0.1:8080";
const chrome="C:/Program Files/Google/Chrome/Application/chrome.exe";
const executablePath=process.env.CHROME_PATH||(process.platform==="win32"&&existsSync(chrome)?chrome:undefined);
const browser=await chromium.launch({headless:true,...(executablePath?{executablePath}:{}),args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
const output=new URL("../test-results/",import.meta.url);
await mkdir(output,{recursive:true});
const context=await browser.newContext({viewport:{width:1440,height:900},locale:"vi-VN"});
const page=await context.newPage();
const errors=[];
page.on("pageerror",e=>errors.push(e.message));
const shot=(name)=>page.screenshot({path:fileURLToPath(new URL(name,output)),animations:"disabled"});
try{
 await page.goto(base,{waitUntil:"networkidle"});
 const trigger=page.getByRole("button",{name:"Tìm kiếm Ctrl K",exact:true});
 const input=page.getByRole("combobox",{name:"Tìm kiếm OpenVietGIS",exact:true});
 await page.keyboard.press("Control+k");
 await input.waitFor({state:"visible"});
 await page.waitForFunction(()=>document.activeElement?.id==="ovg-public-search-input");
 assert.equal(await page.locator(".ovg-search-result").count(),7);
 await input.fill("tai xuong");
 assert.equal(await page.locator(".ovg-search-result").count(),1);
 assert.match(await page.locator(".ovg-search-result").innerText(),/Tải xuống/);
 await shot("landing-search.png");
 await input.fill("anh flycam");
 assert.equal(await page.locator(".ovg-search-result").count(),1);
 assert.match(await page.locator(".ovg-search-result").innerText(),/Ảnh Flycam/);
 assert.equal(await page.locator("#feature-photo h3").innerText(),"Ảnh Flycam");
 await input.fill("khongtontaiabc");
 await page.getByText("Không tìm thấy kết quả",{exact:true}).waitFor();
 await input.fill("tai xuong");
 await page.keyboard.press("Enter");
 await page.waitForURL("**/download");
 await input.waitFor({state:"hidden"});
 await page.getByRole("link",{name:"OpenVietGIS",exact:true}).first().click();
 await page.waitForURL(base+"/");
 await trigger.click();await input.waitFor({state:"visible"});
 await page.keyboard.press("Escape");await input.waitFor({state:"hidden"});
 await page.waitForFunction(()=>document.activeElement?.getAttribute("aria-label")==="Tìm kiếm Ctrl K");
 await page.keyboard.press("Meta+k");await input.waitFor({state:"visible"});
 await page.keyboard.press("Escape");await input.waitFor({state:"hidden"});
 console.log("Ctrl+K / Cmd+K / click / focus / accent-insensitive search / Enter / Escape PASS");
 const apps=page.getByRole("button",{name:"Ứng dụng OpenVietGIS",exact:true});
 assert(await page.evaluate(()=>matchMedia("(hover: hover) and (pointer: fine)").matches),"Desktop test requires a hover-capable pointer");
 await page.mouse.move(900,600);
 await page.locator("#ovg-menu-apps").waitFor({state:"hidden"});
 // Sample actual painted transition frames; a visible popup alone is not proof of motion.
 async function recordMotion(panelId,action){
   await page.evaluate(id=>{
     const samples=[];const started=performance.now();
     window.__ovgMotionSamples=samples;
     function frame(now){
       const panel=document.getElementById(id),popup=panel?.closest(".ovg-mega-popup");
       if(popup){
         const style=getComputedStyle(popup),first=panel.querySelector(".ovg-mega-item"),last=panel.querySelector(".ovg-mega-item:last-child");
         samples.push({time:now-started,opacity:Number(style.opacity),transform:style.transform,classes:popup.className,duration:style.transitionDuration,firstDelay:first?getComputedStyle(first).animationDelay:null,lastDelay:last?getComputedStyle(last).animationDelay:null});
       }
       if(now-started<1250)requestAnimationFrame(frame);
     }
     requestAnimationFrame(frame);
   },panelId);
   await action();
   await page.waitForTimeout(1280);
   return page.evaluate(()=>window.__ovgMotionSamples);
 }
 const entering=await recordMotion("ovg-menu-apps",()=>apps.hover());
 assert(entering.some(s=>s.classes.includes("ovg-mega-motion-appear-active")||s.classes.includes("ovg-mega-motion-enter-active")),"Opening must run Arco transition lifecycle");
 assert(entering.some(s=>s.opacity>.05&&s.opacity<.95&&s.transform!=="none"&&s.transform!=="matrix(1, 0, 0, 1, 0, 0)"),"Opening must show intermediate opacity and movement");
 assert(entering.some(s=>s.firstDelay!==s.lastDelay),"Menu items must stagger");
 assert.equal(await apps.getAttribute("aria-expanded"),"true","Hover alone must open the app switcher");
 const appPanel=page.locator("#ovg-menu-apps");
 await appPanel.locator(".ovg-mega-item").first().hover();
 await page.waitForTimeout(450);
 assert.equal(await apps.getAttribute("aria-expanded"),"true","Pointer entering menu must keep it open");
 const leaving=await recordMotion("ovg-menu-apps",()=>page.mouse.move(900,600));
 assert(leaving.some(s=>s.classes.includes("ovg-mega-motion-exit-active")&&s.opacity>.05&&s.opacity<.95),"Closing must visibly animate");
 await appPanel.waitFor({state:"hidden"});
 assert.equal(await apps.getAttribute("aria-expanded"),"false","Leaving the trigger and panel must close it automatically");
 console.log("Hover-only open / pointer bridge / auto-close / measured opacity + transform / stagger PASS");
 await apps.click();
 await page.locator("#ovg-menu-apps").waitFor({state:"visible"});
 assert.equal(await page.locator("#ovg-menu-apps .ovg-mega-item").count(),5);
 await shot("landing-app-switcher.png");
 await page.keyboard.press("Escape");
 await page.locator("#ovg-menu-apps").waitFor({state:"hidden"});
 await apps.focus();await page.keyboard.press("ArrowDown");
 await page.locator("#ovg-menu-apps").waitFor({state:"visible"});
 await page.waitForFunction(()=>document.activeElement?.classList.contains("ovg-mega-item"));
 await page.keyboard.press("Escape");
 await page.locator("#ovg-menu-apps").waitFor({state:"hidden"});
 await page.mouse.move(900,600);
 await page.waitForTimeout(300);
 await page.getByRole("button",{name:"Sản phẩm",exact:true}).hover();
 await page.locator("#ovg-menu-product").waitFor({state:"visible"});
 assert.equal(await page.locator("#ovg-menu-product .ovg-mega-item").count(),7);
 assert.equal(await page.locator("#ovg-menu-product .ovg-mega-item").filter({hasText:"Ảnh Flycam"}).count(),1);
 await page.getByRole("button",{name:"Phát triển",exact:true}).hover();
 await page.locator("#ovg-menu-develop").waitFor({state:"visible"});
 await page.locator("#ovg-menu-product").waitFor({state:"hidden"});
 await page.getByRole("button",{name:"Hệ sinh thái",exact:true}).hover();
 await page.locator("#ovg-menu-ecosystem").waitFor({state:"visible"});
 await page.locator("#ovg-menu-develop").waitFor({state:"hidden"});
 await shot("landing-mega-menu.png");
 await page.locator(".hero-copy h1").click();
 await page.locator("#ovg-menu-ecosystem").waitFor({state:"hidden"});
 console.log("App switcher / mega menu / hover group transition / outside click / keyboard focus PASS");
 // Validate installed upstream semantic colors, not just stylesheet class names.
 const accents=await page.locator(".landing-feature-card .feature-icon").evaluateAll(els=>els.map(el=>getComputedStyle(el).color));
 assert.equal(new Set(accents).size,7,"Feature icons must use distinct upstream palettes");
 const colors=await page.evaluate(()=>getComputedStyle(document.body).getPropertyValue("--primary-6").trim().replace(/\s/g,""));
 assert.equal(colors,"22,93,255");
 console.log("Seven feature palettes and official Arco primary PASS");
 const icons=await page.locator('link[rel="icon"]').evaluateAll(els=>els.map(el=>({href:el.href,type:el.type})));
 assert(icons.some(i=>i.type==="image/svg+xml"));
 assert(icons.some(i=>i.type==="image/x-icon"));
 for(const icon of icons)assert.equal((await context.request.get(icon.href)).status(),200);
 const manifest=await (await context.request.get(base+"/brand/manifest.webmanifest")).json();
 assert.equal(manifest.short_name,"OpenVietGIS");
 for(const size of [16,32,48,64,180,192,512]){
  const response=await context.request.get(base+"/brand/ovg-icon-"+size+".png");
  assert.equal(response.status(),200);const png=await response.body();
  assert.equal(png.readUInt32BE(16),size);assert.equal(png.readUInt32BE(20),size);
 }
 const ico=await (await context.request.get(base+"/brand/favicon.ico")).body();assert.equal(ico.readUInt16LE(4),4);
 console.log("SVG/ICO favicon, manifest and seven PNG dimensions PASS");
 await page.setViewportSize({width:390,height:844});
 await apps.click();await page.locator("#ovg-menu-apps").waitFor({state:"visible"});
 assert((await page.locator("#ovg-menu-apps").boundingBox()).width<=390);
 await page.keyboard.press("Escape");await page.locator("#ovg-menu-apps").waitFor({state:"hidden"});
 await trigger.click();await input.waitFor({state:"visible"});await shot("landing-mobile-search.png");
 await page.keyboard.press("Escape");await input.waitFor({state:"hidden"});
 await page.emulateMedia({reducedMotion:"reduce"});
 await apps.click();await page.locator("#ovg-menu-apps").waitFor({state:"visible"});
 assert.equal(await page.locator(".ovg-mega-item").first().evaluate(e=>getComputedStyle(e).animationName),"none");
 await page.keyboard.press("Escape");await page.locator("#ovg-menu-apps").waitFor({state:"hidden"});
 console.log("Mobile menu/search and reduced motion PASS");
 const touchContext=await browser.newContext({viewport:{width:390,height:844},isMobile:true,hasTouch:true,locale:"vi-VN"});
 try{
   const touch=await touchContext.newPage();
   touch.on("pageerror",e=>errors.push(e.message));
   await touch.goto(base,{waitUntil:"networkidle"});
   assert.equal(await touch.evaluate(()=>matchMedia("(hover: hover) and (pointer: fine)").matches),false);
   const touchApps=touch.getByRole("button",{name:"Ứng dụng OpenVietGIS",exact:true});
   await touchApps.tap();
   await touch.locator("#ovg-menu-apps").waitFor({state:"visible"});
   await touchApps.tap();
   await touch.locator("#ovg-menu-apps").waitFor({state:"hidden"});
   console.log("Actual touch context tap-to-open / tap-to-close PASS");
 }finally{await touchContext.close();}
 assert.equal(errors.length,0,errors.join("\n"));
 console.log("Browser page errors: 0");
}finally{await browser.close();}
