import {defineConfig,normalizePath} from "vite";
import tailwindcss from "@tailwindcss/vite";
import {cpSync,mkdirSync,existsSync,readFileSync,realpathSync,writeFileSync} from "node:fs";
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
}else{
mkdirSync(target,{recursive:true});
writeFileSync(join(target,"index.js"),cspCompatibleCesium(readFileSync(join(source,"index.js")),version));
for(const name of ["Assets","Workers","Widgets","ThirdParty"])cpSync(join(source,name),join(target,name),{recursive:true});
for(const name of ["LICENSE.md","CONTRIBUTORS.md"])cpSync(join(pkg,name),join(target,name));

const hdfLicense=fileURLToPath(new URL("./node_modules/h5wasm/LICENSE.txt",import.meta.url));
mkdirSync(fileURLToPath(new URL("./public/licenses/",import.meta.url)),{recursive:true});
cpSync(hdfLicense,fileURLToPath(new URL("./public/licenses/h5wasm.txt",import.meta.url)));
}
// Package the pinned Emscripten module and its sibling WASM with fixed names.
const nativeWebGpu=process.env.VITE_OVG_NATIVE_WEBGPU==="1";
if(nativeWebGpu){
 const pkg=fileURLToPath(new URL("./node_modules/@maplibre/native-ffi-webgpu-wasm32/",import.meta.url));
 const dir=fileURLToPath(new URL("./public/native-maplibre/",import.meta.url));
 mkdirSync(dir,{recursive:true});
 for(const name of ["maplibre_native_ffi.mjs","maplibre_native_ffi.wasm"]){
  if(!existsSync(join(pkg,name)))throw Error("Missing locked MapLibre Native WebGPU asset: "+name);
  cpSync(join(pkg,name),join(dir,name));
 }
 for(const name of ["licenses","sbom"])if(existsSync(join(pkg,name)))cpSync(join(pkg,name),join(dir,name),{recursive:true});
}
const retired=fileURLToPath(new URL("../web/",import.meta.url));
const port=process.env.OPENVIETGIS_API_PROXY_PORT??"8000";
 if(!/^\d{1,5}$/.test(port)||Number(port)<1||Number(port)>65535)throw Error("Invalid loopback API port");
 const proxy={"/api":{target:"http://127.0.0.1:"+Number(port),changeOrigin:false}};
const canonical=(relative:string)=>normalizePath(realpathSync(fileURLToPath(new URL(relative,import.meta.url))));
export default defineConfig({resolve:{alias:{react:canonical("./node_modules/react/"),"react-dom":canonical("./node_modules/react-dom/"),"react-router-dom":canonical("./node_modules/react-router-dom/"),"@openvietgis/client-sdk":canonical("../../packages/client-sdk/src/index.ts")}},worker:{format:"es"},build:{manifest:true,rollupOptions:{output:{chunkFileNames:chunk=>chunk.name==='studio-contract'?'assets/shared-studio-contract-[hash].js':'assets/[name]-[hash].js'}}},server:{proxy,...(nativeWebGpu?{headers:{"Cross-Origin-Opener-Policy":"same-origin","Cross-Origin-Embedder-Policy":"require-corp"}}:{})},preview:{proxy,...(nativeWebGpu?{headers:{"Cross-Origin-Opener-Policy":"same-origin","Cross-Origin-Embedder-Policy":"require-corp"}}:{})},
 plugins:[tailwindcss(),{name:"canonical-frontend-boundary",load(id){
  if(id.split("?")[0].startsWith(retired))throw new Error("Retired frontend dependency: "+id);
 }}]
 });