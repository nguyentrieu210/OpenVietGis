import {defineConfig,loadEnv,normalizePath,type ConfigEnv,type Plugin,type UserConfig} from "vite";
import tailwindcss from "@tailwindcss/vite";
import {cpSync,mkdirSync,existsSync,readFileSync,readdirSync,realpathSync,writeFileSync} from "node:fs";
import {fileURLToPath} from "node:url";
import {join} from "node:path";
import {cspCompatibleCesium,CESIUM_RUNTIME_VERSION} from "./scripts/cesium-csp-runtime.mjs";
const pkg=fileURLToPath(new URL("../../packages/spatial-workspace/node_modules/cesium/",import.meta.url));
const source=join(pkg,"Build/Cesium");
const version=JSON.parse(readFileSync(join(pkg,"package.json"),"utf8")).version;
if(version!==CESIUM_RUNTIME_VERSION)throw Error("Update the reviewed Cesium version and its runtime path together.");
const target=fileURLToPath(new URL("./public/cesium/"+version+"/",import.meta.url));
// Use the pinned, prebuilt ESM distribution. Avoid re-bundling the 3D engine.
if(!existsSync(join(source,"index.js")))throw Error("Install the locked Cesium package first.");
const prepared=process.env.OVG_VPS_DEV_ASSETS_READY==="1";
if(prepared){
 const required=["index.js","Assets","Workers","Widgets","ThirdParty","LICENSE.md","CONTRIBUTORS.md"];
 if(required.some(name=>!existsSync(join(target,name)))||!existsSync(fileURLToPath(new URL("./public/licenses/h5wasm.txt",import.meta.url))))throw Error("VPS runtime assets are not prepared; run the documented preparation step.");
}else if(!process.env.VITEST){
mkdirSync(target,{recursive:true});
writeFileSync(join(target,"index.js"),cspCompatibleCesium(readFileSync(join(source,"index.js")),version));
for(const name of ["Assets","Workers","Widgets","ThirdParty"])cpSync(join(source,name),join(target,name),{recursive:true});
for(const name of ["LICENSE.md","CONTRIBUTORS.md"])cpSync(join(pkg,name),join(target,name));

const hdfLicense=fileURLToPath(new URL("./node_modules/h5wasm/LICENSE.txt",import.meta.url));
mkdirSync(fileURLToPath(new URL("./public/licenses/",import.meta.url)),{recursive:true});
cpSync(hdfLicense,fileURLToPath(new URL("./public/licenses/h5wasm.txt",import.meta.url)));
}
const nativeWebGpuHeaders={
 "Cross-Origin-Opener-Policy":"same-origin",
 "Cross-Origin-Embedder-Policy":"require-corp",
};
// Preserve the fixed module/WASM sibling paths without writing assets into public/.
function nativeWebGpuAssets(): Plugin {
 const pkg=fileURLToPath(new URL("./node_modules/@maplibre/native-ffi-webgpu-wasm32/",import.meta.url));
 const mime={
  "maplibre_native_ffi.mjs":"text/javascript",
  "maplibre_native_ffi.wasm":"application/wasm",
 };
 const runtime=Object.keys(mime) as (keyof typeof mime)[];
 for(const name of runtime){
  if(!existsSync(join(pkg,name)))throw Error("Missing locked MapLibre Native WebGPU asset: "+name);
 }
 const prefix="native-maplibre/";
 return {
  name:"maplibre-native-webgpu-assets",
  configureServer(server){
   server.middlewares.use((request,response,next)=>{
    if(request.method!=="GET"&&request.method!=="HEAD")return next();
    const url=request.url?.split("?",1)[0];
    const name=runtime.find(file=>url===server.config.base+prefix+file);
    if(!name)return next();
    for(const [header,value] of Object.entries(nativeWebGpuHeaders))response.setHeader(header,value);
    response.setHeader("Content-Type",mime[name]);
    response.end(request.method==="HEAD"?undefined:readFileSync(join(pkg,name)));
   });
  },
  generateBundle(){
   const files=[...runtime,"LICENSE"];
   for(const dir of ["licenses","sbom"]){
    for(const entry of readdirSync(join(pkg,dir),{withFileTypes:true})){
     if(entry.isFile())files.push(dir+"/"+entry.name);
    }
   }
   for(const name of files){
    this.emitFile({type:"asset",fileName:prefix+name,source:readFileSync(join(pkg,name))});
   }
  },
 };
}
const retired=fileURLToPath(new URL("../web/",import.meta.url));
const port=process.env.OPENVIETGIS_API_PROXY_PORT??"8000";
 if(!/^\d{1,5}$/.test(port)||Number(port)<1||Number(port)>65535)throw Error("Invalid loopback API port");
 const proxy={"/api":{target:"http://127.0.0.1:"+Number(port),changeOrigin:false}};
