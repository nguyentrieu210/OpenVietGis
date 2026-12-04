import type {Map as MapSurface} from "../../../../web-next/src/map-surface";
import type {StoredRaster} from "../../../../web-next/src/raster/ProjectRaster";
import {defaultRasterDisplay,rasterPaint} from "../../../../web-next/src/raster/raster-contract";

/** Display one validated catalog item until the tool closes or the scope changes. */
export function attachRasterTile(map:MapSurface, raster:StoredRaster, tileUrl:string, report=(message:string)=>{}) {
  const id="ovg-project-raster-"+raster.id;
  const remove=()=>{
    if(map.getLayer(id))map.removeLayer(id);
    if(map.getSource(id))map.removeSource(id);
  };
  const draw=()=>{
    try {
      if(!map.getSource(id))map.addSource(id,{type:"raster",tiles:[tileUrl],tileSize:256,bounds:raster.bounds,maxzoom:raster.maxzoom});
      if(!map.getLayer(id)){
        const above=map.getStyle().layers.find(layer=>layer.id!=="paper" && !layer.id.startsWith("basemap-"));
        map.addLayer({id,type:"raster",source:id,paint:rasterPaint(defaultRasterDisplay)},above?.id);
      }
    } catch(e){remove();report(e instanceof Error ? e.message : String(e));}
  };
  const onError=(event:{sourceId?:string;error?:{message?:string}})=>{
    if(event.sourceId===id)report(event.error?.message ?? "Không tải được tile raster.");
  };
  draw();map.on("style.load",draw);map.on("error",onError);
  return ()=>{map.off("style.load",draw);map.off("error",onError);remove();};
}
