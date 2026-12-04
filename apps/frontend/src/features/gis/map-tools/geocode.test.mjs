import assert from "node:assert/strict";
import test from "node:test";
import {placeTerm,geocodePlaces} from "./geocode.ts";

test("explicit place locator reads forward geocoding on demand and sends the address alone",async()=>{
  assert.equal(placeTerm("địa điểm: Hà Nội"),"Hà Nội");
  assert.equal(placeTerm("普通图层"),null);
  const signal=new AbortController().signal;
  const client={async request(path,options){
    assert.equal(path,"/search?q=H%C3%A0+N%E1%BB%99i");assert.equal(options.signal,signal);
    return {crs:"EPSG:4326",attribution:"OSM",items:[
      {label:"Hà Nội",source:"Nominatim",point:[105.84,21.02]},
      {label:"outside",source:"Nominatim",point:[181,75]}]};
  }};
  assert.deepEqual((await geocodePlaces(client,"Hà Nội",signal)).items.map(p=>p.label),["Hà Nội"]);
});
