import {describe,it,expect} from "vitest";
import {validatePreview,validateGcps,validateGeoref,mapTarget,GEOREF_CRS,type Gcp} from "./georeference-contract";
import {projectForDisplay} from "../crs-display";
const p=validatePreview({mode:"inspect",persisted:false,width:100,height:100,bands:1,source_sha256:"a".repeat(64),png:"iVBORw0KGgo"},"a".repeat(64));
const points:Gcp[]=[[0,0,106,11],[100,0,106.01,11],[0,100,106,10.99]];
describe("georeferencer contract",()=>{
 it("checks CRS and pixel domains",()=>{
  expect(validateGcps(points,p,4326)).toEqual(points);
  expect(()=>validateGcps([points[0]!,points[0]!,points[2]!],p,4326)).toThrow();
  expect(()=>validateGcps(points,p,5773)).toThrow();
  expect(validateGcps(points,p,32648)).toEqual(points);
  expect(()=>validateGcps(points,p,4326,"poly2")).toThrow("6–32");
  expect(mapTarget(0,0,3857)[1]).toBeCloseTo(0,5);
 });
 it("pins source digest and rejects inconsistent residuals",()=>{
  const r={...p,mode:"solve",epsg:4326,model:"affine",transform:[106,.0001,0,11,0,-.0001],corners:[[106,11],[106.01,11],[106.01,10.99],[106,10.99]],residuals:[0,0,0],pixel_residuals:[0,0,0],rms:0,pixel_rms:0,redundant:false,sha256:"b".repeat(64),byte_size:4,tiff:"SUkqAA=="};
  expect(validateGeoref(r,p,points,4326).epsg).toBe(4326);
  const warped={...r,warp:{method:"nearest",width:100,height:100,transform:[106,.0001,0,11,0,-.0001]}};
  expect(validateGeoref(warped,p,points,4326,"nearest").warp?.width).toBe(100);
  expect(()=>validateGeoref(warped,p,points,4326)).toThrow();
  expect(()=>validateGeoref(warped,p,points,4326,"bilinear")).toThrow();
  expect(()=>validateGeoref({...warped,warp:{...warped.warp,transform:[106,.0001,.01,11,0,-.0001]}},p,points,4326,"nearest")).toThrow();
  expect(()=>validateGeoref({...r,rms:1},p,points,4326)).toThrow();
  expect(()=>validateGeoref({...r,source_sha256:"c".repeat(64)},p,points,4326)).toThrow();
  expect(()=>validateGeoref({...r,transform:[106,0,0,11,0,0]},p,points,4326)).toThrow("affine");
  expect(()=>validateGeoref({...r,corners:[[105,11],...r.corners.slice(1)]},p,points,4326)).toThrow("Ranh ảnh");
  expect(()=>validateGeoref({...r,residuals:[1,1,1],rms:1},p,points,4326)).toThrow("Sai số GCP");
  expect(()=>validateGeoref({...r,pixel_residuals:[2,2,2],pixel_rms:2},p,points,4326)).toThrow("Sai số GCP");
  const mercatorPoints:Gcp[]=[[0,0,1000,2000],[100,0,1200,2050],[0,100,1030,1700]];
  const projected={...r,epsg:3857,transform:[1000,2,.3,2000,.5,-3],
   corners:[[1000,2000],[1200,2050],[1230,1750],[1030,1700]].map(([x,y])=>[x!/6378137*180/Math.PI,(2*Math.atan(Math.exp(y!/6378137))-Math.PI/2)*180/Math.PI])};
  expect(validateGeoref(projected,p,mercatorPoints,3857).epsg).toBe(3857);

 });
 it("checks VN-2000 affine footprints through the browser projection",()=>{
  const vn=GEOREF_CRS.find(c=>c.epsg===9210)!;
  const [x,y]=mapTarget(106.66,10.8,9210);
  expect(x).toBeGreaterThan(500000);expect(x).toBeLessThan(700000);expect(y).toBeGreaterThan(1100000);
  const ll:[number,number][]=[[106.66,10.8],[106.662,10.8],[106.662,10.798],[106.66,10.798]];
  type P=[number,number];
  const [tl,tr,,bl]=ll.map(([lon,lat])=>projectForDisplay(lon,lat,vn)) as [P,P,P,P];
  const transform=[tl[0],(tr[0]-tl[0])/100,(bl[0]-tl[0])/100,tl[1],(tr[1]-tl[1])/100,(bl[1]-tl[1])/100];
  const gcps:Gcp[]=[[0,0,...tl],[100,0,...tr],[0,100,...bl]];
  const r={...p,mode:"solve",epsg:9210,model:"affine",transform,corners:ll,residuals:[0,0,0],pixel_residuals:[0,0,0],rms:0,pixel_rms:0,redundant:false,sha256:"b".repeat(64),byte_size:4,tiff:"SUkqAA=="};
  expect(validateGeoref(r,p,gcps,9210).epsg).toBe(9210);
  expect(()=>validateGeoref({...r,corners:[[106.661,10.8],...ll.slice(1)]},p,gcps,9210)).toThrow("Ranh ảnh");
 });
 it("accepts polynomial and spline results only as north-up warps",()=>{
  const seven:Gcp[]=[[0,0,106,11],[100,0,106.01,11],[0,100,106,10.99],[100,100,106.01,10.99],[50,50,106.005,10.995],[25,75,106.0025,10.9925],[75,25,106.0075,10.9975]];
  const corners:[number,number][]=[[106,11],[106.01,11],[106.01,10.99],[106,10.99]];
  const warp={method:"nearest",width:100,height:100,transform:[106,.0001,0,11,0,-.0001]};
  const r={...p,mode:"solve",epsg:4326,model:"poly2",transform:null,corners,residuals:Array(7).fill(0),pixel_residuals:Array(7).fill(0),rms:0,pixel_rms:0,redundant:true,sha256:"b".repeat(64),byte_size:4,tiff:"SUkqAA==",warp};
  expect(validateGeoref(r,p,seven,4326,"nearest","poly2").model).toBe("poly2");
  expect(validateGeoref({...r,model:"tps",redundant:false},p,seven,4326,"nearest","tps").model).toBe("tps");
  expect(()=>validateGeoref({...r,model:"tps"},p,seven,4326,"nearest","tps")).toThrow("không hợp lệ");
  expect(()=>validateGeoref(r,p,seven,4326,"none","poly2")).toThrow("warp");
  expect(()=>validateGeoref({...r,transform:[106,.0001,0,11,0,-.0001]},p,seven,4326,"nearest","poly2")).toThrow();
  expect(()=>validateGeoref(r,p,seven,4326,"nearest","poly3")).toThrow("10–32");
  expect(()=>validateGeoref({...r,warp:{...warp,transform:[106.02,.0001,0,11,0,-.0001]}},p,seven,4326,"nearest","poly2")).toThrow("ranh ảnh");
 });
});
