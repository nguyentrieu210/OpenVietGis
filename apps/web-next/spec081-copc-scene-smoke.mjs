// Actual Cesium/WebGL on Chromium (software WebGL is allowed).
// Only Tauri IPC responses are synthetic; no real project is touched.
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {createServer} from "vite";
import {fileURLToPath} from "node:url";
const root=fileURLToPath(new URL(".",import.meta.url));
const id="virtual:spec081-copc-scene",resolved="\0"+id;
const server=await createServer({root,server:{host:"127.0.0.1",port:0,strictPort:true},plugins:[{
 name:"spec081-copc-scene-fixture",
 resolveId(x){if(x===id)return resolved},
 load(x){if(x===resolved)return `
 import React from "react";
 import {createRoot} from "react-dom/client";
 import OfflineScenePanel from "/src/desktop/OfflineScenePanel.tsx";
 const asset={id:"fixture-asset",kind:"copc",count:262145,epsg:32648,metadata:{
  copc_scene:{version:1,center:[105,10.85],zoom:18,has_rgb:true,source_epsg:32648,max_points:16384}
 }};
 const root=createRoot(document.getElementById("app"));
 window.fixtureMount=()=>root.render(React.createElement(OfflineScenePanel,{handle:"fixture-handle",revision:"7",asset,center:[105,10.85]}));
 window.fixtureUnmount=()=>root.render(null);
 window.fixtureMount();
 // WebAssembly is required by the pinned Cesium codecs; ordinary JS
 // string compilation must remain forbidden by the same policy.
 window.fixtureEvalBlocked=false;
 try{new Function("return 1")();}catch(e){window.fixtureEvalBlocked=e instanceof EvalError;}

 `},
 configureServer(vite){vite.middlewares.use("/__spec081_copc",async(_req,res,next)=>{
  try{
   const html=await vite.transformIndexHtml("/__spec081_copc",'<html lang="vi"><head><meta charset="utf-8"><style>body{margin:10px;font:14px system-ui}*{box-sizing:border-box}button{margin:3px}</style></head><body><div id="app"></div><script type="module" src="/@id/'+id+'"></script></body></html>');
   res.setHeader("Content-Type","text/html; charset=utf-8");
   // Match the packaged Desktop policy for executable content; no eval or
   // inline script escape hatch. Vite's loopback dev client is same-origin.
   res.setHeader("Content-Security-Policy","default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; worker-src 'self' blob:; connect-src 'self' ws:; font-src 'self' data:; object-src 'none'; base-uri 'none'; frame-src 'none'");
   res.end(html);
  }catch(e){next(e)}
 })}
}]});
await server.listen();
const browser=await chromium.launch({headless:true,args:["--no-sandbox","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const page=await browser.newPage({viewport:{width:1160,height:820},deviceScaleFactor:1});
 const errors=[],external=[];
 page.on("pageerror",e=>errors.push(e.message));
 page.on("console",m=>{if(m.type()==="error")console.log("browser:",m.text().slice(0,300))});
 await page.route("**/*",route=>{
  const u=new URL(route.request().url());
  if(!["127.0.0.1","localhost"].includes(u.hostname)&&u.protocol!=="blob:"&&u.protocol!=="data:"){external.push(u.href);return route.abort()}
  return route.continue();
 });
 await page.addInitScript(()=>{
  window.__calls=[];window.__empty=false;
  window.__TAURI__={core:{invoke:async(command,args)=>{
   window.__calls.push({command,args});
   if(command==="desktop_cancel_resource")return;
   if(command!=="unified_scene_asset"||!args.copcView)throw Error("UNEXPECTED_IPC "+command);
   const v=args.copcView;
   if(v.kind==="release")return new ArrayBuffer(0);
   if(!v.assert_ellipsoid)throw Error("missing datum confirmation");
   const n=window.__empty?0:4096;
   const b=new ArrayBuffer(56+n*32),d=new DataView(b);
   d.setUint32(0,0x4f564743,false);d.setUint16(4,1,true);d.setUint16(6,56,true);
   d.setUint32(8,2,true);d.setUint32(12,n,true);d.setUint32(16,3,true);
   d.setUint32(20,n?1:0,true);d.setUint32(24,n,true);d.setUint32(28,n,true);
   // A small visible surface centered at the requested bounds; source color
   // alternates red/green. Heights above ellipsoid keep points unoccluded.
   const cx=(v.bounds[0]+v.bounds[3])/2,cy=(v.bounds[1]+v.bounds[4])/2;
   for(let i=0;i<n;i++){
    const at=56+i*32;
    d.setFloat64(at,cx+((i%64)-31.5)*0.000003,true);
    d.setFloat64(at+8,cy+(Math.floor(i/64)-31.5)*0.000003,true);
    d.setFloat64(at+16,3,true);
    d.setUint16(at+24,i%2?65535:0,true);d.setUint16(at+26,i%2?0:65535,true);
   }
   return b;
  }}};
 });
 const a=server.httpServer.address();assert.equal(typeof a,"object");
 await page.goto("http://127.0.0.1:"+a.port+"/__spec081_copc");
 await page.waitForFunction(()=>window.fixtureEvalBlocked===true,{},{timeout:10000});
 await page.locator("summary").click();
 const open=page.getByRole("button",{name:"Mở cảnh",exact:true});
 assert.equal(await open.isDisabled(),true);
 await page.getByRole("checkbox",{name:/Tôi xác nhận CRS nguồn/}).check();
 await open.click();
 const surface=page.locator(".ovg-cesium-3d");
 await page.waitForFunction(()=>document.querySelector(".ovg-cesium-3d")?.dataset.ovgPointCount==="4096",{},{timeout:30000});
 assert.equal(await surface.count(),1);
 const first=await page.evaluate(()=>window.__calls.find(x=>x.command==="unified_scene_asset"&&x.args.copcView?.kind==="read"));
 assert.equal(first.args.expected,"7");assert.equal(first.args.id,"fixture-asset");assert.equal(first.args.copcView.assert_ellipsoid,true);
 let colors={red:0,green:0};
 for(let i=0;i<5;i++){
  const png=await surface.screenshot();
  colors=await page.evaluate(async data=>{
   const img=await createImageBitmap(new Blob([Uint8Array.from(atob(data),c=>c.charCodeAt(0))],{type:"image/png"}));
   const c=document.createElement("canvas");c.width=img.width;c.height=img.height;
   const x=c.getContext("2d");x.drawImage(img,0,0);
   const pixels=x.getImageData(0,0,c.width,c.height).data;let red=0,green=0;
   for(let j=0;j<pixels.length;j+=4){
    if(pixels[j]>120&&pixels[j+1]<70&&pixels[j+2]<70)red++;
    if(pixels[j+1]>120&&pixels[j]<70&&pixels[j+2]<70)green++;
   }
   return {red,green};
  },png.toString("base64"));
  if(colors.red>20&&colors.green>20)break;
  await page.waitForTimeout(150);
 }
 assert.ok(colors.red>20&&colors.green>20,"Cesium must actually draw red and green points: "+JSON.stringify(colors));
 await page.evaluate(()=>window.__empty=true);
 await page.setViewportSize({width:820,height:740});
 await page.waitForFunction(()=>document.querySelector(".ovg-cesium-3d")?.dataset.ovgPointCount==="0",{},{timeout:20000});
 const reads=await page.evaluate(()=>window.__calls.filter(x=>x.command==="unified_scene_asset"&&x.args.copcView?.kind==="read"));
 assert.ok(reads.length>=2);assert.ok(reads.at(-1).args.copcView.generation>first.args.copcView.generation);
 await page.getByRole("checkbox",{name:/Tôi xác nhận CRS nguồn/}).uncheck();
 assert.equal(await open.isDisabled(),true);
 assert.equal(await surface.count(),0);
 await page.waitForFunction(()=>window.__calls.some(x=>x.args?.copcView?.kind==="release"));
 const releases=await page.evaluate(()=>window.__calls.filter(x=>x.args?.copcView?.kind==="release"));
 assert.equal(releases[0].args.copcView.session,first.args.copcView.session);
 assert.deepEqual(errors,[]);assert.deepEqual(external,[]);
 console.log("PASS real Cesium WebGL RGB pixels, 4096 points, resize/empty frame, disposal and scoped release",JSON.stringify(colors));
}finally{await browser.close();await server.close()}