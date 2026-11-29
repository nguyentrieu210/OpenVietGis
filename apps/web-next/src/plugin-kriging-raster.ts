import {writeArrayBuffer} from "geotiff";
type Obj=Record<string,unknown>;
const obj=(v:unknown):Obj|null=>v!==null&&typeof v==="object"&&!Array.isArray(v)?v as Obj:null;
const finite=(v:unknown):v is number=>typeof v==="number"&&Number.isFinite(v);
const dimension=(v:unknown):v is number=>finite(v)&&Number.isInteger(v)&&v>=2&&v<=32;
export type KrigingGrid={crs:number;width:number;height:number;bounds:[number,number,number,number];values:number[];variance:number[]};
/** Validate trusted broker output again before constructing a bounded local TIFF. */
export function parseKrigingGrid(value:unknown):KrigingGrid|null{
 const r=obj(value),g=obj(r?.grid);
 if(!r||r.schema!=="openvietgis.kriging.surface.v1"||r.effect!=="preview_only"||r.method!=="ordinary_kriging"||!g||
 !finite(r.crs)||![3857,3405,3406,5896,5897,5898,5899,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218].includes(r.crs)||
 !dimension(g.width)||!dimension(g.height)||g.row_order!=="north_to_south"||g.pixel_registration!=="area"||
 !Array.isArray(g.bounds)||g.bounds.length!==4||!g.bounds.every(x=>finite(x)&&Math.abs(x)<=30_000_000))return null;
 const [xmin,ymin,xmax,ymax]=g.bounds as [number,number,number,number];
 const dx=(xmax-xmin)/g.width,dy=(ymax-ymin)/g.height;
 if(dx<0.001||dy<0.001||!Array.isArray(g.pixel_size)||g.pixel_size.length!==2||g.pixel_size[0]!==dx||g.pixel_size[1]!==dy||
 (r.crs===3857&&g.bounds.some(x=>Math.abs(x)>20_037_508.342789244)))return null;
 const n=g.width*g.height;
 if(!Array.isArray(g.values)||g.values.length!==n||!g.values.every(finite)||!Array.isArray(g.model_variance)||g.model_variance.length!==n||!g.model_variance.every(x=>finite(x)&&x>=0))return null;
 return {crs:r.crs,width:g.width,height:g.height,bounds:[xmin,ymin,xmax,ymax],values:[...g.values],variance:[...g.model_variance]};
}
export type ProjectedRaster={crs:number;width:number;height:number;bounds:[number,number,number,number]};
export function encodeProjectedTiff(g:ProjectedRaster,values:Float64Array,nodata?:string):ArrayBuffer{
 const [xmin,ymin,xmax,ymax]=g.bounds;
 return writeArrayBuffer(values,{
 width:g.width,height:g.height,BitsPerSample:[64],SampleFormat:[3],SamplesPerPixel:[1],PhotometricInterpretation:1,
 ModelPixelScale:[(xmax-xmin)/g.width,(ymax-ymin)/g.height,0],ModelTiepoint:[0,0,0,xmin,ymax,0],
 GTModelTypeGeoKey:1,GTRasterTypeGeoKey:1,ProjectedCSTypeGeoKey:g.crs,...(nodata===undefined?{}:{GDAL_NODATA:nodata})
 });
}
export function encodeKrigingTiff(g:KrigingGrid,band:"prediction"|"variance"):ArrayBuffer{
 return encodeProjectedTiff(g,new Float64Array(band==="prediction"?g.values:g.variance));
}
