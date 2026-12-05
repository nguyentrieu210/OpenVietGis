import {describe,expect,it} from "vitest";
import {areasMatch,contourMinutes,locationList,matrixMatches,optimizedStopOrder,type IsochroneResult,type MatrixResult,type OptimizedRoute} from "./network-analysis";

const metadata = {crs:"EPSG:4326",source:"OpenStreetMap / Valhalla",attribution:"© OpenStreetMap contributors"};

describe("SPEC 070 network analysis",()=>{
 it("encodes map points in longitude-latitude order and bounds contours",()=>{
  expect(locationList([[106.5,11],[106.65,10.95]])).toBe("106.50000000,11.00000000;106.65000000,10.95000000");
  expect(contourMinutes("10, 20,60")).toEqual([10,20,60]);
  for(const invalid of ["","0","61","10,10","2, x","1,2,3,4,5"])expect(contourMinutes(invalid)).toEqual([]);
 });
 it("preserves directed travel, zeros, and unreachable pairs while rejecting inconsistent cells",()=>{
  const valid:MatrixResult={...metadata,durations_s:[[0,60,null],[120,0,30],[null,20,0]],distances_km:[[0,0.5,null],[1,0,0.25],[null,0.3,0]]};
  expect(matrixMatches(valid,3)).toBe(true);
  expect(matrixMatches({...valid,durations_s:[[0,60,null],[120,0,30]]},3)).toBe(false);
  expect(matrixMatches({...valid,distances_km:[[0,0.5,1],[1,0,0.25],[null,0.3,0]]},3)).toBe(false);
  expect(matrixMatches({...valid,durations_s:[[0,60,Number.NaN],[120,0,30],[null,20,0]]},3)).toBe(false);
  expect(matrixMatches({...valid,crs:"EPSG:3857"},3)).toBe(false);
 });
 it("requires closed real-coordinate polygon rings from requested intervals",()=>{
  const valid:IsochroneResult={...metadata,areas:{type:"FeatureCollection",features:[{
   type:"Feature",properties:{minutes:20},geometry:{type:"Polygon",coordinates:[[
    [106.4,10.9],[106.6,10.9],[106.6,11.1],[106.4,10.9],
   ]]},
  }]}};
  expect(areasMatch(valid,[10,20])).toBe(true);
  expect(areasMatch(valid,[10])).toBe(false);
  expect(areasMatch({...valid,areas:{...valid.areas,features:[{...valid.areas.features[0]!,geometry:{
   type:"Polygon",coordinates:[[[106.4,10.9],[106.6,10.9],[106.6,11.1],[106.4,11.1]]]
  }}]}},[20])).toBe(false);
 });
 it("reorders only intermediate stops and rejects endpoint mutation or duplicate indices",()=>{
  const candidate={...metadata,shape_format:"polyline6",visit_order:[0,2,1,3]} as OptimizedRoute;
  expect(optimizedStopOrder(candidate,4)).toEqual([1,0]);
  expect(()=>optimizedStopOrder({...candidate,visit_order:[3,2,1,0]},4)).toThrow();
  expect(()=>optimizedStopOrder({...candidate,visit_order:[0,2,2,3]},4)).toThrow();
 });
});
