import assert from "node:assert/strict";
import test from "node:test";
import {displayToCad,gisLayerReference,parseCadPlacement,rasterReference} from "@openvietgis/spatial-workspace/spatial-reference";
import {geographic3857,project3857,WEB_WORLD} from "@openvietgis/spatial-workspace/terrain";
import {planRasterUnderlay,rasterTilePath} from "./raster-underlay.ts";

const scope=Object.freeze({accountId:"acct-1",organizationId:"org-1",projectId:"prj-1"});
const T=project3857(105.85,21.03);
const meta=(over)=>({algorithm:"similarity-grid-2d-v1",crs_code:3857,units:"millimeter",origin_m:[10,20],translation:T,scale:1.0004,rotation_radians:.3,rmse_grid_m:.002,max_residual_grid_m:.004,survey_grade:false,...over});
const mm=parseCadPlacement(meta()),m=parseCadPlacement(meta({units:"meter",origin_m:[500,-300],scale:.97,rotation_radians:1.1}));
const record=(bounds=[105.8,21,105.9,21.1],maxzoom=18)=>({id:"r-1",name:"Ảnh",epsg:3857,bounds,maxzoom,created_at:"2026-12-01T00:00:00Z",byte_size:4096});
const raster=(bounds,maxzoom)=>{const r=record(bounds,maxzoom);return {reference:rasterReference(scope,r,{read:true}).reference,bounds:r.bounds,maxzoom:r.maxzoom}};
// 100 m square around the placement origin, as the viewer's SVG viewBox (y flipped).
const viewOf=(p,half)=>{const [cx,cy]=displayToCad(p,T);return {x:cx-half,y:-cy-half,w:2*half,h:2*half}};
const svgCorner=(p,X,Y)=>{const [x,y]=displayToCad(p,[X,Y]);return [x,-y]};
const apply=(t,i,j)=>{const [a,b,c,d,e,f]=t.transform.match(/^matrix\((.*)\)$/)[1].split(" ").map(Number);return [a*i+c*j+e,b*i+d*j+f]};
const near=(a,b,tol=1e-6)=>assert.ok(Math.abs(a-b)<=tol,`${a} vs ${b}`);

function checkTiles(p,r){
 assert.equal(r.ok,true);assert.ok(r.tiles.length>0);
 for(const t of r.tiles){
  const size=2*WEB_WORLD/2**t.z,minx=t.x*size-WEB_WORLD,maxy=WEB_WORLD-t.y*size;near(t.size,size);
  for(const [i,j] of [[0,0],[size,0],[0,size],[size,size]]){const [x,y]=apply(t,i,j),[ex,ey]=svgCorner(p,minx+i,maxy-j);near(x,ex);near(y,ey)}
  assert.ok(t.transform.match(/^matrix\((.*)\)$/)[1].split(" ").slice(0,4).every(v=>Math.abs(v)<=1100),"linear part is rotation/scale only");
 }
}

test("tile matrices map image corners onto the drawing (mm, rotated) and cover the view",()=>{
 const r=planRasterUnderlay(mm,viewOf(mm,50000),raster(),{pixelWidth:1000});
 checkTiles(mm,r);assert.equal(r.z,18);
 const size=2*WEB_WORLD/2**18,x=Math.floor((T[0]+WEB_WORLD)/size),y=Math.floor((WEB_WORLD-T[1])/size);
 assert.ok(r.tiles.some(t=>t.x===x&&t.y===y),"tile under the placement origin, row 0 at north");
 assert.ok(r.tiles.length<=64&&new Set(r.tiles.map(t=>t.x+"/"+t.y)).size===r.tiles.length);
});

test("metre units with rotation: linear part is R(θ)/(scale·unit) with the y flip",()=>{
 const r=planRasterUnderlay(m,viewOf(m,80),raster(),{pixelWidth:800});checkTiles(m,r);
 const [a,b,c,d]=r.tiles[0].transform.match(/^matrix\((.*)\)$/)[1].split(" ").map(Number),k=.97;
 near(a,Math.cos(1.1)/k,1e-9);near(b,Math.sin(1.1)/k,1e-9);near(c,-Math.sin(1.1)/k,1e-9);near(d,Math.cos(1.1)/k,1e-9);
});

