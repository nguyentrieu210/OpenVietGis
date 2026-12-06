import assert from "node:assert/strict";
import test from "node:test";
import {MARKERS,FILL_PATTERNS,LINE_DASHES,dashArray,isMarker,isFillPattern,isLineDash,markerImageId,patternImageId,countImageId,parseSymbolImageId,patternPixels,markerSvg,installSymbolImages} from "./symbols.ts";

test("marker catalogue uses only absolute M/L/H/V/C/Z inside the 24-unit box",()=>{
 assert.ok(Object.keys(MARKERS).length>=15);
 for(const [id,m] of Object.entries(MARKERS)){
  assert.match(id,/^[a-z-]{1,32}$/);assert.ok(m.label&&m.parts.length);
  for(const [mode,d] of m.parts){
   assert.ok(["f","h","s"].includes(mode));
   assert.match(d,/^M[0-9MLHVCZ. ]+$/,id);
   for(const n of d.match(/[0-9.]+/g))assert.ok(Number(n)>=0&&Number(n)<=24,id+" "+n);
  }
 }
 for(const id of ["survey-control","benchmark","boundary-mark","parcel-corner","gnss","traverse"])assert.ok(isMarker(id),id);
 assert.equal(isMarker("__proto__"),false);assert.equal(isFillPattern("toString"),false);assert.equal(isLineDash("constructor"),false);
});

test("image ids round-trip and reject anything else",()=>{
 assert.equal(markerImageId("boundary-mark","#AA0011"),"ovg-marker/boundary-mark/aa0011");
 assert.deepEqual(parseSymbolImageId("ovg-marker/boundary-mark/aa0011"),{kind:"marker",marker:"boundary-mark",color:"#aa0011"});
 assert.deepEqual(parseSymbolImageId(patternImageId("diagonal-cross","#00ff00")),{kind:"fill",pattern:"diagonal-cross",color:"#00ff00"});
 assert.deepEqual(parseSymbolImageId(countImageId("1.2k")),{kind:"count",label:"1.2k"});
 for(const bad of ["ovg-marker/nope/000000","ovg-fill/solid/zzzzzz","ovg-marker/circle/000000/x","basemap","ovg-count/<b>","ovg-fill/__proto__/000000"])assert.equal(parseSymbolImageId(bad),null,bad);
 assert.equal(markerImageId("circle","red"),"ovg-marker/circle/000000");
});

test("hatch tiles are deterministic, tileable and in the symbol colour",()=>{
 const px=(p,x,y)=>p.data[(y*p.width+x)*4+3];
 const h=patternPixels("horizontal","#102030");
 assert.equal(h.width,8);assert.equal(h.height,8);assert.deepEqual([...h.data.slice(0,3)],[16,32,48]);
 assert.equal(px(h,0,3),255);assert.equal(px(h,5,3),255);assert.equal(px(h,0,0),0);
 const v=patternPixels("vertical","#000000");assert.equal(px(v,3,6),255);assert.equal(px(v,0,6),0);
 const up=patternPixels("diagonal-up","#000000"),down=patternPixels("diagonal-down","#000000");
 assert.notDeepEqual(up.data,down.data);
 // Each row has one solid diagonal pixel ("/" on x+y ≡ 3, "\\" on x−y ≡ 4, mod 8), so tiles join seamlessly.
 for(let y=0;y<8;y++){assert.equal(px(up,(11-y)%8,y),255);assert.equal(px(down,(y+4)%8,y),255)}
 assert.ok(patternPixels("none","#000000").data.every((b,i)=>i%4!==3||b===0));
 assert.ok(patternPixels("solid","#000000").data.every((b,i)=>i%4!==3||b===255));
 const dots=patternPixels("dots","#000000");assert.ok(px(dots,4,4)>200&&px(dots,0,0)===0);
 const hi=patternPixels("cross","#000000",2);assert.equal(hi.width,16);assert.equal(hi.pixelRatio,2);
 for(const p of Object.keys(FILL_PATTERNS))assert.equal(patternPixels(p,"#123456").data.length,256);
});

test("dash arrays are in line widths and solid is empty",()=>{
 assert.deepEqual(dashArray("solid"),[]);assert.deepEqual(dashArray(undefined),[]);assert.deepEqual(dashArray("dash-dot"),[4,2,1,2]);
 for(const d of Object.values(LINE_DASHES))assert.ok(d.dash.length%2===0&&d.dash.every(n=>n>0));
});

test("marker SVG is self-contained and carries its id",()=>{
 const svg=markerSvg("benchmark","#ff0000",32);
 assert.match(svg,/^<svg xmlns="http:\/\/www.w3.org\/2000\/svg" data-ovg-marker="benchmark" width="32"/);
 assert.match(svg,/stroke="#ff0000"/);assert.doesNotMatch(markerSvg("circle","javascript:x"),/javascript/);
});

test("resolver only builds OVG ids and never re-adds existing images",()=>{
 let resolver;const added=[];
 const map={setMissingStyleImageResolver:r=>{resolver=r},hasImage:id=>id==="ovg-fill/cross/000000",addImage:(id,img,o)=>added.push([id,img.width,o.pixelRatio])};
 installSymbolImages(map,1);
 resolver("ovg-fill/dots/ff0000");resolver("ovg-fill/cross/000000");resolver("some-basemap-icon");
 assert.deepEqual(added,[["ovg-fill/dots/ff0000",8,1]]);
});
