import test from "node:test";
import assert from "node:assert/strict";
import {attachRasterTile} from "./raster-map.ts";

test("inserts the project tile above the basemap and below vector data, removes only its own source",()=>{
  const events=[];
  const layers=new Map([["paper",{id:"paper",type:"background"}],["basemap-osm",{id:"basemap-osm",type:"raster"}],
    ["professional-tile-parcels",{id:"professional-tile-parcels",type:"fill"}],["layer-roads",{id:"layer-roads",type:"line"}]]);
  const sources=new Map(), listeners=new Map();
  const map={getStyle:()=>({layers:[...layers.values()]}),getLayer:id=>layers.get(id),getSource:id=>sources.get(id),
    addSource:(id,value)=>sources.set(id,value),addLayer:(value,before)=>{events.push(before);layers.set(value.id,value);},
    removeLayer:id=>layers.delete(id),removeSource:id=>sources.delete(id),on:(type,fn)=>listeners.set(type,fn),off:type=>listeners.delete(type)};
  const raster={id:"r1",maxzoom:12,bounds:[105,16,107,18]};
  const close=attachRasterTile(map,raster,"/scope/raster/layers/r1/tiles/{z}/{x}/{y}.png");
  assert.equal(events[0],"professional-tile-parcels");
  assert.deepEqual(sources.get("ovg-project-raster-r1").tiles,["/scope/raster/layers/r1/tiles/{z}/{x}/{y}.png"]);
  assert.equal(layers.get("ovg-project-raster-r1").type,"raster");
  layers.delete("ovg-project-raster-r1");sources.clear();listeners.get("style.load")();
  assert.ok(sources.has("ovg-project-raster-r1"));
  close();
  assert.deepEqual([...layers.keys()],["paper","basemap-osm","professional-tile-parcels","layer-roads"]);
  assert.equal(sources.size,0);assert.equal(listeners.size,0);
});
