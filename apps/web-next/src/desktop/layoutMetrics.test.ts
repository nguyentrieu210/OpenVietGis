import {describe,it,expect} from "vitest";
import {groundDistance,layoutScale,legendFromLayers,type XY} from "./layoutMetrics";
describe("A4 layout metrics",()=>{
 it("uses short antimeridian distance and refuses invalid latitude",()=>{expect(groundDistance([179.99,0],[-179.99,0])).toBeCloseTo(2223.9016,2);expect(()=>groundDistance([0,90],[1,90])).toThrow()});
 it("uses printed pixel width, not screen DPR; nice scale and denominator",()=>{const u=(p:XY):XY=>[(p[0]-500)*.00001,0];const s=layoutScale(u,1000,500,1000,1754,297,0)!;expect(s.metres).toBe(200);expect(s.pixels).toBeCloseTo(179.864,2);expect(s.denominator).toBeCloseTo(6566.8,0);expect(s.variation).toBe(0)});
 it("refuses tilted or geographically varying scale",()=>{const u=(p:XY):XY=>[p[0]*.00001,p[1]/10];expect(layoutScale(u,1000,500,1000,1754,297,30)).toBeNull();expect(layoutScale(u,1000,500,1000,1754,297,0)).toBeNull()});
 it("preserves actual layer paint and never fabricates dynamic colors",()=>{expect(legendFromLayers([{label:"A",paint:"#388659"},{label:"B",paint:["get","color"]}])).toEqual([{label:"A",color:"#388659"},{label:"B",color:null}]);expect(()=>legendFromLayers(Array.from({length:13},()=>({label:"A",paint:null})))).toThrow()});
});
