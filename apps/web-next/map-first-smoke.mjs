// Test actual product screenshots and absence of synthetic marketing assets.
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
  const qr=p.locator(".mf-hero-support img");await qr.evaluate(i=>i.decode());assert.ok(await qr.evaluate(i=>i.naturalWidth>0));assert.equal(await p.locator(".pub-donate-top-action").count(),1);assert.equal(await p.locator(".pub-donate-top").count(),0);assert.ok(await qr.evaluate(i=>i.getBoundingClientRect().bottom<=innerHeight));await p.locator(".pub-donate-top-action").click();await p.locator("dialog.qgis-donate-modal[open]").waitFor();await p.locator("dialog.qgis-donate-modal").getByRole("button",{name:"Đóng cửa sổ ủng hộ"}).click();const gallery=p.locator(".mf-real-gallery");assert.equal(await gallery.locator("figure").count(),2);for(const img of await gallery.locator("img").all()){await img.scrollIntoViewIfNeeded();await img.evaluate(i=>i.decode());assert.equal(await img.evaluate(i=>i.naturalWidth),1440)}
  assert.equal(await p.locator(".mf-showcase-frame,.mf-static-map,.mf-live-map,.map-showcase").count(),0);assert.equal(await p.locator("img[src*=city-],img[src*=workspace-demo]").count(),0);assert.equal(await p.getByRole("button",{name:/Khám phá 2D/}).count(),0);
  assert.deepEqual(errors,[]);console.log("PASS",width,"responsive, actual gallery, no synthetic demo");await p.close();
 }
}finally{await browser?.close();server.close()}
