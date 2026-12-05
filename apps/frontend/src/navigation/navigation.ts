import type {GeographicTarget} from "@openvietgis/spatial-workspace/maplibre3d";

export type Point = [number, number];
export type Place = {label:string;point:Point;extent?:number[]|null;osm_id?:number;osm_type?:string;source:string;attribution?:string};
export type Places = {items:Place[];crs:string;attribution:string};
export type Maneuver = {instruction:string;length:number;time:number;type?:number|string;street_names?:string[];roundabout_exit_count?:number};
export type RouteTrip = {summary:{length:number;time:number};legs:{shape:string;maneuvers?:Maneuver[]}[]};
export type RouteResult = {
 source?:string;
 route:{trip:RouteTrip;alternates?:{trip:RouteTrip}[]};
 attribution:string;
 alternatives_supported?:boolean;
};
export function validPoint(p:unknown):p is Point{return Array.isArray(p)&&p.length===2&&p.every(Number.isFinite)&&Math.abs(p[0])<=180&&Math.abs(p[1])<=85.05112878}
export function placeTarget(place: Place): GeographicTarget | null {
 if (!validPoint(place.point)) return null;
 const extent = place.extent;
 if (Array.isArray(extent) && extent.length === 4) {
  const first = extent.slice(0, 2), last = extent.slice(2);
  if (validPoint(first) && validPoint(last) && first[0] !== last[0] && first[1] !== last[1]) {
   const [west, verticalA] = first, [east, verticalB] = last;
   return {
    point: place.point,
    extent: [west, Math.min(verticalA, verticalB), east, Math.max(verticalA, verticalB)],
   };
  }
 }
 return {point: place.point};
}
export function parsePoint(text:string):Point|null{
 const m=/^\s*([+-]?(?:\d+(?:\.\d+)?|\.\d+))\s*[,;]\s*([+-]?(?:\d+(?:\.\d+)?|\.\d+))\s*$/.exec(text);
 if(!m)return null;const p:Point=[Number(m[1]),Number(m[2])];return validPoint(p)?p:null;
}
export function decodeRoute(shape:string):Point[]{
 let index=0,lat=0,lon=0;const points:Point[]=[];
 const read=()=>{let result=0,shift=0,b:number;do{if(index>=shape.length||shift>30)throw Error("Hình học tuyến không hợp lệ");b=shape.charCodeAt(index++)-63;if(b<0||b>63)throw Error("Hình học tuyến không hợp lệ");result|=(b&31)<<shift;shift+=5}while(b>=32);return result&1?~(result>>>1):result>>>1};
 while(index<shape.length){lat+=read();lon+=read();const p:Point=[lon/1e6,lat/1e6];if(!validPoint(p))throw Error("Tọa độ tuyến không hợp lệ");points.push(p)}
 return points;
}
