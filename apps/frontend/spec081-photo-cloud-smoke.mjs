// Browser interaction test only. The fixture supplies typed IPC responses;
// no production route, native database, or real survey artifacts are touched.
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {createServer} from "vite";
import {fileURLToPath} from "node:url";
const root=fileURLToPath(new URL(".",import.meta.url));
const fixtureId="virtual:spec081-cloud-smoke";
const resolvedId="\0"+fixtureId;
const server=await createServer({
 root,server:{host:"127.0.0.1",port:0,strictPort:true},
 plugins:[{
  name:"spec081-cloud-browser-fixture",
  resolveId(id){if(id===fixtureId)return resolvedId},
  load(id){if(id===resolvedId)return `
   import React from "react";
   import {createRoot} from "react-dom/client";
   import PhotoCloudPanel from "/src/desktop/PhotoCloudPanel.tsx";
   const root=createRoot(document.getElementById("app"));
   window.fixtureOpen=(productId)=>root.render(React.createElement(PhotoCloudPanel,{handle:"fixture-handle",productId}));
   window.fixtureOpen("sample");
  `},
  configureServer(vite){
   vite.middlewares.use("/__spec081_cloud",async(_req,res,next)=>{
    try{
     const html=await vite.transformIndexHtml("/__spec081_cloud",
      '<!doctype html><html lang="vi"><head><meta charset="utf-8"/><meta name="viewport" content="width=device-width,initial-scale=1"/><style>body{margin:10px;font:14px system-ui,sans-serif} *{box-sizing:border-box}</style></head><body><div id="app"></div><script type="module" src="/@id/'+fixtureId+'"></script></body></html>');
     res.setHeader("Content-Type","text/html; charset=utf-8");res.end(html);
    }catch(error){next(error)}
   })
  }
 }]
});
await server.listen();
const browser=await chromium.launch({headless:true,args:["--no-sandbox"]});
try {
 const page=await browser.newPage({viewport:{width:1200,height:760},deviceScaleFactor:2});
 const errors=[];page.on("pageerror",error=>errors.push(error.message));
 await page.addInitScript(()=>{
  window.__cloudRequests=[];
  window.__TAURI__={core:{invoke:async(command,args)=>{
   if(command!=="desktop_photo_cloud_preview")throw Error("UNEXPECTED_IPC");
   window.__cloudRequests.push(args.productId);
   if(args.productId==="bad")throw Error("INVALID_CLOUD");
   if(args.productId==="slow"){await new Promise(r=>setTimeout(r,350));}
   return {frame:"local reconstruction",total:args.productId==="slow"?99:4,
    points:[[-2,-2,0,255,0,0],[2,-2,0,0,255,0],[-2,2,1,0,0,255],[2,2,2,255,255,0]]};
  }}};
 });
 const address=server.httpServer.address();
 assert.equal(typeof address,"object");
 await page.goto("http://127.0.0.1:"+address.port+"/__spec081_cloud");
 const canvas=page.locator(".studio-cloud-view-canvas");
 await canvas.waitFor();
 await page.waitForFunction(()=>document.querySelector(".studio-cloud-view-canvas")?.width>500);
 await page.getByRole("button",{name:"Nhìn từ trên",exact:true}).click();
 // With the known sample and a top-down camera, derive two visible positions.
 const pick=async(x,y)=>{
  const r=await canvas.boundingBox();const scale=.82*Math.min(r.width,r.height)/6;
  await page.mouse.click(r.x+r.width/2+x*scale,r.y+r.height/2+y*scale);
 };
 await page.waitForTimeout(100);
 await pick(-2,-2);await pick(2,2);
 await page.getByText("Khoảng cách A–B:",{exact:true}).waitFor();
 assert.match(await page.locator(".studio-cloud-inspector").innerText(),/6 đơn vị mô hình/);
 await page.getByRole("button",{name:"Bỏ chọn điểm",exact:true}).click();
 assert.equal(await page.locator(".studio-cloud-picked").count(),0);
 await page.getByRole("button",{name:"Phóng to đám mây điểm"}).click();
 assert.match(await page.locator(".studio-cloud-inspector").innerText(),/1,25×/);
 await canvas.focus();await page.keyboard.press("Home");
 assert.match(await page.locator(".studio-cloud-inspector").innerText(),/1×/);
 await page.getByLabel("Màu",{exact:true}).selectOption("height");
 await page.getByLabel("Giới hạn Z thấp").fill("75");
 await page.waitForFunction(()=>document.querySelector(".studio-cloud-inspector dl")?.textContent?.includes("Trong khung nhìn1"));
 await page.getByRole("button",{name:"Bỏ lọc Z",exact:true}).click();
 await page.setViewportSize({width:780,height:500});
 await page.waitForTimeout(150);
 const dimensions=await canvas.evaluate(c=>({width:c.width,height:c.height,overflow:document.documentElement.scrollWidth>innerWidth}));
 assert.ok(dimensions.width*dimensions.height<=4_000_000);
 assert.equal(dimensions.overflow,false);
 await page.evaluate(()=>window.fixtureOpen("bad"));
 await page.getByRole("alert").waitFor();
 await page.getByRole("button",{name:"Thử lại"}).click();
 await page.waitForFunction(()=>window.__cloudRequests.filter(x=>x==="bad").length===2);
 await page.evaluate(()=>window.fixtureOpen("slow"));
 await page.waitForFunction(()=>window.__cloudRequests.includes("slow"));
 await page.evaluate(()=>window.fixtureOpen("sample"));
 await canvas.waitFor();
 await page.waitForTimeout(450);
 assert.doesNotMatch(await page.locator(".studio-cloud-inspector").innerText(),/99/);
 assert.deepEqual(errors,[]);
 console.log("PASS SPEC081 cloud viewer: sample picking/distance, zoom, clipping, resize, retry, stale product rejection");
}finally{
 await browser.close();
 await server.close();
}
