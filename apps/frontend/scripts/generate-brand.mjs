// Generate browser and app icon sizes from the single original SVG mark.
import {readFile,writeFile,mkdir} from "node:fs/promises";
import {existsSync} from "node:fs";
import {fileURLToPath} from "node:url";
import {chromium} from "@playwright/test";
const source=new URL("../src/assets/brand-mark.svg",import.meta.url);
const dest=new URL("../public/brand/",import.meta.url);
const svg=await readFile(source,"utf8");
await mkdir(dest,{recursive:true});
const chrome="C:/Program Files/Google/Chrome/Application/chrome.exe";
const executablePath=process.env.CHROME_PATH||(process.platform==="win32"&&existsSync(chrome)?chrome:undefined);
const browser=await chromium.launch({headless:true,...(executablePath?{executablePath}:{})});
const sizes=[16,32,48,64,180,192,512];
const buffers=new Map();
try{
 for(const size of sizes){
   const page=await browser.newPage({viewport:{width:size,height:size},deviceScaleFactor:1});
   await page.setContent('<html><body style="margin:0;background:transparent"><div style="width:'+size+'px;height:'+size+'px">'+svg.replace('<svg ','<svg width="'+size+'" height="'+size+'" ')+'</div></body></html>');
   const png=await page.screenshot({omitBackground:true});
   buffers.set(size,png);
   await writeFile(new URL("ovg-icon-"+size+".png",dest),png);
   await page.close();
 }
}finally{await browser.close();}
const icoSizes=[16,32,48,64];
const header=Buffer.alloc(6+16*icoSizes.length);
header.writeUInt16LE(1,2);header.writeUInt16LE(icoSizes.length,4);
let offset=header.length;
for(const [i,size] of icoSizes.entries()){
 const png=buffers.get(size),p=6+i*16;
 header[p]=size;header[p+1]=size;
 header.writeUInt16LE(1,p+4);header.writeUInt16LE(32,p+6);
 header.writeUInt32LE(png.length,p+8);header.writeUInt32LE(offset,p+12);
 offset+=png.length;
}
await writeFile(new URL("favicon.ico",dest),Buffer.concat([header,...icoSizes.map(s=>buffers.get(s))]));
await writeFile(new URL("ovg-mark.svg",dest),svg);
const mark=svg.replace(/^\s*<svg[^>]*>/,"").replace(/<\/svg>\s*$/,"").replace(/<title>[^<]*<\/title>/,"").replace(/^\s*\r?\n/gm,"").trim();
for(const [mode,ink] of [["light","#1D2129"],["dark","#F6F6F6"]]){
 const wordmark='<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 290 64" role="img" aria-label="OpenVietGIS"><g>'+mark+'</g><text x="76" y="42" font-family="Inter,Arial,sans-serif" font-size="29" font-weight="700" letter-spacing="-.7" fill="'+ink+'">OpenViet<tspan fill="#165DFF">GIS</tspan></text></svg>\n';
 await writeFile(new URL("ovg-logo-"+mode+".svg",dest),wordmark);
}
const manifest={name:"OpenVietGIS Frontend Lab",short_name:"OpenVietGIS",start_url:"../app",scope:"../",display:"standalone",background_color:"#FFFFFF",theme_color:"#165DFF",icons:[192,512].map(size=>({src:"ovg-icon-"+size+".png",sizes:size+"x"+size,type:"image/png",purpose:"any"}))};
await writeFile(new URL("manifest.webmanifest",dest),JSON.stringify(manifest,null,2)+"\n");
console.log("Generated original SVG, light/dark wordmarks, "+sizes.join("/")+"px PNG icons, multi-size ICO and web manifest.");
