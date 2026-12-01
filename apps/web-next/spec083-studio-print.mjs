// Called by the desktop QGIS round-trip test after reopening the edited GeoPackage.
import assert from "node:assert/strict";
import {readFile,writeFile} from "node:fs/promises";
import {join} from "node:path";
import {chromium} from "@playwright/test";
import {preview} from "vite";

const directory=process.argv[2];
const source=JSON.parse(await readFile(join(directory,"print-source.json"),"utf8"));
const server=await preview({preview:{host:"127.0.0.1",port:0}});
const browser=await chromium.launch({args:["--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
try{
 const page=await browser.newPage({viewport:{width:1440,height:900}});
 const errors=[];
 page.on("pageerror",e=>errors.push(e.message));
 const messages=[];
 page.on("console",m=>{if(m.type()==="error")messages.push(m.text())});
 page.on("requestfailed",r=>messages.push(r.url()+" "+r.failure()?.errorText));
 await page.addInitScript(s=>{
  window.__TAURI__={core:{invoke:async(command,args)=>{
   switch(command){
    case "desktop_capabilities":return {protocol_version:1,standalone:true,managed:false,cloud:false,local_tiles:true,transform:true,local_edit:true,viewport:true};
    case "desktop_list":return [{id:s.root.id}];
    case "desktop_open":return s.root;
    case "desktop_open_layer":return s.opened;
    case "desktop_list_layers":return [s.layer];
    case "desktop_connected_status":return {managed:false,cloud:false,standalone_fallback:true,reason:"offline",plugin_catalog:"local"};
    case "desktop_project_state":return {version:1,revision:1,active:s.layer.id,view:{lon:105.75,lat:10.625,zoom:7,bearing:0,pitch:0},layers:[{id:s.layer.id,visible:true,style:{color:"#1976a3",opacity:.25,size:7}}]};
    case "desktop_viewport":{
      if(args.handle!==s.opened.handle)throw Error("Unexpected viewport handle");
      return Array.from(new TextEncoder().encode(JSON.stringify(s.viewport)));
    }
    case "desktop_attributes":return s.attributes;
    case "desktop_photo_previews":return [];
    case "desktop_photo_dataset":case "desktop_close":return null;
    case "desktop_export_layout_pdf":window.printRequest=args;return true;
    default:throw Error("Unexpected IPC: "+command);
   }
  }}};
 },source);
 await page.goto("http://127.0.0.1:"+server.httpServer.address().port+"/");
 await page.locator(".studio-recent button").first().click();
 await page.getByText("Dữ liệu cục bộ · EPSG:4326",{exact:true}).first().waitFor();
 await page.getByRole("button",{name:"In & xuất bản",exact:true}).click();
 const panel=page.getByRole("region",{name:"In bản đồ GeoPackage"});
 await panel.getByLabel("Tiêu đề bản đồ").fill("Điểm khảo sát sau biên tập");
 assert.equal(await panel.getByLabel("Lưới kinh vĩ tuyến").isChecked(),true);
 await page.evaluate(()=>{
  const node=document.querySelector(".ovg-local-status");
  window.printStatus=[];
  new MutationObserver(()=>window.printStatus.push(node.innerText)).observe(node,{subtree:true,childList:true,characterData:true});
 });
 for(const orientation of ["landscape","portrait"]){
  await panel.getByLabel("A4 dọc").setChecked(orientation==="portrait");
  await page.evaluate(()=>{window.printRequest=undefined});
  const print=panel.getByRole("button",{name:"Xuất PDF A4"});
  await print.click();
  try{await page.waitForFunction(()=>!!window.printRequest,null,{timeout:12500});}
  catch(e){throw Error(JSON.stringify({orientation,messages,errors,status:await page.evaluate(()=>window.printStatus)}),{cause:e});}
  const request=await page.evaluate(()=>window.printRequest);
  assert.equal(request.handle,source.opened.handle);
  assert.deepEqual(request.layers,[[source.opened.handle,source.viewport.generation]]);
  // Check the printed pixels against an independent Web Mercator calculation.
  // The fixture contains the edited point, its unchanged neighbour and no basemap.
  const marks=await page.evaluate(async coordinates=>{
   const jpeg=new Blob([new Uint8Array(window.printRequest.jpeg)],{type:"image/jpeg"});
   const image=await createImageBitmap(jpeg);
   const sheet=document.createElement("canvas");sheet.width=image.width;sheet.height=image.height;
   const context=sheet.getContext("2d");context.drawImage(image,0,0);image.close();
   const viewport=document.querySelector(".studio-document-body:not([hidden]) canvas.maplibregl-canvas");
   const scale=Math.min((sheet.width-120)/viewport.clientWidth,(sheet.height-360)/viewport.clientHeight);
   const frameWidth=viewport.clientWidth*scale,frameHeight=viewport.clientHeight*scale;
   const world=512*2**7,mercatorY=lat=>Math.log(Math.tan(Math.PI/4+lat*Math.PI/360));
   return coordinates.map(([lon,lat])=>{
    const x=Math.round(sheet.width/2+(lon-105.75)/360*world*scale);
    const y=Math.round(140+frameHeight/2-(mercatorY(lat)-mercatorY(10.625))/(2*Math.PI)*world*scale);
    if(Math.abs(x-sheet.width/2)>=frameWidth/2||y<140||y>140+frameHeight)return false;
    const pixels=context.getImageData(x-3,y-3,7,7).data;
    for(let i=0;i<pixels.length;i+=4)if(pixels[i]<80&&pixels[i+1]>pixels[i]+45&&pixels[i+2]>pixels[i]+70)return true;
    return false;
   });
  },[[106.5,11.25],[105,10],[106,11]]);
  assert.deepEqual(marks,[true,true,false],orientation+" edited, control and former point positions");
  await writeFile(join(directory,orientation+".json"),JSON.stringify(request),{flag:"wx"});
 }
 assert.deepEqual(errors,[]);
}finally{
 await browser.close();server.httpServer.close();server.httpServer.closeAllConnections?.();server.httpServer.unref();
}
