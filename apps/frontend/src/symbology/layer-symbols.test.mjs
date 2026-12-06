import assert from "node:assert/strict";
import test from "node:test";
import {cleanLayerSymbols,symbolProperties,heatMaximum,layerDash,clusterPoints} from "./layer-symbols.ts";

test("layer symbol options are cleaned and defaults are dropped",()=>{
 assert.deepEqual(cleanLayerSymbols(undefined),{});
 assert.deepEqual(cleanLayerSymbols({marker:"circle",fillPattern:"solid",lineDash:"solid"}),{});
 assert.deepEqual(cleanLayerSymbols({marker:"benchmark",fillPattern:"cross",lineDash:"dash-dot",extra:1}),{marker:"benchmark",fillPattern:"cross",lineDash:"dash-dot"});
 assert.deepEqual(cleanLayerSymbols({marker:"<svg>",fillPattern:"__proto__",lineDash:7}),{});
 assert.deepEqual(cleanLayerSymbols({heatmap:{radius:500,intensity:-1,weightField:5}}).heatmap,{radius:80,intensity:.1,weightField:""});
 assert.deepEqual(cleanLayerSymbols({cluster:{radius:"x",maxZoom:30.4,minPoints:1}}).cluster,{radius:50,maxZoom:22,minPoints:2});
});

test("feature properties carry final-colour image ids and hide heat/cluster points",()=>{
 const marker=symbolProperties({renderer:"single",marker:"boundary-mark"},"Point","#AB0000",{},0);
 assert.deepEqual(marker,{markerImage:"ovg-marker/boundary-mark/ab0000",markerSelected:"ovg-marker/boundary-mark/ffd400"});
 assert.deepEqual(symbolProperties({renderer:"single",marker:"star"},"Polygon","#000000",{},0),{});
 assert.deepEqual(symbolProperties({renderer:"categorized",fillPattern:"dots"},"Polygon","#00ff00",{},0),{fillStyle:"dots",patternImage:"ovg-fill/dots/00ff00"});
 assert.deepEqual(symbolProperties({renderer:"single",fillPattern:"none"},"Polygon","#00ff00",{},0),{fillStyle:"none",patternImage:""});
 assert.deepEqual(symbolProperties({renderer:"single",cluster:{radius:50,maxZoom:14,minPoints:2}},"Point","#000000",{},0),{pointHidden:true});
 const heat={renderer:"heatmap",heatmap:{radius:20,intensity:1,weightField:"w"}};
 const rows=[{feature:{attributes:{w:"4"}}},{feature:{attributes:{w:8}}},{feature:{attributes:{w:null}}}];
 assert.equal(heatMaximum(heat,rows),8);
 assert.deepEqual(symbolProperties(heat,"Point","#000000",{w:4},8),{pointHidden:true,heat:true,heatWeight:.5});
 assert.equal(symbolProperties(heat,"Point","#000000",{w:"x"},8).heatWeight,0);
 assert.equal(symbolProperties({renderer:"heatmap"},"Point","#000000",{},0).heatWeight,1);
 assert.equal(symbolProperties(undefined,"Point","#000000",{},0).heat,undefined);
});

test("dash paint resets to solid when unset",()=>{
 assert.equal(layerDash(undefined),undefined);assert.equal(layerDash({renderer:"single"}),undefined);
 assert.deepEqual(layerDash({renderer:"single",lineDash:"long-dash"}),[8,3]);
});

test("cluster sources keep MultiPoint members as points with the feature id",()=>{
 const feature=(id,layerId,geometry)=>({type:"Feature",id,geometry,properties:{layerId,key:id}});
 const multi=feature("a:1","a",{type:"MultiPoint",coordinates:[[1,2],[3,4]]});
 const out=clusterPoints([multi,feature("a:2","a",{type:"Point",coordinates:[5,6]}),feature("a:3","a",{type:"LineString",coordinates:[[0,0],[1,1]]}),feature("b:1","b",{type:"Point",coordinates:[0,0]})],new Set(["a"]));
 assert.deepEqual([...out.keys()],["a"]);
 assert.deepEqual(out.get("a").map(f=>[f.id,f.properties.key,f.geometry.type,f.geometry.coordinates]),[["a:1","a:1","Point",[1,2]],["a:1","a:1","Point",[3,4]],["a:2","a:2","Point",[5,6]]]);
 assert.equal(clusterPoints([multi],new Set()).size,0);
});
