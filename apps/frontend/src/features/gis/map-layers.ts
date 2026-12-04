import {getSpatialFeature, readSpatialFeatures, type SpatialFeature} from "../../../../../packages/client-sdk/src/spatial";
import {loadMapViewport, type MapBounds} from "../../../../../packages/client-sdk/src/maps";
import type {workspaceClient} from "../../project-data";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {categoryColor, categoryKey, gradColor, gradClassIndex, matchesLayerView} from "../../../../web-next/src/LayerProperties";
import {ruleFor} from "../../../../web-next/src/symbology/rule-style";
import {dataDefinedPaint} from "../../../../web-next/src/symbology/data-defined-style";
import {featureKey, type StudioRow} from "../../../../web-next/src/studio-contract";
import {validFeatureIdentity, verifyFeaturePage, verifyReadContext} from "../../../../web-next/src/spatial-snapshot-guard";
import type * as ml from "../../../../web-next/src/map-surface";

type Client = ReturnType<typeof workspaceClient>;
function studioRow(entry: WorkbenchLayer, feature: SpatialFeature): StudioRow {
  const g=feature.geometry;
  return {feature, layer:entry.layer, color:entry.style.color, key:featureKey(entry.layer.source_id,feature.feature_id),
    geometry: feature.geometry_state==="present" && g ? {type:g.type,coordinates:g.coordinates} as StudioRow["geometry"] : null};
}
export function smallLayer(entry: WorkbenchLayer) {
  const s=entry.layer.source;
  return s.feature_count_state==="known" && s.feature_count!==null && s.feature_count<=1000;
}
export async function readStylePopulation(client: Client, entry: WorkbenchLayer, readAll=false, signal?:AbortSignal) {
  const {layer}=entry;
  const count=layer.source.feature_count;
  if(readAll && (layer.source.feature_count_state!=="known" || count===null || !Number.isSafeInteger(count) || count<0 || count>2000))
    throw Error("Phân lớp tương tác cần số lượng đã xác minh, tối đa 2.000 đối tượng.");
  const rows:StudioRow[]=[],seen=new Set<string>(),cursors=new Set<string>();
  let after:string|null=null;
  do {
    signal?.throwIfAborted();
    const page=await readSpatialFeatures(client,layer.organization_id,layer.project_id,layer.id,{
      content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,include_geometry:true,response_crs:4326,
      limit:1000,after_feature_id:after??undefined});
    signal?.throwIfAborted();
    const ids=verifyFeaturePage(page,layer,layer.organization_id,layer.project_id,1000,seen,cursors);
    for(const id of ids)seen.add(id);
    rows.push(...page.items.map(f=>studioRow(entry,f)));
    after=page.next_after_feature_id;
    if(after)cursors.add(after);
  }while(readAll && after);
  return {rows,complete:!after && rows.length===count};
}
export async function loadLayerDrawing(client: Client, entry: WorkbenchLayer,
  bounds: MapBounds, signal: AbortSignal) {
  const {layer, style, view} = entry;
  const {organization_id: org, project_id: pid, source} = layer;
  const pins = {content_revision: source.content_revision, schema_revision: source.schema_revision};
  const result = (fid: string, geometry: NonNullable<StudioRow["geometry"]>, attributes?: StudioRow["feature"]["attributes"]) => {
    const key = featureKey(source.id, fid);
    const values = attributes ?? {};
    const color = view.renderer === "categorized" ? categoryColor(categoryKey(values[view.categoryField]), view)
      : view.renderer === "graduated" ? gradColor(gradClassIndex(values[view.gradField], view.gradBreaks), view)
      : view.renderer === "rules" ? ruleFor(values, view.rules ?? [], source.schema.fields)?.color ?? style.color : style.color;
    const paint={...style, color, opacity: style.opacity * view.opacity, ...dataDefinedPaint(view.dataDefined, values, source.schema.fields, view.opacity)};
    return {type: "Feature" as const, id: fid, geometry, properties: {
      ...values, ovgFeatureId: fid, ovgLayerId: layer.id, ovgKey: key, ovgSelectable: view.selectable,
      ovgSourceId:source.id, ovgContent:source.content_revision, ovgSchema:source.schema_revision,
      ovgColor:paint.color, ovgOpacity:paint.opacity, ovgWidth:paint.width, ovgRadius:paint.radius
    }};
  };
  let rows: StudioRow[] = [];
  if (smallLayer(entry)) {
    const page = await readStylePopulation(client,entry);
    signal.throwIfAborted();
    rows=page.rows.filter(r=>r.geometry && matchesLayerView(r,view));
    return {rows, partial: !page.complete, features: rows.map(r=>result(r.feature.feature_id, r.geometry!, r.feature.attributes))};
  }
  const [west, south, east, north] = bounds;
  const page = await loadMapViewport(client, org, pid, layer.id, {...pins, west, south, east, north, limit: 1000}, signal);
  verifyReadContext(page.context, layer, org, pid);
  if(page.items.length>1000 || new Set(page.items.map(i=>i.feature_id)).size!==page.items.length ||
    page.items.some(i=>!i.feature_id || i.geometry.coordinate_reference?.code!==4326))throw Error("Invalid viewport identity or CRS");
  if(entry.attributeDrawing) {
    // Large sources are sampled inside the actual viewport. Never invent attributes for rules or labels.
    const ids=page.items.slice(0,64);
    for(let start=0;start<ids.length;start+=4){
      signal.throwIfAborted();
      const group=await Promise.all(ids.slice(start,start+4).map(async item=>{
        const detail=await getSpatialFeature(client,org,pid,layer.id,item.feature_id,{...pins,include_geometry:true,response_crs:4326},signal);
        verifyReadContext(detail.context,layer,org,pid);
        if(detail.feature.feature_id!==item.feature_id || !validFeatureIdentity(detail.feature))throw Error("Invalid feature identity");
        return studioRow(entry,detail.feature);
      }));
      rows.push(...group.filter(r=>r.geometry && matchesLayerView(r,view)));
    }
    return {rows,partial:!page.complete || ids.length<page.items.length,features:rows.map(r=>result(r.feature.feature_id,r.geometry!,r.feature.attributes))};
  }
  return {rows, partial: !page.complete, features: page.items.map(item => result(item.feature_id, item.geometry))};
}

