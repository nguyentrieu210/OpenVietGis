import {encodeProjectedTiff,type ProjectedRaster} from "./plugin-kriging-raster";
type Obj=Record<string,unknown>;
const obj=(v:unknown):Obj|null=>v!==null&&typeof v==="object"&&!Array.isArray(v)?v as Obj:null;
const finite=(v:unknown):v is number=>typeof v==="number"&&Number.isFinite(v);
const dimension=(v:unknown):v is number=>finite(v)&&Number.isInteger(v)&&v>=1&&v<=32;
export type WarpGrid=ProjectedRaster & {values:(number|null)[];validCells:number;resampling:"nearest"|"bilinear";rmse:number};
export function parseWarpGrid(value:unknown):WarpGrid|null{
 const r=obj(value),g=obj(r?.grid);
 if(!r||r.schema!=="openvietgis.affine.raster.v1"||r.effect!=="preview_only"||r.method!=="affine_inverse_warp"||
 (r.resampling!=="nearest"&&r.resampling!=="bilinear")||!finite(r.rmse_map_units)||r.rmse_map_units<0||!g||
 !finite(r.crs)||![3857,3405,3406,5896,5897,5898,5899,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218].includes(r.crs)||
 !dimension(g.width)||!dimension(g.height)||g.row_order!=="north_to_south"||g.pixel_registration!=="area"||g.nodata!==null||
 !Array.isArray(g.bounds)||g.bounds.length!==4||!g.bounds.every(x=>finite(x)&&Math.abs(x)<=30_000_000))return null;
 const [xmin,ymin,xmax,ymax]=g.bounds as [number,number,number,number];
 const dx=(xmax-xmin)/g.width,dy=(ymax-ymin)/g.height;
 if(dx<0.001||dy<0.001||!Array.isArray(g.pixel_size)||g.pixel_size.length!==2||g.pixel_size[0]!==dx||g.pixel_size[1]!==dy||
 (r.crs===3857&&g.bounds.some(x=>Math.abs(x)>20_037_508.342789244)))return null;
 if(!Array.isArray(g.values)||g.values.length!==g.width*g.height||!g.values.every(x=>x===null||(finite(x)&&Math.abs(x)<=1e12+0.001)))return null;
 const validCells=g.values.filter(x=>x!==null).length;
 if(validCells===0||r.valid_cells!==validCells)return null;
 return {crs:r.crs,width:g.width,height:g.height,bounds:[xmin,ymin,xmax,ymax],values:[...g.values],validCells,resampling:r.resampling,rmse:r.rmse_map_units};
}
export function encodeWarpTiff(g:WarpGrid):ArrayBuffer{
 // Outside the accepted source value domain, exactly representable in Float64.
 const nodata=-1e100;
 return encodeProjectedTiff(g,new Float64Array(g.values.map(x=>x??nodata)),String(nodata));
}
