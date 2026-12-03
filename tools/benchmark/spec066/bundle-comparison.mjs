// Usage: node tools/benchmark/spec066/bundle-comparison.mjs BASE_DIST CANDIDATE_DIST
import fs from "node:fs";
import zlib from "node:zlib";
import {offlineAssets} from "../../../apps/web-next/scripts/offline-assets.mjs";
function measure(root,mode) {
 const m=JSON.parse(fs.readFileSync(root+"/.vite/manifest.json"));
 const entries=Object.keys(m).filter(k=>m[k].isEntry);
 if(entries.length!==1)throw Error("Expected a single application entry in "+root);
 const files=new Set(),seen=new Set();
 function visit(k){if(seen.has(k))return;seen.add(k);const x=m[k];for(const f of [x.file,...(x.css??[]),...(x.assets??[])])files.add(f);for(const i of x.imports??[])visit(i)}
 visit(entries[0]);
 // LandingPage is currently static in the unified router. Include its closure
 // if it becomes a lazy chunk, and retain the historical candidate measurement.
 for(const key of ["src/SessionEntry.tsx","src/LandingPage.tsx"]){
   if(Object.hasOwn(m,key))visit(key);
 }
 function size(list){let raw=0,gzip=0;for(const f of list){const b=fs.readFileSync(root+"/"+f);raw+=b.length;gzip+=zlib.gzipSync(b).length}return {assets:list.length,rawBytes:raw,gzipBytes:gzip}}
 const historicalShell=mode==="baseline"&&fs.existsSync(root+"/offline-shell-sw.js")
   ?fs.readFileSync(root+"/offline-shell-sw.js","utf8").match(/^const STATIC = new Set\((\[.*\])\);$/m):null;
 const precache=mode==="candidate"?offlineAssets(m).map(p=>p.slice(1)):
   historicalShell?JSON.parse(historicalShell[1]).filter(p=>p.startsWith("/assets/")).map(p=>p.slice(1)):
   fs.readdirSync(root+"/assets").map(p=>"assets/"+p);
 return {landingStaticClosure:size([...files]),offlinePrecache:size(precache)};
}
if(process.argv.length!==4)throw Error("Expected baseline and candidate dist directories");
console.log(JSON.stringify({baseline:measure(process.argv[2],"baseline"),candidate:measure(process.argv[3],"candidate"),method:"Vite manifest static dependency closure and Node gzip per file; references, not actual network transfer; excludes HTML/public/provider/API payloads.",node:process.version},null,2));
