// Actual CAD panel in Chromium, with a bounded synthetic typed native IPC fixture.
// No real CAD file is opened or mutated by this test.
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {createServer} from "vite";
import {fileURLToPath} from "node:url";
const root=fileURLToPath(new URL(".",import.meta.url));
const fixture="virtual:spec081-cad-engine-fixture";
const resolved="\0"+fixture;
const server=await createServer({root,server:{host:"127.0.0.1",port:0,strictPort:true},plugins:[{
 name:"spec081-cad-engine-fixture",
 resolveId(id){if(id===fixture)return resolved},
 load(id){if(id===resolved)return `
 import React from "react";
 import {createRoot} from "react-dom/client";
 import CadEnginePanel from "/src/desktop/CadEnginePanel.tsx";
 createRoot(document.getElementById("app")).render(React.createElement(CadEnginePanel,{handle:"fixture-handle",asset:"fixture-dwg",revision:"7",layer:"fixture-layer",sourceEpsg:4326,onChanged:async()=>{window.__changed++}}));
 `},
 configureServer(vite){vite.middlewares.use("/__spec081_cad",async(_req,res,next)=>{
  try{
   const html=await vite.transformIndexHtml("/__spec081_cad",'<html lang="vi"><head><meta charset="utf-8"><style>*{box-sizing:border-box}body{font:14px system-ui}dialog{width:min(1200px,96vw);max-height:96vh;overflow:auto}.studio-cad-body{display:grid;grid-template-columns:180px minmax(0,1fr) 290px;gap:12px}.studio-cad-model{display:block;height:300px}.studio-ribbon{display:flex;gap:8px}.studio-survey-control label{display:block}.studio-survey-control input{max-width:100%}button{margin:2px}</style></head><body><div id="app"></div><script type="module" src="/@id/'+fixture+'"></script></body></html>');
   res.setHeader("Content-Type","text/html; charset=utf-8");res.end(html);
  }catch(e){next(e)}
 })}
}]});
await server.listen();
const browser=await chromium.launch({headless:true,args:["--no-sandbox"]});
try{
 const page=await browser.newPage({viewport:{width:1440,height:960}});
 const errors=[];page.on("pageerror",e=>errors.push(e.message));
 await page.addInitScript(()=>{
  window.__calls=[];window.__changed=0;
  const entities=[{handle:"A1",type:"LINE",layer:"survey"}],sha="a".repeat(64);
  const png=Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aLZsAAAAASUVORK5CYII="),c=>c.charCodeAt(0));
  window.__TAURI__={core:{invoke:async(command,args)=>{
   window.__calls.push({command,args});
   switch(command){
    case "native_cad_engine_navigation":return {undo:false,redo:false,position:0,length:1,commands:0,limit:64};
    case "native_cad_engine_entities":return {sha256:sha,entities};
    case "native_cad_engine_capture":return {sha256:sha,entities:[{...entities[0],bounds:[1,1,5,5]}],png,width:100,height:50,pixel_to_world:[2,0,0,-2,100,200],renderer:"cpu",gpu_fallback:false,gpu_software:false,reused:true,render_ms:4,request_ms:5};
    case "native_cad_engine_batch":return {id:"fixture-new-version"};
    default:throw Error("Unexpected fixture command: "+command);
   }
  }}};
 });
 const address=server.httpServer.address();
 assert.equal(typeof address,"object");
 await page.goto("http://127.0.0.1:"+address.port+"/__spec081_cad");
 await page.getByRole("button",{name:"Mở không gian biên tập CAD",exact:true}).click();
 page.once("dialog",d=>d.accept());
 await page.getByRole("button",{name:"Đọc entity",exact:true}).click();
 await page.getByText("Handle: A1",{exact:false}).waitFor();
 const input=page.getByRole("textbox",{name:"Nhập lệnh CAD"});
 const submit=async(value)=>{await input.fill(value);await page.getByRole("button",{name:"Nhập lệnh",exact:true}).click()};
 await submit("MOVE 0 0");
 await page.getByRole("alert").waitFor();
 await submit("MOVE 3 4");
 await page.getByText("A1 · MOVE 3 4",{exact:true}).waitFor();
 await page.getByRole("button",{name:"Thêm Undo",exact:true}).click();
 await page.getByRole("button",{name:"Thêm Redo",exact:true}).click();
 await page.getByText("Lịch sử dự kiến: 1/1 · 3/64 lệnh (chưa ghi).",{exact:true}).waitFor();
 assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.command==="native_cad_engine_batch").length),0);
 const batch=page.getByRole("button",{name:"Chạy chuỗi native (3/16)",exact:true});
 page.once("dialog",d=>d.dismiss());await batch.click();
 assert.equal(await page.evaluate(()=>window.__calls.filter(c=>c.command==="native_cad_engine_batch").length),0);
 await page.getByRole("button",{name:"Render Model",exact:true}).click();
 const svg=page.getByRole("application",{name:"OpenVietCAD native render"});await svg.waitFor();
 await submit("DIST");
 const a=await svg.evaluate(node=>{const p=new DOMPoint(10,10).matrixTransform(node.getScreenCTM());return {x:p.x,y:p.y}});
 const b=await svg.evaluate(node=>{const p=new DOMPoint(13,14).matrixTransform(node.getScreenCTM());return {x:p.x,y:p.y}});
 await page.mouse.click(a.x,a.y);await page.mouse.click(b.x,b.y);
 await page.getByText("Khoảng cách A–B:",{exact:true}).waitFor();
 const measured=await page.locator(".studio-cad-canvas").innerText();
 assert.match(measured,/đơn vị bản vẽ/);
 await svg.focus();await page.keyboard.press("Escape");
 assert.equal(await page.getByText("Khoảng cách A–B:",{exact:true}).count(),0);
 await svg.focus();await page.keyboard.down("Space");await page.mouse.move(a.x,a.y);await page.mouse.down();await page.mouse.move(a.x+30,a.y+15,{steps:4});await page.mouse.up();await page.keyboard.up("Space");
 await page.waitForFunction(()=>window.__calls.some(c=>c.command==="native_cad_engine_capture"&&Array.isArray(c.args.bounds)));
 page.once("dialog",d=>d.accept());await batch.click();
 await page.waitForFunction(()=>window.__changed===1);
 const writes=await page.evaluate(()=>window.__calls.filter(c=>c.command==="native_cad_engine_batch"));
 assert.equal(writes.length,1);assert.deepEqual(writes[0].args.steps,[{type:"transform",entity:"A1",edit:{type:"move",dx:3,dy:4}},{type:"undo"},{type:"redo"}]);
 assert.equal(writes[0].args.expected,"7");assert.equal(writes[0].args.sha256,"a".repeat(64));
 assert.deepEqual(errors,[]);
 console.log("PASS SPEC081 CAD UI: typed command validation, history preview, cancel/confirm writes, native-coordinate measure and Space-pan (synthetic IPC)");
}finally{await browser.close();await server.close();}
