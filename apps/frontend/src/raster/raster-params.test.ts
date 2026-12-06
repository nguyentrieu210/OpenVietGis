import {describe,it,expect} from "vitest";
import {TARGET_CRS,parseLonLat,parseClasses,pointSamples,layerFeatures,storeParams,vectorReport,profileReport,type ParamInput} from "./raster-params";
const base:ParamInput={method:"band",sun:[315,45],epsg:3405,resampling:"bilinear",observer:"",heights:[1.6,0],maxDistance:0,pour:"",snap:3,cut:"level",level:10,deadband:0,classes:"",pixel:10,algorithm:"tin",power:2,allTouched:false,field:"",points:[],features:[]};
const rows=[
 {layer:{id:"a"},geometry:{type:"Point",coordinates:[106.7,10.8,5]},feature:{attributes:{h:"12.5"}}},
 {layer:{id:"a"},geometry:{type:"MultiPoint",coordinates:[[106.71,10.8],[106.72,10.8,7]]},feature:{attributes:{h:null}}},
 {layer:{id:"b"},geometry:{type:"Polygon",coordinates:[[[0,0],[1,0],[1,1],[0,0]]]},feature:{attributes:{h:3}}},
] as Parameters<typeof pointSamples>[0];
describe("raster method parameters",()=>{
 it("offers every VN-2000 EPSG code as a target CRS",()=>{
  const codes=TARGET_CRS.map(c=>c.epsg);
  for(const code of [3405,3406,4756,5896,5897,5898,5899,...Array.from({length:14},(_,i)=>9205+i)])expect(codes).toContain(code);
  expect(TARGET_CRS.find(c=>c.epsg===4756)?.metric).toBe(false);
  expect(TARGET_CRS.find(c=>c.epsg===9210)?.metric).toBe(true);
  expect(TARGET_CRS.find(c=>c.epsg===3857)?.metric).toBe(false);
 });
 it("parses points and reclassification tables strictly",()=>{
  expect(parseLonLat("106.7, 10.8")).toEqual([106.7,10.8]);
  expect(parseLonLat("200 10")).toBeNull();
  expect(parseClasses("0 10 1\n10,20,2")).toEqual([[0,10,1],[10,20,2]]);
  expect(parseClasses("5 5 1")).toBeNull();
  expect(parseClasses("")).toBeNull();
 });
 it("takes z from a numeric field or the point Z and keeps one burn field",()=>{
  expect(pointSamples(rows,"a","")).toEqual([[106.7,10.8,5],[106.72,10.8,7]]);
  expect(pointSamples(rows,"a","h")).toEqual([[106.7,10.8,12.5]]);
  expect(layerFeatures(rows,"b","h")).toEqual([{type:"Feature",geometry:rows[2]!.geometry,properties:{h:3}}]);
 });
 it("builds worker params per method and rejects invalid input",()=>{
  expect(storeParams(base)).toBeNull();
  expect(storeParams({...base,method:"hillshade",sun:[270,30]})).toEqual({azimuth:270,altitude:30});
  expect(()=>storeParams({...base,method:"hillshade",sun:[400,30]})).toThrow();
  expect(storeParams({...base,method:"reproject",epsg:9210})).toEqual({epsg:9210,resampling:"bilinear"});
  expect(()=>storeParams({...base,method:"viewshed"})).toThrow("quan sát");
  expect(storeParams({...base,method:"viewshed",observer:"106.7 10.8"})).toEqual({observer:[106.7,10.8],observer_height:1.6,target_height:0,max_distance:0});
  expect(storeParams({...base,method:"watershed"})).toBeNull();
  expect(storeParams({...base,method:"cut_fill"})).toEqual({level:10,deadband_m:0});
  expect(storeParams({...base,method:"cut_fill",cut:"dem"})).toBeNull();
  expect(storeParams({...base,method:"cut_fill",cut:"dem",level:NaN})).toBeNull();
  expect(()=>storeParams({...base,method:"cut_fill",level:NaN})).toThrow();
  expect(storeParams({...base,method:"reclassify",classes:"0 1 5"})).toEqual({classes:[[0,1,5]]});
  expect(()=>storeParams({...base,method:"interpolate",points:[[0,0,1]]})).toThrow();
  expect(storeParams({...base,method:"interpolate",algorithm:"idw",points:[[0,0,1],[1,0,1],[0,1,1]]})).toMatchObject({algorithm:"idw",power:2,pixel_size:10});
  expect(()=>storeParams({...base,method:"rasterize"})).toThrow();
 });
});
describe("raster report shapes",()=>{
 it("accepts WGS84 lines and polygons only",()=>{
  const line={type:"FeatureCollection",features:[{type:"Feature",geometry:{type:"LineString",coordinates:[[106,10],[106.1,10]]},properties:{}}]};
  const poly={type:"FeatureCollection",features:[{type:"Feature",geometry:{type:"Polygon",coordinates:[[[0,0],[1,0],[1,1],[0,0]]]},properties:{value:1}}]};
  expect(vectorReport(line,"LineString")).toBe(true);
  expect(vectorReport(poly,"Polygon")).toBe(true);
  expect(vectorReport(line,"Polygon")).toBe(false);
  expect(vectorReport({...line,features:[{geometry:{type:"LineString",coordinates:[[500000,1200000],[1,1]]}}]},"LineString")).toBe(false);
 });
 it("checks profile chainage order and positions",()=>{
  const points=[{distance_m:0,lon:106,lat:10,elevation_m:5},{distance_m:10,lon:106.0001,lat:10,elevation_m:null}];
  expect(profileReport({points,length_m:10})).toBe(true);
  expect(profileReport({points:[...points].reverse(),length_m:10})).toBe(false);
  expect(profileReport({points:[points[0]],length_m:0})).toBe(false);
 });
});
