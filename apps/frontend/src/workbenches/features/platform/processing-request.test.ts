import {describe,it,expect} from "vitest";
import type {SpatialLayer,ProcessingJob} from "@openvietgis/client-sdk";
import {processingRequest,processingLayer,readPendingProcessing,verifyProcessingReceipt,supportedAlgorithm,reprojectTargets,crsTargetLabel,overlayAlgorithm,analysisParameters,analysisToolList,analysisFamiliesOk,type Algorithm} from "./processing-request";
const layer=(id:string,family="Point")=>({id,source_id:"source-"+id,lifecycle:"active",capabilities:[{name:"feature_read",available:true,actor_authorized:true}],source:{lifecycle:"active",validation_state:"ready",stored_crs:{code:4326},feature_count:12,content_revision:"a".repeat(64),schema_revision:"b".repeat(64),schema:{geometry_family:family,fields:[{field_id:"zone",name:"Zone"}]}}}) as unknown as SpatialLayer;
const op="12345678-1234-1234-1234-123456789abc";
const build=(algo:Algorithm,a=layer("a"),b?:SpatialLayer,d="100",s="8",g="")=>processingRequest(algo,a,b,d,s,g,"Output",op);
describe("processing job request",()=>{
 it("uses authorized ready layers and supported registry IDs",()=>{
  expect(processingLayer(layer("a"))).toBe(true);
  expect(processingLayer({...layer("a"),capabilities:[]})).toBe(false);
  expect(supportedAlgorithm("union")).toBe(true);
  expect(supportedAlgorithm("unimplemented")).toBe(false);
  expect(()=>processingRequest("buffer",undefined,undefined,"100","8","","Output",op)).toThrow();
 });
 it("validates buffer, polygon clip and schema dissolve",()=>{
  expect(build("buffer").parameters).toEqual({distance_meters:100,quad_segs:8});
  expect(()=>build("buffer",layer("a"),undefined,"","8")).toThrow();
  expect(()=>build("buffer",layer("a"),undefined,"1","2.5")).toThrow();
  expect(()=>build("clip",layer("a"),layer("b"))).toThrow();
  expect(build("clip",layer("a"),layer("b","Polygon")).overlay_layer_id).toBe("b");
  expect(()=>build("clip",layer("a"),{...layer("b","Polygon"),source_id:"source-a"})).toThrow();
  expect(build("dissolve",layer("a"),undefined,"","8","zone").parameters).toEqual({group_by_field:"zone"});
  expect(()=>build("dissolve",layer("a"),undefined,"","8","missing")).toThrow();
 });
 it("recovers exact pending operation, rejects corrupt receipts",()=>{
  const request=build("buffer");
  expect(readPendingProcessing(JSON.stringify(request))).toEqual(request);
  expect(readPendingProcessing(JSON.stringify({...request,parameters:{distance_meters:0,quad_segs:8}}))).toBeNull();
  expect(readPendingProcessing(JSON.stringify({...request,algorithm_id:"union"}))).toBeNull();
  const job={id:"job1",operation_id:op,algorithm_id:"buffer",output_name:"Output",status:"queued",output_crs:4326,engine_version:"PostGIS/test",attempt_count:1,output_source_id:null,output_layer_id:null,feature_count:null,created_at:"2026-11-28T00:00:00Z",completed_at:null,input_refs:{input_source_id:"source-a",input_content_revision:"a".repeat(64),input_schema_revision:"b".repeat(64)}} satisfies ProcessingJob;
  expect(verifyProcessingReceipt(job,request)).toBe(job);
  expect(()=>verifyProcessingReceipt({...job,input_refs:{}},request)).toThrow();
  expect(readPendingProcessing(JSON.stringify({...request,expected_input:{...request.expected_input,content_revision:"stale"}}))).toBeNull();
  expect(()=>verifyProcessingReceipt({...job,operation_id:"other"},request)).toThrow();
 });
});

it("requires both source pins for Difference and Intersection",()=>{
 for(const algo of ["difference","intersection"] as const){
  expect(()=>build(algo)).toThrow();
  const r=build(algo,layer("a"),layer("b","Polygon"));
  expect(r.expected_input?.source_id).toBe("source-a");
  expect(r.expected_overlay?.source_id).toBe("source-b");
  expect(r.parameters).toEqual({});
  expect(readPendingProcessing(JSON.stringify(r))).toEqual(r);
  expect(readPendingProcessing(JSON.stringify({...r,expected_overlay:undefined}))).toBeNull();
 }
});

