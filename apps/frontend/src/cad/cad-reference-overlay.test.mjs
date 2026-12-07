import {test} from "node:test";
import assert from "node:assert/strict";
import {CAD_REFERENCE_PREFIX as P,syncCadReferenceLayers,cadReferenceAt} from "./cad-reference-overlay.ts";

// Minimal MapLibre stand-in: throws where MapLibre would refuse (duplicates, missing source, source in use).
function fakeMap(){
 let sources=new Map([["core",{type:"vector"}]]),layers=[{id:"basemap",type:"background"},{id:"gis-fill",type:"fill",source:"core"}],loaded=true;
 const calls={setData:0,addSource:0,layout:[]},hits=[];
 const map={calls,hits,
  getStyle:()=>loaded?{version:8,sources:Object.fromEntries(sources),layers:layers.map(l=>({...l}))}:undefined,
  getSource:id=>sources.get(id),
  addSource(id,spec){if(sources.has(id))throw Error("dup source "+id);calls.addSource++;sources.set(id,{...spec,setData(d){calls.setData++;this.data=d}})},
  removeSource(id){if(layers.some(l=>l.source===id))throw Error("source in use "+id);sources.delete(id)},
  getLayer:id=>layers.find(l=>l.id===id),
  addLayer(l){if(this.getLayer(l.id))throw Error("dup layer "+l.id);if(!sources.has(l.source))throw Error("no source "+l.source);layers.push(structuredClone(l))},
  removeLayer(id){if(!this.getLayer(id))throw Error("no layer "+id);layers=layers.filter(l=>l.id!==id)},
  setLayoutProperty(id,k,v){const l=this.getLayer(id);if(!l)throw Error("no layer "+id);l.layout={...l.layout,[k]:v};calls.layout.push([id,v])},
  queryRenderedFeatures(point,{layers:ids}){for(const id of ids)if(!this.getLayer(id))throw Error("query unknown layer "+id);return hits.filter(h=>ids.includes(h.layer.id)&&this.getLayer(h.layer.id).layout?.visibility!=="none")},
  resetStyle(){sources=new Map([["core",{type:"vector"}]]);layers=[{id:"basemap",type:"background"}]},
  setLoaded(v){loaded=v},
  ids:()=>layers.map(l=>l.id),sourceIds:()=>[...sources.keys()]};
 return map;
}
const fc=n=>({type:"FeatureCollection",features:Array.from({length:n},(_,i)=>({type:"Feature",geometry:{type:"Point",coordinates:[106,10+i]},properties:{handle:String(i+1),cad_layer:"0",cad_entity:"POINT",reference_key:"k"}}))});

test("adds one source with a line and a point layer per reference; foreign layers untouched",()=>{
 const m=fakeMap(),a=fc(1);syncCadReferenceLayers(m,[{key:"cad:a",collection:a,visible:true}]);
 assert.deepEqual(m.sourceIds(),["core",P+"cad:a"]);assert.equal(m.getSource(P+"cad:a").data,a);
 assert.deepEqual(m.ids(),["basemap","gis-fill",P+"cad:a:line",P+"cad:a:point"]);
 const line=m.getLayer(P+"cad:a:line"),point=m.getLayer(P+"cad:a:point");
 assert.equal(line.type,"line");assert.equal(point.type,"circle");assert.equal(line.source,P+"cad:a");
 assert.deepEqual(line.filter,["in",["geometry-type"],["literal",["LineString","Polygon"]]]);assert.deepEqual(point.filter,["==",["geometry-type"],"Point"]);
 assert.equal(line.layout.visibility,"visible");assert.equal(line.metadata,undefined);
 assert.deepEqual(m.getLayer("gis-fill"),{id:"gis-fill",type:"fill",source:"core"});
});

test("setData only when the collection object changes; idempotent otherwise",()=>{
 const m=fakeMap(),a=fc(1);
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true}]);syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true}]);
 assert.equal(m.calls.setData,0);assert.equal(m.calls.addSource,1);assert.equal(m.ids().length,4);
 const b=fc(2);syncCadReferenceLayers(m,[{key:"a",collection:b,visible:true}]);
 assert.equal(m.calls.setData,1);assert.equal(m.getSource(P+"a").data,b);
 syncCadReferenceLayers(m,[{key:"a",collection:b,visible:true}]);assert.equal(m.calls.setData,1);
});

test("visibility toggles through the layout property",()=>{
 const m=fakeMap(),a=fc(1);syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true}]);
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:false}]);
 assert.equal(m.getLayer(P+"a:line").layout.visibility,"none");assert.equal(m.getLayer(P+"a:point").layout.visibility,"none");
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true}]);assert.equal(m.getLayer(P+"a:point").layout.visibility,"visible");
 assert.equal(m.calls.setData,0);
});

test("removes prefixed sources and layers no longer listed, keeps the others",()=>{
 const m=fakeMap(),a=fc(1),b=fc(1);
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true},{key:"b",collection:b,visible:true}]);
 syncCadReferenceLayers(m,[{key:"b",collection:b,visible:true}]);
 assert.deepEqual(m.sourceIds(),["core",P+"b"]);assert.deepEqual(m.ids(),["basemap","gis-fill",P+"b:line",P+"b:point"]);
 syncCadReferenceLayers(m,[]);assert.deepEqual(m.sourceIds(),["core"]);assert.deepEqual(m.ids(),["basemap","gis-fill"]);
});

test("re-sync after a style reset re-adds sources with the current collection; no-op while the style is not loaded",()=>{
 const m=fakeMap(),a=fc(1);syncCadReferenceLayers(m,[{key:"a",collection:a,visible:false}]);
 m.resetStyle();m.setLoaded(false);syncCadReferenceLayers(m,[{key:"a",collection:a,visible:false}]);
 assert.deepEqual(m.sourceIds(),["core"]);
 m.setLoaded(true);syncCadReferenceLayers(m,[{key:"a",collection:a,visible:false}]);
 assert.equal(m.calls.addSource,2);assert.equal(m.calls.setData,0);assert.equal(m.getSource(P+"a").data,a);
 assert.deepEqual(m.ids(),["basemap",P+"a:line",P+"a:point"]);assert.equal(m.getLayer(P+"a:line").layout.visibility,"none");
});

test("identify returns the topmost visible CAD hit, ignores foreign and hidden layers",()=>{
 const m=fakeMap(),a=fc(1);
 assert.equal(cadReferenceAt(m,[5,5]),null,"no CAD layers: no query");
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:true}]);
 m.hits.push({layer:{id:"gis-fill"},properties:{handle:"X",cad_layer:"x",cad_entity:"x",reference_key:"x"}},{layer:{id:P+"a:point"},properties:{handle:"1A",cad_layer:"0",cad_entity:"POINT",reference_key:"cad:a",extra:1}});
 assert.deepEqual(cadReferenceAt(m,[5,5]),{handle:"1A",cad_layer:"0",cad_entity:"POINT",reference_key:"cad:a"});
 syncCadReferenceLayers(m,[{key:"a",collection:a,visible:false}]);assert.equal(cadReferenceAt(m,[5,5]),null);
 m.setLoaded(false);assert.equal(cadReferenceAt(m,[5,5]),null);
});
