import {describe,it,expect} from "vitest";
import {canonicalSnap} from "@openvietgis/spatial-workspace/canonicalSnap";
const project=(p:[number,number]):[number,number]=>[p[0]*100,p[1]*100];
const unproject=(p:[number,number]):[number,number]=>[p[0]/100,p[1]/100];
describe("canonical snap",()=>{
 it("returns exact stored point",()=>{expect(canonicalSnap([{type:"Point",coordinates:[.1234,.45]}],[12,45],project,unproject)).toEqual({point:[.1234,.45],kind:"vertex"})});
 it("returns a canonical line intersection",()=>{expect(canonicalSnap([{type:"LineString",coordinates:[[0,0],[2,2]]},{type:"LineString",coordinates:[[0,2],[2,0]]}],[101,101],project,unproject)?.point).toEqual([1,1])});
 it("keeps result on the original segment, not an inverse screen curve",()=>{
  const nonlinear=(p:[number,number]):[number,number]=>[100*p[0],100*p[1]**2];
  const r=canonicalSnap([{type:"LineString",coordinates:[[0,0],[2,2]]}],[52,104],nonlinear,unproject);
  // A false screen candidate may be rejected; never return an off-line point.
  if(r)expect(r.point[0]).toBe(r.point[1]);
 });
});