it("validates and restores union, reproject and spatial join options",()=>{
 const a=layer("a","Polygon"), b=layer("b","Polygon");
 const u=build("union",a,b);expect(readPendingProcessing(JSON.stringify(u))).toEqual(u);
 expect(()=>build("union",layer("a"),b)).toThrow();
 const r=processingRequest("reproject",a,undefined,"","","","Projected",op,{targetSrid:3857});
 expect(readPendingProcessing(JSON.stringify(r))).toEqual(r);
 expect(()=>processingRequest("reproject",a,undefined,"","","","Projected",op,{targetSrid:3405})).toThrow();
 const j=processingRequest("spatial_join",a,layer("b"),"","","","Joined",op,{predicate:"contains",joinType:"inner",matchMode:"first"});
 expect(j.parameters).toEqual({predicate:"contains",join_type:"inner",match_mode:"first"});
 expect(readPendingProcessing(JSON.stringify(j))).toEqual(j);
 expect(readPendingProcessing(JSON.stringify({...j,parameters:{...j.parameters,predicate:"sql"}}))).toBeNull();
});

it("rejects altered persisted parameters and mismatched reprojection receipt",()=>{
 const a=layer("a","Polygon"), b=layer("b","Polygon");
 const u=build("union",a,b);
 expect(readPendingProcessing(JSON.stringify({...u,parameters:{unsupported:true}}))).toBeNull();
 expect(readPendingProcessing(JSON.stringify({...u,expected_overlay:u.expected_input}))).toBeNull();
 const r=processingRequest("reproject",a,undefined,"","","","Projected",op,{targetSrid:3857});
 const job={id:"job",operation_id:op,algorithm_id:"reproject",output_name:"Projected",status:"queued",output_crs:3857,engine_version:"PostGIS/test",attempt_count:1,output_source_id:null,output_layer_id:null,feature_count:null,created_at:"2026-11-28T00:00:00Z",completed_at:null,input_refs:{input_source_id:r.expected_input!.source_id,input_content_revision:r.expected_input!.content_revision,input_schema_revision:r.expected_input!.schema_revision}} as ProcessingJob;
 expect(verifyProcessingReceipt(job,r)).toBe(job);
 expect(()=>verifyProcessingReceipt({...job,output_crs:4326},r)).toThrow();
});

it("supports native VN-2000 projection targets but not unsupported datum transitions",()=>{
 const a=layer("a");const native={...a,source:{...a.source,stored_crs:{...a.source.stored_crs!,code:4756 as const}}};
 expect(reprojectTargets(4756)).toContain(3405);expect(reprojectTargets(4756)).toContain(9218);
 const req=processingRequest("reproject",native,undefined,"","","","Projected",op,{targetSrid:3405});
 expect(readPendingProcessing(JSON.stringify(req))).toEqual(req);
 const projected={...native,source:{...native.source,stored_crs:{...native.source.stored_crs!,code:3405 as const}}};
 expect(reprojectTargets(3405)).toContain(4326); // server still requires verified regional provenance
 expect(()=>processingRequest("buffer",projected,undefined,"100","8","","Buffer",op)).toThrow();
});

it("builds SPEC 089 requests with registry families, defaults and exact parameters",()=>{
 expect(analysisToolList.map(([id])=>id)).toEqual(["symmetric_difference","merge_layers","centroids","convex_hull","simplify","smooth","densify","line_intersections","count_points_in_polygon","nearest_neighbour","points_along_lines","locate_points_on_lines","dbscan","kmeans","voronoi","delaunay","distance_matrix","hotspot","kde_heatmap","idw","kriging","split_by_attribute","topology_check"]);
 for(const [id] of analysisToolList)expect(supportedAlgorithm(id)).toBe(true);
 expect(overlayAlgorithm("count_points_in_polygon")).toBe(true);expect(overlayAlgorithm("dbscan")).toBe(false);
 const run=(algo:Algorithm,a:SpatialLayer,b?:SpatialLayer,values:Record<string,string>={})=>processingRequest(algo,a,b,"","","","Output",op,{values});
 const s=run("smooth",layer("a","LineString"));expect(s.parameters).toEqual({iterations:1});expect(readPendingProcessing(JSON.stringify(s))).toEqual(s);
 expect(run("simplify",layer("a","Polygon"),undefined,{tolerance:"2.5"}).parameters).toEqual({tolerance:2.5});
 expect(()=>run("simplify",layer("a","Polygon"))).toThrow();
 expect(()=>run("simplify",layer("a","Point"),undefined,{tolerance:"1"})).toThrow();
 expect(()=>run("smooth",layer("a","LineString"),undefined,{iterations:"1.5"})).toThrow();
 const d=run("dbscan",layer("a"),undefined,{eps:"10"});expect(d.parameters).toEqual({eps:10,min_points:5});expect(d.overlay_layer_id).toBeNull();
 const c=run("count_points_in_polygon",layer("a","Polygon"),layer("b","Point"));expect(c.overlay_layer_id).toBe("b");expect(readPendingProcessing(JSON.stringify(c))).toEqual(c);
 expect(()=>run("count_points_in_polygon",layer("a","Polygon"),layer("b","Polygon"))).toThrow();
 expect(()=>run("merge_layers",layer("a","Point"),layer("b","LineString"))).toThrow();
 expect(run("merge_layers",layer("a","Point"),layer("b","Point")).parameters).toEqual({});
 expect(()=>run("nearest_neighbour",layer("a"))).toThrow();
 expect(readPendingProcessing(JSON.stringify({...d,parameters:{eps:"10",min_points:5}}))).toBeNull();
 expect(readPendingProcessing(JSON.stringify({...d,parameters:{eps:10,min_points:5,extra:1}}))).toBeNull();
 expect(analysisParameters("kmeans",{clusters:101})).toBeNull();expect(analysisParameters("kmeans",{})).toEqual({clusters:5});
});