test("zoom is clamped to maxzoom and to 20",()=>{
 assert.equal(planRasterUnderlay(mm,viewOf(mm,50000),raster(undefined,24),{pixelWidth:1e6,maxTiles:1e6}).z,20);
 assert.equal(planRasterUnderlay(mm,viewOf(mm,50000),raster(undefined,12),{pixelWidth:1e6}).z,12);
 assert.equal(planRasterUnderlay(m,viewOf(m,80),raster(undefined,24),{pixelWidth:2048}).z<=20,true);
});

test("tile cap lowers the zoom, and fails closed when impossible",()=>{
 const full=planRasterUnderlay(mm,viewOf(mm,50000),raster(undefined,20),{pixelWidth:4000});
 assert.equal(full.z,20);assert.ok(full.tiles.length>1);
 const capped=planRasterUnderlay(mm,viewOf(mm,50000),raster(undefined,20),{pixelWidth:4000,maxTiles:1});
 assert.equal(capped.ok,true);assert.equal(capped.tiles.length,1);assert.ok(capped.z<full.z);checkTiles(mm,capped);
 assert.ok(planRasterUnderlay(mm,viewOf(mm,5e6),raster(undefined,20),{pixelWidth:4000}).tiles.length<=64);
 assert.deepEqual(planRasterUnderlay(mm,viewOf(mm,50000),raster(),{pixelWidth:1000,maxTiles:0}),{ok:false,reason:"limit"});
 // A world-size tile in millimetres exceeds the contract's coordinate bound.
 assert.deepEqual(planRasterUnderlay(mm,viewOf(mm,50000),raster(undefined,0),{pixelWidth:1000}),{ok:false,reason:"limit"});
});

test("tiles stay within the raster bounds; outside bounds is refused",()=>{
 const [lon,lat]=geographic3857(...T),small=[lon-.0002,lat-.0002,lon+.0002,lat+.0002];
 const r=planRasterUnderlay(m,viewOf(m,2000),raster(small,20),{pixelWidth:1000});
 assert.equal(r.ok,true);const [x0,y0]=project3857(small[0],small[1]),[x1,y1]=project3857(small[2],small[3]);
 for(const t of r.tiles){const s=2*WEB_WORLD/2**t.z,minx=t.x*s-WEB_WORLD,maxy=WEB_WORLD-t.y*s;assert.ok(minx<x1&&minx+s>x0&&maxy>y0&&maxy-s<y1)}
 assert.deepEqual(planRasterUnderlay(mm,viewOf(mm,50000),raster([0,0,1,1]),{pixelWidth:1000}),{ok:false,reason:"outside"});
});

test("only a renderable raster reference with a placement is supported",()=>{
 const v=viewOf(mm,50000),ok=raster();
 const layerRef=gisLayerReference(scope,{id:"l",name:"l",organization_id:"org-1",project_id:"prj-1",source_id:"s",lifecycle:"active",layer_revision:1,
  source:{id:"s",lifecycle:"active",validation_state:"ready",stored_crs:{code:3857,unit:"metre"},content_revision:"c",schema_revision:"s"},capabilities:[{name:"render",available:true,actor_authorized:true},{name:"feature_read",available:true,actor_authorized:true}]}).reference;
 for(const [p,r,o] of [[null,ok,{pixelWidth:1000}],[mm,{...ok,reference:layerRef},{pixelWidth:1000}],[mm,{...ok,reference:{...ok.reference,capabilities:[]}},{pixelWidth:1000}],
  [mm,{...ok,bounds:[1,2,3]},{pixelWidth:1000}],[mm,ok,{pixelWidth:0}],[mm,ok,{pixelWidth:NaN}]])
  assert.deepEqual(planRasterUnderlay(p,v,r,o),{ok:false,reason:"unsupported"});
 assert.deepEqual(planRasterUnderlay(mm,{...v,w:0},ok,{pixelWidth:1000}),{ok:false,reason:"unsupported"});
});

test("tile path uses the existing route with encoded ids",()=>{
 assert.equal(rasterTilePath("o/1","p 2","r?3",{z:18,x:207,y:113}),"/organizations/o%2F1/projects/p%202/raster/layers/r%3F3/tiles/18/207/113.png");
});