const canonical=(relative:string)=>normalizePath(realpathSync(fileURLToPath(new URL(relative,import.meta.url))));
const featureRoot=fileURLToPath(new URL(".",import.meta.url));
const appRoot=fileURLToPath(new URL("../frontend/",import.meta.url));
const brandRoot=fileURLToPath(new URL("../frontend-lab/",import.meta.url));

// The landing's generated icons take precedence at the established /brand URLs.
// Keep the feature asset tree (including reviewed Cesium and plug-in downloads)
// in its existing location so both hosts ship the same public resources.
function landingBrand():Plugin {
 const dir=join(brandRoot,"public","brand");
 const types:Record<string,string>={ico:"image/x-icon",png:"image/png",svg:"image/svg+xml",webmanifest:"application/manifest+json"};
 const files=new Map(readdirSync(dir,{withFileTypes:true})
  .filter(entry=>entry.isFile()&&Object.hasOwn(types,entry.name.split(".").at(-1)!))
  .map(entry=>["brand/"+entry.name,entry.name] as const));
 return {
  name:"shared-landing-brand",
  configureServer(server){
   server.middlewares.use((req,res,next)=>{
    if(req.method!=="GET"&&req.method!=="HEAD")return next();
    const pathname=req.url?.split("?",1)[0];
    if(!pathname?.startsWith(server.config.base))return next();
    const name=files.get(pathname.slice(server.config.base.length));
    if(!name)return next();
    res.setHeader("Content-Type",types[name.split(".").at(-1)!]);
    res.end(req.method==="HEAD"?undefined:readFileSync(join(dir,name)));
   });
  },
  generateBundle(){
   for(const [fileName,name] of files)this.emitFile({type:"asset",fileName,source:readFileSync(join(dir,name))});
  }
 };
}

export function sharedFrontendConfig({mode}:ConfigEnv, outDir:string):UserConfig {
 const root=process.env.VITEST?featureRoot:appRoot;
 const nativeWebGpu=loadEnv(mode,featureRoot,"VITE_OVG_NATIVE_WEBGPU").VITE_OVG_NATIVE_WEBGPU==="1";
 const server={proxy,...(nativeWebGpu?{headers:nativeWebGpuHeaders}:{})};
 return {
  root,
  envDir:featureRoot,
  publicDir:join(featureRoot,"public"),
  base:process.env.VITE_OVG_PUBLIC_CUTOVER==="1"?"/ovg084/":"/",
  resolve:{alias:{
   react:canonical("./node_modules/react/"),
   "react-dom":canonical("./node_modules/react-dom/"),
   "react-router-dom":canonical("./node_modules/react-router-dom/"),
   "@openvietgis/client-sdk":canonical("../../packages/client-sdk/src/index.ts"),
  }},
  worker:{format:"es"},
  build:{outDir,emptyOutDir:true,manifest:true,rollupOptions:{output:{
   chunkFileNames:chunk=>chunk.name==="studio-contract"?"assets/shared-studio-contract-[hash].js":"assets/[name]-[hash].js",
  }}},
  server,
  preview:server,
  plugins:[tailwindcss(),landingBrand(),...(nativeWebGpu?[nativeWebGpuAssets()]:[]),{
   name:"canonical-frontend-boundary",
   load(id){
    if(id.split("?")[0].startsWith(retired))throw new Error("Retired frontend dependency: "+id);
   }
  }]
 };
}

export default defineConfig(env=>sharedFrontendConfig(env,join(featureRoot,"dist")));
