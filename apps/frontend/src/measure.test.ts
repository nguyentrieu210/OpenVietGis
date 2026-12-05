import {describe,it,expect} from "vitest";
import {formatArea,formatDistance,measureArea,measureLength} from "./measure";
describe("shared map measurement",()=>{
 it("measures great-circle length and spherical area",()=>{
  expect(measureLength([[0,0],[1,0]])).toBeCloseTo(111195.08,1);
  expect(measureLength([[106,10]])).toBe(0);
  expect(measureArea([[0,0],[0.01,0],[0.01,0.01],[0,0.01]])).toBeCloseTo(1236404,-3);
  expect(measureArea([[0,0],[1,0]])).toBe(0);
 });
 it("formats metres, kilometres, square metres and hectares",()=>{
  expect([formatDistance(12.5),formatDistance(1500),formatArea(99.5),formatArea(25000)]).toEqual(["12.50 m","1.500 km","99.50 m²","2.500 ha"]);
 });
});
