import {describe,it} from "node:test";
import assert from "node:assert/strict";
import {measureDrawing, navigationDrawing} from "./overlay.ts";
import {comparisonFeatures} from "./comparison.ts";

describe("Workbench map tool drawings",()=>{
  it("keeps clicks in order and closes an area once",()=>{
    const points=[[106,16],[106.001,16],[106,16.001]];
    const area=measureDrawing("area",points);
    assert.deepEqual(area.features[0]?.geometry,{type:"Polygon",coordinates:[[...points,points[0]]]});
    assert.equal(points.length,3);
    assert.equal(measureDrawing("area",points.slice(0,2)).features[0]?.geometry.type,"LineString");
  });
  it("retains routed geometry, waypoints and the provider contours together",()=>{
    const route=[[106,16],[107,17]];
    const drawn=navigationDrawing({route,stops:[route[0]],pin:null,areas:null});
    assert.deepEqual(drawn.features.map(f=>f.geometry.type),["LineString","Point","Point","Point"]);
    assert.deepEqual(navigationDrawing({route:[],stops:[],pin:null,areas:null}).features,[]);
  });
  it("adapts only renderer features from this layer and exact source revisions",()=>{
    const scope={id:"roads",source_id:"db",source:{content_revision:"r1",schema_revision:"s1"}};
    const props={ovgLayerId:"roads",ovgSourceId:"db",ovgContent:"r1",ovgSchema:"s1",ovgKey:"db:17",ovgFeatureId:"17",ovgColor:"#335555"};
    const features=[props,{...props,ovgContent:"stale"},{...props,ovgSourceId:"other"}].map(properties=>({
      type:"Feature",properties,geometry:{type:"Point",coordinates:[106,16]}}));
    const current=comparisonFeatures({type:"FeatureCollection",features},scope);
    assert.deepEqual(current.map(f=>f.id),["roads:db:17"]);
    assert.deepEqual(current.map(f=>f.properties),[
      {layerId:"roads",key:"db:17",ovgColor:"#335555",ovgWidth:undefined,ovgRadius:undefined,ovgOpacity:undefined}]);
  });
});
