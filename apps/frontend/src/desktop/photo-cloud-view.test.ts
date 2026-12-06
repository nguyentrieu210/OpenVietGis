import {describe,it,expect} from "vitest";
import {validateCloudPreview,cloudBounds,DEFAULT_CLOUD_CAMERA,normalizeCloudCamera,projectCloud,pickCloudPoint,clipCloudRange,cloudCanvasSize,cloudColor,sampleDistance,type CloudPoint} from "./photo-cloud-view";
const pts:CloudPoint[]=[[0,0,0,255,0,0],[2,0,0,0,255,0],[0,0,2,0,0,255],[0,1,0,255,255,0]];
describe("SPEC 081 sampled native point cloud",()=>{
 it("rejects malformed or over-budget native payloads",()=>{
  expect(validateCloudPreview({frame:"local reconstruction",points:pts,total:100}).points).toEqual(pts);
  // SPEC 100: an optimized run's cloud arrives in its product CRS.
  expect(validateCloudPreview({frame:"EPSG:32648",points:pts,total:4}).frame).toBe("EPSG:32648");
  for(const raw of [null,{frame:"WGS84",points:pts,total:4},{frame:"EPSG:32648x",points:pts,total:4},{frame:"local reconstruction",points:pts,total:3},
   {frame:"local reconstruction",points:[[0,0,NaN,0,0,0]],total:1},
   {frame:"local reconstruction",points:[[0,0,0,256,0,0]],total:1},
   {frame:"local reconstruction",points:[],total:3},
   {frame:"local reconstruction",points:Array(20001).fill(pts[0]),total:20001}]) {
   expect(()=>validateCloudPreview(raw)).toThrow();
  }
 });
 it("fits sample extent including coincident points and normalizes view controls",()=>{
  const b=cloudBounds(pts)!;
  expect(b.min).toEqual([0,0,0]);expect(b.max).toEqual([2,1,2]);expect(b.center).toEqual([1,.5,1]);expect(b.diameter).toBe(3);
  expect(cloudBounds([])).toBeNull();expect(cloudBounds([pts[0]!])?.diameter).toBeGreaterThan(0);
  expect(normalizeCloudCamera({azimuth:540,elevation:200,zoom:100,panX:9,panY:-8}))
   .toEqual({azimuth:-180,elevation:90,zoom:32,panX:4,panY:-4});
  expect(normalizeCloudCamera({...DEFAULT_CLOUD_CAMERA,zoom:NaN})).toEqual(DEFAULT_CLOUD_CAMERA);
 });
 it("projects in CSS pixels, clips by local Z and prefers the frontmost coincident sample",()=>{
  const b=cloudBounds(pts)!;
  const camera={...DEFAULT_CLOUD_CAMERA,azimuth:0,elevation:90};
  const projected=projectCloud(pts,b,camera,300,200);
  const a=projected.find(p=>p.index===0)!,c=projected.find(p=>p.index===2)!;
  expect(a.x).toBeCloseTo(c.x);expect(a.y).toBeCloseTo(c.y);
  expect(pickCloudPoint(projected,c.x,c.y)).toBe(2);
  expect(pickCloudPoint(projected,-1000,-1000)).toBeNull();
  expect(clipCloudRange(b,[25,100])).toEqual([.5,2]);
  expect(projectCloud(pts,b,camera,300,200,[25,100]).map(p=>p.index)).toEqual([2]);
  expect(projectCloud(pts,b,camera,0,200)).toEqual([]);
 });
 it("computes sample-only distances and preserves native RGB",()=>{
  expect(sampleDistance(pts[0]!,pts[2]!)).toBe(2);
  expect(cloudColor(pts[0]!,cloudBounds(pts)!,"rgb")).toBe("rgb(255,0,0)");
  expect(cloudColor(pts[0]!,cloudBounds(pts)!,"height")).not.toBe(cloudColor(pts[2]!,cloudBounds(pts)!,"height"));
 });
 it("caps device-pixel memory and rejects invalid dimensions",()=>{
  expect(cloudCanvasSize(600,400,2)).toEqual({width:1200,height:800});
  const s=cloudCanvasSize(8000,4000,4);
  expect(s.width*s.height).toBeLessThanOrEqual(4_000_000);
  expect(Math.max(s.width,s.height)).toBeLessThanOrEqual(4096);
  expect(cloudCanvasSize(0,0,2)).toEqual({width:1,height:1});
 });
});