it("builds SPEC 095 requests with field, text, choice and nullable parameters",()=>{
 const typed=(id:string,family="Point")=>{const l=layer(id,family) as SpatialLayer;return {...l,source:{...l.source,schema:{...l.source.schema,fields:[{field_id:"v",name:"V",type:"decimal"},{field_id:"kind",name:"Kind",type:"text"}]}}} as unknown as SpatialLayer};
 const run=(algo:Algorithm,a:SpatialLayer,values:Record<string,string>={},b?:SpatialLayer)=>processingRequest(algo,a,b,"","","","Output",op,{values});
 const h=run("hotspot",typed("a","Polygon"),{field:"v",distance:"100"});
 expect(h.parameters).toEqual({field:"v",weights:"distance_band",distance:100,neighbours:8});expect(readPendingProcessing(JSON.stringify(h))).toEqual(h);
 expect(()=>run("hotspot",typed("a"),{field:"v"})).toThrow(); // distance band needs a distance
 expect(run("hotspot",typed("a"),{field:"v",weights:"k_nearest",neighbours:"3"}).parameters).toEqual({field:"v",weights:"k_nearest",neighbours:3});
 expect(()=>run("hotspot",typed("a"),{field:"v",weights:"queen",distance:"1"})).toThrow();
 expect(()=>run("hotspot",typed("a"),{field:"kind",distance:"1"})).toThrow(); // text field is not numeric
 expect(()=>run("idw",typed("a"),{field:"missing",cell_size:"10"})).toThrow();
 expect(run("idw",typed("a"),{field:" v ",cell_size:"10"}).parameters).toEqual({field:"v",cell_size:10,power:2});
 const s=run("split_by_attribute",typed("a","LineString"),{field:"kind",value:" road "});
 expect(s.parameters).toEqual({field:"kind",value:" road "});expect(readPendingProcessing(JSON.stringify(s))).toEqual(s);
 expect(()=>run("split_by_attribute",typed("a"),{field:"kind"})).toThrow();
 expect(()=>run("kde_heatmap",typed("a","Polygon"),{radius:"1",cell_size:"1"})).toThrow();
 expect(run("topology_check",typed("a","Polygon")).parameters).toEqual({});
 const m=run("distance_matrix",typed("a"),{max_targets:"2"},typed("b"));expect(m.overlay_layer_id).toBe("b");expect(m.parameters).toEqual({max_targets:2});
 expect(analysisFamiliesOk("distance_matrix","Point","Polygon")).toBe(false);
 expect(analysisParameters("hotspot",{field:"v",distance:null,weights:"k_nearest"})).toEqual({field:"v",weights:"k_nearest",neighbours:8});
 expect(analysisParameters("split_by_attribute",{field:"",value:"x"})).toBeNull();
 expect(analysisParameters("split_by_attribute",{field:"kind",value:1})).toBeNull();
 expect(readPendingProcessing(JSON.stringify({...h,parameters:{...h.parameters,distance:"100"}}))).toBeNull();
});

describe("crsTargetLabel",()=>{
 const registry={organization_id:"o",project_id:"p",profiles:[{code:4756,name:"VN-2000"}],transformations:[{source_code:4326,target_code:4756,operation_id:"op",method:"Helmert 7",validated_area:"VN",tolerance:0.5,tolerance_unit:"metre",evidence_id:"e"}]} as never;
 it("names the CRS and shows the approved edge",()=>{expect(crsTargetLabel(4756,4326,registry)).toBe("EPSG:4756 VN-2000 · Helmert 7 ±0.5 m")});
 it("keeps the static caveats without a registry or edge",()=>{
  expect(crsTargetLabel(4326,4756)).toBe("EPSG:4326 · cần kiểm chứng datum");
  expect(crsTargetLabel(3405,4756,registry)).toBe("EPSG:3405 · phép chiếu gốc");
  expect(crsTargetLabel(3857,4326)).toBe("EPSG:3857");
 });
});
