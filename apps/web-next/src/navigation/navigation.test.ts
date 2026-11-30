import {describe,it,expect} from "vitest";
import {decodeRoute,parsePoint,placeTarget,validPoint,type Place} from "./navigation";
describe("navigation coordinates",()=>{
 it("requires explicit longitude and latitude order",()=>{expect(parsePoint("106.8, 10.9")).toEqual([106.8,10.9]);expect(parsePoint("181, 0")).toBeNull();expect(parsePoint("x,y")).toBeNull()});
 it("rejects malformed provider coordinates",()=>{for(const point of [null,[],[106.8],[106.8,10.9,0],["106.8",10.9]])expect(validPoint(point)).toBe(false);expect(validPoint([106.8,10.9])).toBe(true)});
 it("decodes Valhalla polyline6 and rejects truncated geometry",()=>{expect(decodeRoute("??@@")).toEqual([[0,0],[-0.000001,-0.000001]]);expect(()=>decodeRoute("_")).toThrow()});
 it("normalizes Photon latitude bounds for both maps and preserves antimeridian extents",()=>{
  const place:Place={label:"Biên Hòa",point:[106.8,10.9],source:"Photon",extent:[106.7,11,106.9,10.8]};
  expect(placeTarget(place)).toEqual({point:[106.8,10.9],extent:[106.7,10.8,106.9,11]});
  expect(placeTarget({...place,point:[179,0],extent:[178,-1,-179,1]})?.extent).toEqual([178,-1,-179,1]);
  expect(placeTarget({...place,extent:[106.7,10.8,999,11]})).toEqual({point:place.point});
  expect(placeTarget({...place,extent:{length:4} as unknown as number[]})).toEqual({point:place.point});
  expect(placeTarget({...place,point:[999,10]})).toBeNull();
 });
});
