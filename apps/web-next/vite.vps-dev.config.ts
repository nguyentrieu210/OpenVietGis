import {defineConfig,mergeConfig,normalizePath,type Plugin} from "vite";
import react from "@vitejs/plugin-react";
import {readFileSync,existsSync,realpathSync} from "node:fs";
import {fileURLToPath} from "node:url";
import {resolve,dirname} from "node:path";
import baseConfig from "./vite.config.ts";

const host="openvietgis.cloud";
const root=dirname(fileURLToPath(import.meta.url));
const repo=resolve(root,"../..");
const lab=resolve(repo,"apps/frontend-lab");
const port=18584;
const cacheDir=process.env.OVG_VPS_DEV_CACHE??resolve(repo,"node_modules/.vite-vps-dev");
const allowedSource=[root,lab,resolve(repo,"packages"),resolve(repo,"modules"),resolve(repo,"node_modules"),cacheDir];
if(existsSync(cacheDir))allowedSource.push(realpathSync(cacheDir));
const isAllowedSource=(path:string)=>allowedSource.some(dir=>path===dir||path.startsWith(dir+"/"));

const brandTypes:Record<string,string>={".svg":"image/svg+xml",".ico":"image/x-icon",".png":"image/png",".webmanifest":"application/manifest+json"};
function isApplicationDocument(url:URL){
 const path=url.pathname.replace(/\/$/,"")||"/";
 // Every application document enters the same SPEC 084 Router. Static popout
 // documents, worker/asset requests and the API are not application routes.
 if(path==="/popout.html")return false;
 return path==="/index.html"||path.endsWith(".html")||!path.split("/").at(-1)?.includes(".");
}
function publicShell():Plugin{
 return {
  name:"ovg-vps-source-unified-shell",
  apply:"serve",
  configureServer(server){
   server.middlewares.use(async(req,res,next)=>{
    if(req.method!=="GET"&&req.method!=="HEAD")return next();
    const url=new URL(req.url??"/","http://localhost");
    // An unavailable protected file must be a denial, not an SPA fallback.
    // Vite's fs.allow/deny and the OS sandbox remain the authoritative checks.
    let pathname:string;
    try{pathname=decodeURIComponent(url.pathname)}catch{res.statusCode=400;res.end();return;}
    const sensitive=/(?:^|\/)(?:\.git|\.env[^/]*|\.npmrc|\.ssh)(?:\/|$)|\.(?:pem|key|p12|pfx|sqlite[^/]*|db|log)$/i;
    if(sensitive.test(pathname)||(pathname.startsWith("/@fs/")&&!isAllowedSource(resolve("/",pathname.slice(5))))){
     res.statusCode=403;res.end("Forbidden");return;
    }

    if(url.pathname.startsWith("/ovg084/brand/")){
     const file=url.pathname.slice("/ovg084/brand/".length);
     if(!/^[a-zA-Z0-9_-]+\.(svg|png|ico|webmanifest)$/.test(file)){res.statusCode=404;res.end();return;}
     const source=resolve(lab,"public/brand",file);
     if(!existsSync(source)){res.statusCode=404;res.end();return;}
     const extension=file.slice(file.lastIndexOf("."));
     res.setHeader("Content-Type",brandTypes[extension]??"application/octet-stream");
     res.setHeader("Cache-Control","no-store");
     res.end(req.method==="HEAD"?undefined:readFileSync(source));
     return;
    }
    if(!isApplicationDocument(url)||!String(req.headers.accept??"").includes("text/html"))return next();
    try{
     const entry="/@fs"+normalizePath(resolve(lab,"src/main.tsx"));
     const html=readFileSync(resolve(lab,"index.html"),"utf8")
      .replaceAll('href="/brand/','href="/ovg084/brand/')
      .replace('href="/src/assets/brand-mark.svg"','href="/ovg084/brand/ovg-mark.svg"')
      .replace('src="/src/main.tsx"','src="'+entry+'"');
     const body=await server.transformIndexHtml(url.pathname,html,req.url);
     res.statusCode=200;
     res.setHeader("Content-Type","text/html; charset=utf-8");
     res.setHeader("Cache-Control","no-store");
     res.end(req.method==="HEAD"?undefined:body);
    }catch(error){next(error);}
   });
  }
 };
}

export default defineConfig(env=>mergeConfig(baseConfig(env),{
 root,base:"/",appType:"custom",
 cacheDir,
 plugins:[react(),publicShell()],
 server:{
  host:"127.0.0.1",port,strictPort:true,
  allowedHosts:[host],
  cors:false,
  ws:{protocol:"wss",host,clientPort:443,path:"/__ovg_hmr"},
  fs:{
   strict:true,
   allow:allowedSource,
   deny:["**/.env*","**/.git","**/.git/**","**/*.{crt,pem,key,p12,pfx}","**/*.sqlite*","**/*.db","**/*.log","**/.npmrc","**/.ssh/**"]
  }
 }
}));
