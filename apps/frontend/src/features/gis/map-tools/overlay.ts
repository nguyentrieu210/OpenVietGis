import type {StudioFeatureCollection as FeatureCollection} from "../../../../../web-next/src/studio-contract";
import type {Point} from "../../../../../web-next/src/navigation/navigation";
import type {IsochroneAreas} from "../../../../../web-next/src/navigation/network-analysis";
import type {GeoJSONSource,Map as MapSurface} from "../../../../../web-next/src/map-surface";

type Feature=FeatureCollection["features"][number];
const feature=(geometry:Feature["geometry"]):Feature=>({type:"Feature",properties:{},geometry});
export type MeasureMode="distance"|"area";
export type NavigationDrawing={route:Point[];stops:Point[];pin:Point|null;areas:IsochroneAreas|null};
export const emptyNavigation:NavigationDrawing={route:[],stops:[],pin:null,areas:null};

export function measureDrawing(mode:MeasureMode,points:Point[]):FeatureCollection {
  const features:Feature[]=[];
  if(mode==="area" && points.length>=3)features.push(feature({type:"Polygon",coordinates:[[...points,points[0]!]]}));
  else if(points.length>=2)features.push(feature({type:"LineString",coordinates:points}));
  for(const point of points)features.push(feature({type:"Point",coordinates:point}));
  return {type:"FeatureCollection",features};
}

export function navigationDrawing({route,stops,pin,areas}:NavigationDrawing):FeatureCollection {
  const features:Feature[]=[...(areas?.features??[])];
  if(route.length>=2){
    features.push(feature({type:"LineString",coordinates:route}));
    for(const point of [route[0]!,...stops,route.at(-1)!])features.push(feature({type:"Point",coordinates:point}));
  }else if(pin)features.push(feature({type:"Point",coordinates:pin}));
  return {type:"FeatureCollection",features};
}

/** This transient overlay has no project source ID and never enters picking, writes or sync. */
export function drawToolOverlay(map:MapSurface,data:FeatureCollection,source="ovg-workbench-map-tool"){
  const fill=source+"-area",line=source+"-path",points=source+"-points";
  const restore=()=>{
    if(!map.isStyleLoaded() || !data.features.length)return;
    if(!map.getSource(source))map.addSource(source,{type:"geojson",data});
    if(!map.getLayer(fill))map.addLayer({id:fill,source,type:"fill",filter:["==",["geometry-type"],"Polygon"],
      paint:{"fill-color":"#1677ff","fill-opacity":0.22}});
    if(!map.getLayer(line))map.addLayer({id:line,source,type:"line",filter:["!=",["geometry-type"],"Point"],
      paint:{"line-color":"#1677ff","line-width":3}});
    if(!map.getLayer(points))map.addLayer({id:points,source,type:"circle",filter:["==",["geometry-type"],"Point"],
      paint:{"circle-color":"#1677ff","circle-radius":5,"circle-stroke-width":1,"circle-stroke-color":"white"}});
  };
  const existing=map.getSource(source) as GeoJSONSource|undefined;
  existing?.setData(data);
  restore();map.on("styledata",restore);map.once("idle",restore);
  return ()=>{
    map.off("styledata",restore);map.off("idle",restore);
    if(!map.getStyle())return;
    for(const id of [points,line,fill])if(map.getLayer(id))map.removeLayer(id);
    if(map.getSource(source))map.removeSource(source);
  };
}
