import {describe,it,expect} from "vitest";
import {geographicGrid,groundDistance,layoutScale,legendFromLayers,type XY} from "./layoutMetrics";
describe("A4 layout metrics",()=>{
 it("clips meridians and parallels to a rotated frame and labels both hemispheres",()=>{
  const project=([lon,lat]:XY):XY=>[50+lon+lat,50+lon-lat];
  const unproject=([x,y]:XY):XY=>[(x+y-100)/2,(x-y)/2];
  const lines=geographicGrid(project,unproject,100,100);
  const labels=lines.map(line=>line.label);
  for(const suffix of ["E","W","N","S"])expect(labels.some(label=>label.endsWith(suffix))).toBe(true);
  expect(labels.filter(label=>label==="0°")).toHaveLength(2);
  for(const line of lines)for(const endpoint of [line.from,line.to]){
   expect(endpoint.every(n=>n>=0&&n<=100)).toBe(true);
   expect(endpoint.some(n=>n===0||n===100)).toBe(true);
  }
 });
 it("uses short antimeridian distance and refuses invalid latitude",()=>{expect(groundDistance([179.99,0],[-179.99,0])).toBeCloseTo(2223.9016,2);expect(()=>groundDistance([0,90],[1,90])).toThrow()});
 it("uses printed pixel width, not screen DPR; nice scale and denominator",()=>{const u=(p:XY):XY=>[(p[0]-500)*.00001,0];const s=layoutScale(u,1000,500,1000,1754,297,0)!;expect(s.metres).toBe(200);expect(s.pixels).toBeCloseTo(179.864,2);expect(s.denominator).toBeCloseTo(6566.8,0);expect(s.variation).toBe(0)});
 it("refuses tilted or geographically varying scale",()=>{const u=(p:XY):XY=>[p[0]*.00001,p[1]/10];expect(layoutScale(u,1000,500,1000,1754,297,30)).toBeNull();expect(layoutScale(u,1000,500,1000,1754,297,0)).toBeNull()});
 it("preserves actual layer paint and never fabricates dynamic colors",()=>{expect(legendFromLayers([{label:"A",paint:"#388659"},{label:"B",paint:["get","color"]}])).toEqual([{label:"A",color:"#388659"},{label:"B",color:null}]);expect(()=>legendFromLayers(Array.from({length:13},()=>({label:"A",paint:null})))).toThrow()});
});
