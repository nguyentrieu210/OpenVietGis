// Stored raster XYZ tiles drawn read-only under a CAD drawing (SPEC 102 FR-007). Pure: no fetch or React.
import {cadToDisplay,displayToCad} from "@openvietgis/spatial-workspace/spatial-reference";
import type {CadPlacement,SpatialReference} from "@openvietgis/spatial-workspace/spatial-reference";
import {project3857,WEB_WORLD} from "@openvietgis/spatial-workspace/terrain";
import type {DxfView} from "./native-dxf.ts";

export type UnderlayTile={z:number;x:number;y:number;size:number;transform:string};
const TILE_PX=256;

/** Tiles covering view ∩ raster bounds. Each tile is an <image x=0 y=0 width=size height=size> whose local (i,j)
 * is the EPSG:3857 point (minx+i,maxy−j); transform maps it into the viewer's SVG (x,−y) drawing coordinates. */
export function planRasterUnderlay(placement:CadPlacement,view:DxfView,raster:{reference:SpatialReference;bounds:readonly number[];maxzoom:number},opts:{pixelWidth:number;maxTiles?:number}):{ok:true;z:number;tiles:UnderlayTile[]}|{ok:false;reason:"unsupported"|"outside"|"limit"}{
 const ref=raster?.reference,b=raster?.bounds;
 if(!placement||ref?.kind!=="raster-image"||!ref.capabilities.includes("render")||!Number.isInteger(raster.maxzoom)||raster.maxzoom<0)return {ok:false,reason:"unsupported"};
 if(!Array.isArray(b)||b.length!==4||!b.every(Number.isFinite)||b[0]!>=b[2]!||b[1]!>=b[3]!)return {ok:false,reason:"unsupported"};
 if(![view?.x,view?.y,view?.w,view?.h,opts?.pixelWidth].every(Number.isFinite)||!(view.w>0&&view.h>0&&opts.pixelWidth>0))return {ok:false,reason:"unsupported"};
 const maxTiles=opts.maxTiles??64,svg=(X:number,Y:number)=>{const [x,y]=displayToCad(placement,[X,Y]);return [x,-y] as const};
 try{
  const corners=[[view.x,view.y],[view.x+view.w,view.y],[view.x,view.y+view.h],[view.x+view.w,view.y+view.h]].map(([x,y])=>cadToDisplay(placement,[x!,-y!]));
  const xs=corners.map(c=>c[0]),ys=corners.map(c=>c[1]),clamp=(v:number)=>Math.min(WEB_WORLD,Math.max(-WEB_WORLD,v));
  const [rx0,ry0]=project3857(b[0]!,b[1]!),[rx1,ry1]=project3857(b[2]!,b[3]!);
  const x0=Math.max(Math.min(...xs),clamp(rx0)),x1=Math.min(Math.max(...xs),clamp(rx1)),y0=Math.max(Math.min(...ys),clamp(ry0)),y1=Math.min(Math.max(...ys),clamp(ry1));
  if(!(x0<x1&&y0<y1))return {ok:false,reason:"outside"};
  const metresPerPixel=Math.hypot(corners[1]![0]-corners[0]![0],corners[1]![1]-corners[0]![1])/opts.pixelWidth;
  let z=Math.min(Math.max(Math.round(Math.log2(2*WEB_WORLD/(TILE_PX*metresPerPixel))),0),Math.min(raster.maxzoom,20));
  for(;z>=0;z--){
   const n=2**z,size=2*WEB_WORLD/n,cell=(v:number)=>Math.min(n-1,Math.max(0,v));
   const tx0=cell(Math.floor((x0+WEB_WORLD)/size)),tx1=cell(Math.ceil((x1+WEB_WORLD)/size)-1),ty0=cell(Math.floor((WEB_WORLD-y1)/size)),ty1=cell(Math.ceil((WEB_WORLD-y0)/size)-1);
   if((tx1-tx0+1)*(ty1-ty0+1)>maxTiles)continue;
   const tiles:UnderlayTile[]=[];
   for(let y=ty0;y<=ty1;y++)for(let x=tx0;x<=tx1;x++){
    const minx=x*size-WEB_WORLD,maxy=WEB_WORLD-y*size,[e,f]=svg(minx,maxy),[rx,ry]=svg(minx+size,maxy),[bx,by]=svg(minx,maxy-size);
    // Linear part from tile edges in doubles; the SVG only carries drawing-unit offsets, never raw 3857 values.
    tiles.push({z,x,y,size,transform:`matrix(${(rx-e)/size} ${(ry-f)/size} ${(bx-e)/size} ${(by-f)/size} ${e} ${f})`});
   }
   return {ok:true,z,tiles};
  }
 }catch{} // Points beyond the contract's coordinate bound (e.g. a world tile in mm) cannot be drawn.
 return {ok:false,reason:"limit"};
}

export const rasterTilePath=(org:string,pid:string,rasterId:string,t:{z:number;x:number;y:number})=>
 "/organizations/"+encodeURIComponent(org)+"/projects/"+encodeURIComponent(pid)+"/raster/layers/"+encodeURIComponent(rasterId)+"/tiles/"+t.z+"/"+t.x+"/"+t.y+".png";
