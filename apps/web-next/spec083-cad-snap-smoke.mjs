import assert from "node:assert/strict";
import {chromium} from "@playwright/test";
import {createServer} from "vite";

// Mount the production component and typed transport. Only the native IPC
// backend is replaced. The fixture plugin is local to this test server.
const server = await createServer({
  server: {host: "127.0.0.1", port: 0},
  plugins: [{
    name: "cad-placement-fixture",
    resolveId(id) { if (id === "/cad-fixture.js") return "\0cad-fixture"; },
    load(id) {
      if (id === "\0cad-fixture") return `
        import {createElement} from 'react';
        import {createRoot} from 'react-dom/client';
        import Canvas from '/src/desktop/CadCanvasPanel.tsx';
        const root = createRoot(document.body.appendChild(document.createElement('main')));
        window.showRevision = revision => root.render(
          createElement(Canvas,{handle:'project',asset:{id:'drawing'},revision,onChanged:async()=>{}}));
        window.showRevision('revision-1');
      `;
    },
  }],
});
let browser;
try {
  await server.listen();
  browser = await chromium.launch({headless:true});
  const page = await browser.newPage({viewport:{width:900,height:900}});
  page.on("dialog", dialog => dialog.accept());
  await page.addInitScript(() => {
    const feature = (handle,type,coordinates) => ({
      type:"Feature",geometry:{type,coordinates},properties:{handle,entity:type,layer:"survey"},
    });
    window.__TAURI__ = {core:{invoke:async(command,args) => {
      if(command === "native_cad_canvas") {
        if (window.holdNextRead) await new Promise(resolve => {window.finishRead=resolve;});
        return {sha256:"a".repeat(64),features:[
        feature("A","Point",[105,10]),feature("B","LineString",[[105,11],[107,11]]),
        feature("C","LineString",[[106.5,10],[106.5,12]]),
      ]};}
      if(command === "native_cad_canvas_commit"){window.savedCad=args;return {}}
      throw Error(command);
    }}};
  });
  await page.route("**/cad-fixture.html", route => route.fulfill({
    contentType:"text/html",body:'<!doctype html><html><body><script type="module" src="/cad-fixture.js"></script></body></html>',
  }));
  await page.goto(server.resolvedUrls.local[0]+"cad-fixture.html");
  await page.getByText("Canvas CAD/GIS (DXF XY)",{exact:true}).click();
  await page.getByRole("button",{name:"Mở canvas WGS84"}).click();
  const entity=page.getByLabel("CAD entity");
  const placement=page.getByLabel("Bắt điểm");
  await entity.selectOption("A");
  const x=page.getByLabel("X longitude"),y=page.getByLabel("Y latitude");
  const line=page.locator("svg[aria-label='DXF coordinate editor'] g").nth(1).locator("line").first();
  async function place(mode,fraction,offset,expected){
    await placement.selectOption(mode);
    const target=await line.evaluate((el,t)=>{
      const x=el.x1.baseVal.value+(el.x2.baseVal.value-el.x1.baseVal.value)*t;
      const p=new DOMPoint(x,el.y1.baseVal.value).matrixTransform(el.getScreenCTM());
      return [p.x,p.y];
    },fraction);
    await page.mouse.click(target[0],target[1]+offset);
    assert.equal(await entity.inputValue(),"A");
    assert.ok(Math.abs(Number(await x.inputValue())-expected)<0.005);
    assert.equal(Number(await y.inputValue()),11);
  }
  await place("vertex",0,3,105);
  await place("midpoint",0.5,4,106);
  await page.setViewportSize({width:650,height:830});
  await place("edge",0.25,4,105.5);
  await place("intersection",0.75,3,106.5);
  await place("midpoint",0.5,18,106.5);
  assert.match(await page.getByRole("status").textContent(),/10 px/);
  await page.getByRole("button",{name:"Lưu phiên bản CAD mới"}).click();
  const saved=await page.evaluate(()=>window.savedCad);
  assert.equal(saved.entity,"A");
  assert.equal(saved.asset,"drawing");
  assert.equal(saved.expected,"revision-1");
  assert.equal(saved.sha256,"a".repeat(64));
  assert.deepEqual(saved.geometry,{type:"Point",coordinates:[106.5,11]});
  await page.evaluate(()=>{window.holdNextRead=true});
  const openCanvas=page.getByRole("button",{name:"Mở canvas WGS84"});
  await openCanvas.click();
  await page.waitForFunction(()=>typeof window.finishRead==="function");
  await page.evaluate(()=>window.showRevision("revision-2"));
  await page.waitForFunction(()=>!document.querySelector("details button").disabled);
  await page.evaluate(()=>{window.holdNextRead=false;window.finishRead()});
  await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
  assert.equal(await entity.count(),0,"A late read cannot reopen the previous revision");
  await openCanvas.click();await entity.waitFor();
  console.log("PASS DXF entity placement, four snap modes, CSS-pixel tolerance and pinned commit");
} finally {
  await browser?.close();
  await server.close();
}
