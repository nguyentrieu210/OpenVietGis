import {describe,it,expect} from "vitest";
import {fromArrayBuffer} from "geotiff";
import {readFileSync,writeFileSync} from "node:fs";
import {env} from "node:process";
import {encodeWarpTiff,parseWarpGrid} from "./plugin-warp-raster";
const fixture={schema:"openvietgis.affine.raster.v1",effect:"preview_only",method:"affine_inverse_warp",crs:3857,resampling:"nearest",rmse_map_units:0,valid_cells:3,
 grid:{width:3,height:2,bounds:[90,220,120,240],pixel_size:[10,10],row_order:"north_to_south",pixel_registration:"area",nodata:null,values:[null,1,2,null,null,4]}};
describe("affine warp GeoTIFF",()=>{
 it("preserves actual Rust fixture when provided, origin, resolution, Float64 and NoData",async()=>{
  const dir=env.OVG075_WARP_TEST_DIR;
  const payload=dir?JSON.parse(new TextDecoder().decode(readFileSync(new URL("file://"+dir+"/warp.json")))):fixture;
  const grid=parseWarpGrid(payload)!;expect(grid).not.toBeNull();
  expect(grid.values).toEqual(fixture.grid.values);
  const bytes=encodeWarpTiff(grid),img=await(await fromArrayBuffer(bytes)).getImage();
  expect(img.getOrigin().slice(0,2)).toEqual([90,240]);
  expect(img.getResolution().slice(0,2)).toEqual([10,-10]);
  expect(img.getGeoKeys()?.ProjectedCSTypeGeoKey).toBe(3857);
  expect(img.getGDALNoData()).toBe(-1e100);
  expect(Array.from(await img.readRasters({interleave:true}) as Float64Array)).toEqual([-1e100,1,2,-1e100,-1e100,4]);
  if(dir)writeFileSync(dir+"/warp.tif",new Uint8Array(bytes));
 });
 it("rejects malformed, oversized, wrong orientation and ambiguous NoData",()=>{
  for(const p of [{width:33},{values:[-1e100,1,2,null,null,4]},{values:[NaN,1,2,null,null,4]},{nodata:0},{pixel_size:[1,1]},{row_order:"south_to_north"}])
   expect(parseWarpGrid({...fixture,grid:{...fixture.grid,...p}})).toBeNull();
  expect(parseWarpGrid({...fixture,valid_cells:2})).toBeNull();
  expect(parseWarpGrid({...fixture,resampling:"cubic"})).toBeNull();
 });
});
