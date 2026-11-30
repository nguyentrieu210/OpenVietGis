import {draftError,validXY} from '../editing/digitizing';
import {canonicalSnap} from './canonicalSnap';
import type {XY,SnapMode} from '../SnapMath';
export type DrawKind='point'|'line'|'polygon';
export type SnapSettings={enabled:boolean;mode:Exclude<SnapMode,'perpendicular'>;tolerance:number};
export function previewGeometry(kind:DrawKind,flat:readonly number[]):GeoJSON.Geometry|null{
 if(flat.length<2||flat.length%2||flat.length>8190)return null;
 const xy=Array.from({length:flat.length/2},(_,i):XY=>[flat[i*2]!,flat[i*2+1]!]);if(!xy.every(validXY))return null;
 return xy.length===1?{type:'Point',coordinates:xy[0]!}:kind==='polygon'&&xy.length>=3?{type:'Polygon',coordinates:[[...xy,xy[0]!]]}:{type:'LineString',coordinates:xy};
}
export function validateDrawing(kind:DrawKind,flat:readonly number[]){
 const count=flat.length/2;const g=previewGeometry(kind,flat);
 if(!g||count<(kind==='polygon'?3:kind==='line'?2:1)||(kind==='point'&&count!==1))throw Error('Bản nháp hình học chưa đủ đỉnh hoặc tọa độ không hợp lệ');
 const error=draftError(g);if(error)throw Error(error);return g;
}
export function snapLocalPoint(features:readonly GeoJSON.Feature[],raw:XY,settings:SnapSettings,project:(p:XY)=>XY,unproject:(p:XY)=>XY,exclude?:string){
 if(!settings.enabled||!validXY(raw))return undefined;
 // Only canonical, revision-scoped IPC geometry; never rendered MVT fragments.
 const geometries=features.filter(f=>(exclude===undefined||f.id!==exclude)&&f.geometry&&f.geometry.type!=='GeometryCollection').map(f=>f.geometry);
 return canonicalSnap(geometries,project(raw),project,unproject,settings.mode,settings.tolerance);
}
export function hasUnsavedFields(record:{attributes:unknown;geometry:unknown}|undefined,attributes:string,geometry:string){return !!record&&(attributes!==JSON.stringify(record.attributes,null,2)||geometry!==JSON.stringify(record.geometry,null,2))}
