// Test the built static site and genuine MapLibre rendering on local synthetic data.
// Does not connect to production or submit credentials.
import {chromium} from "@playwright/test";
import assert from "node:assert/strict";
import {createServer} from "node:http";
import {readFile,stat} from "node:fs/promises";
import {resolve,extname} from "node:path";
import {fileURLToPath} from "node:url";
const root=fileURLToPath(new URL("./dist/",import.meta.url)).replace(/[\\/]$/,"");
const types={".html":"text/html",".js":"text/javascript",".mjs":"text/javascript",".css":"text/css",".svg":"image/svg+xml",".png":"image/png",".webp":"image/webp",".geojson":"application/geo+json"};
const server=createServer(async(req,res)=>{try{const u=new URL(req.url,"http://localhost");if(u.pathname.startsWith("/api/")){res.writeHead(401,{"Content-Type":"application/json"});return res.end("{}")}let p=resolve(root,"."+u.pathname);if(!p.startsWith(root+"/")&&p!==root){res.writeHead(403);return res.end()}if(!(await stat(p).catch(()=>null))?.isFile())p=resolve(root,"index.html");res.writeHead(200,{"Content-Type":types[extname(p)]||"application/octet-stream"});res.end(await readFile(p))}catch{res.writeHead(500);res.end()}});
await new Promise(r=>server.listen(0,"127.0.0.1",r));let browser;
try{
 browser=await chromium.launch({headless:true,args:["--no-sandbox","--disable-dev-shm-usage","--use-gl=angle","--use-angle=swiftshader","--enable-unsafe-swiftshader"]});
 for(const width of [320,390,768,1440,1920]){
  const p=await browser.newPage({viewport:{width,height:900},serviceWorkers:"block"}),errors=[],js=[];
  p.on("pageerror",e=>errors.push(e.message));p.on("request",r=>{if(r.url().endsWith(".js"))js.push(r.url())});
  await p.goto("http://127.0.0.1:"+server.address().port);await p.locator(".mf-hero").waitFor();await p.locator(".mf-hero-capture img").evaluate(i=>i.decode());
  assert.equal(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);assert.ok(!js.some(n=>/InteractiveCity|maplibre/i.test(n)));
  await p.getByRole("button",{name:"Thửa đất",exact:true}).click();assert.match(await p.locator(".mf-static-map img").getAttribute("src"),/parcel/);
  await p.getByRole("button",{name:"Địa hình",exact:true}).click();assert.match(await p.locator(".mf-static-map img").getAttribute("src"),/terrain/);
  if(width===1440){await p.getByRole("button",{name:/Khám phá 2D/}).click();await p.locator(".mf-live-map").waitFor();await p.waitForFunction(()=>!document.querySelector(".mf-live-tools button")?.disabled||document.querySelector(".mf-live-fallback"),{},{timeout:18000});assert.equal(await p.locator(".mf-live-fallback").count(),0);await p.getByRole("button",{name:"3D",exact:true}).click();assert.equal(await p.getByRole("button",{name:"3D",exact:true}).getAttribute("aria-pressed"),"true");await p.getByRole("button",{name:"2D",exact:true}).click();}
  assert.deepEqual(errors,[]);console.log("PASS",width,"responsive, static styles, deferred renderer",width===1440?"2D/3D":"");await p.close();
 }
}finally{await browser?.close();server.close()}