export function drawSpec(source: string, entry: WorkbenchLayer): ml.LayerSpecification {
  const {layer, view} = entry;
  const base = {source, id: source, minzoom: view.minZoom, maxzoom: view.maxZoom};
  const color: ["get", string] = ["get", "ovgColor"];
  const number = (key: string): ["get", string] => ["get", key];
  if (layer.source.schema.geometry_family === "Point")
    return {...base, type: "circle", paint: {"circle-radius": number("ovgRadius"), "circle-color": color, "circle-opacity": number("ovgOpacity")}};
  if (layer.source.schema.geometry_family === "Polygon")
    return {...base, type: "fill", paint: {"fill-color": color, "fill-opacity": number("ovgOpacity")}};
  return {...base, type: "line", paint: {"line-width": number("ovgWidth"), "line-color": color, "line-opacity": number("ovgOpacity")}};
}

export function highlight(m: ml.Map, id: string, entry: WorkbenchLayer, selected: ReadonlySet<string> | undefined) {
  if (!m.getLayer(id)) return;
  const paint = entry.layer.source.schema.geometry_family === "Point" ? "circle-color"
    : entry.layer.source.schema.geometry_family === "Polygon" ? "fill-color" : "line-color";
  m.setPaintProperty(id, paint, selected?.size
    ? ["case", ["in", ["get", "ovgKey"], ["literal", [...selected]]], "#e88912", ["get", "ovgColor"]]
    : ["get", "ovgColor"]);
}
