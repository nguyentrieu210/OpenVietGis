import {chromium} from "@playwright/test";
import {preview} from "vite";
import assert from "node:assert/strict";
const server=await preview({preview:{host:"127.0.0.1",port:0,strictPort:true}});
const browser=await chromium.launch({headless:true,executablePath:process.env.CHROMIUM_PATH||undefined,args:["--no-sandbox"]});
try{
 const page=await browser.newPage({viewport:{width:1280,height:800}});
 await page.addInitScript(()=>{window.__TAURI__={core:{invoke:async(command)=>{if(command==="desktop_capabilities")return {protocol_version:1,standalone:true,managed:false,cloud:false,local_tiles:true,transform:true,local_edit:true,viewport:true,raster_archive:false};if(command==="desktop_list")return [];throw Error("Unexpected mock IPC "+command)}}};});
 const previewOrigin="http://127.0.0.1:"+server.httpServer.address().port;
 await page.route("http://tauri.localhost/**",async route=>{
  const {pathname,search}=new URL(route.request().url());
  await route.fulfill({response:await route.fetch({url:previewOrigin+pathname+search})});
 });
 const url="http://tauri.localhost/";
 await page.goto(url);const root=page.locator(".ovg-desktop");await root.waitFor();
 const openAppearance=()=>page.locator(".studio-appearance-menu > summary").click();
 await openAppearance();
 const theme=page.getByLabel("Giao diện Desktop"),density=page.getByLabel("Mật độ Desktop");
 await theme.selectOption("dark");await density.selectOption("touch");
 await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="dark"&&document.documentElement.dataset.ovgDensity==="touch");
 // SPEC 084 uses Arco Dark Background 1 (#17171A) for the shared frame.
 assert.equal(await root.evaluate(el=>getComputedStyle(el).backgroundColor),"rgb(23, 23, 26)");
 assert.equal(await theme.evaluate(el=>getComputedStyle(el).minHeight),"48px");
 await page.reload();await openAppearance();await theme.waitFor();assert.equal(await theme.inputValue(),"dark");assert.equal(await density.inputValue(),"touch");
 await theme.selectOption("light");await page.waitForFunction(()=>document.documentElement.dataset.ovgTheme==="light");
 assert.equal(await root.evaluate(el=>getComputedStyle(el).backgroundColor),"rgb(255, 255, 255)");
 await theme.selectOption("system");
 for(const colorScheme of ["dark","light"]){
  await page.emulateMedia({colorScheme});
  await page.waitForFunction(scheme=>document.body.getAttribute("arco-theme")===scheme&&document.documentElement.style.colorScheme===scheme,colorScheme);
 }
 console.log("PASS desktop production frontend: system/dark/light, density, persistence with mocked native IPC");
}finally{await browser.close();server.httpServer.close();server.httpServer.closeAllConnections?.();server.httpServer.unref();}
