import {describe,it,expect} from "vitest";
import {fromArrayBuffer} from "geotiff";
import {writeFileSync} from "node:fs";
import {env} from "node:process";
import {encodeKrigingTiff,parseKrigingGrid} from "./plugin-kriging-raster";
const values=[-1.25,2.5,3.125,4.5,5.625,6.75],variance=[0,0.01,0.2,0.3,0.4,0.5];
const fixture={schema:"openvietgis.kriging.surface.v1",effect:"preview_only",method:"ordinary_kriging",crs:3857,grid:{width:3,height:2,bounds:[100,200,130,240],pixel_size:[10,20],row_order:"north_to_south",pixel_registration:"area",values,model_variance:variance}};
describe("bounded kriging raster export",()=>{
 it("preserves Float64 cells, EPSG, pixel-area origin and north-down orientation",async()=>{
  const grid=parseKrigingGrid(fixture)!;expect(grid).not.toBeNull();
  for(const band of ["prediction","variance"] as const){
   const bytes=encodeKrigingTiff(grid,band);
   const image=await (await fromArrayBuffer(bytes)).getImage();
   expect(image.getWidth()).toBe(3);expect(image.getHeight()).toBe(2);
   expect(image.getOrigin().slice(0,2)).toEqual([100,240]);
   expect(image.getResolution().slice(0,2)).toEqual([10,-20]);
   expect(image.getGeoKeys()?.ProjectedCSTypeGeoKey).toBe(3857);
   expect(image.getGeoKeys()?.GTRasterTypeGeoKey).toBe(1);
   expect(Array.from(await image.readRasters({interleave:true}) as Float64Array)).toEqual(band==="prediction"?values:variance);
   if(env.OVG075_TIFF_TEST_DIR)writeFileSync(env.OVG075_TIFF_TEST_DIR+"/"+band+".tif",new Uint8Array(bytes));
  }
 });
 it("rejects nonfinite values, negative variances, inconsistent shape/scale, and geographic CRS",()=>{
  for(const patch of [{width:33},{values:[NaN,...values.slice(1)]},{model_variance:[-1,...variance.slice(1)]},{pixel_size:[11,20]},{values:[]},{row_order:"south_to_north"}])
   expect(parseKrigingGrid({...fixture,grid:{...fixture.grid,...patch}})).toBeNull();
  expect(parseKrigingGrid({...fixture,crs:4326})).toBeNull();
 });
});
