import type {ApiClient} from "../../../../../../packages/client-sdk/src/http";
import type {Map as MapSurface} from "../../../../../web-next/src/map-surface";
import {placeTarget,validPoint,type Place,type Places} from "../../../../../web-next/src/navigation/navigation";

export function placeTerm(query:string){
  return /^(?:place|địa chỉ|dia chi|địa điểm|dia diem)\s*:\s*(.*)$/iu.exec(query.trim())?.[1]?.trim() ?? null;
}
export async function geocodePlaces(client:ApiClient,term:string,signal:AbortSignal){
  if(term.length<2 || term.length>200)throw Error("Nhập địa chỉ dài từ 2 đến 200 ký tự.");
  // The project camera and local search entries are unnecessary for an explicit address.
  const response=await client.request<Places>("/search?"+new URLSearchParams({q:term}),{signal,cache:"no-store"});
  signal.throwIfAborted();
  if(response.crs!=="EPSG:4326" || !Array.isArray(response.items))throw Error("Dịch vụ địa chỉ trả dữ liệu không hợp lệ.");
  return {items:response.items.filter(p=>p && validPoint(p.point) && typeof p.label==="string" && typeof p.source==="string").slice(0,8),
    attribution:response.attribution};
}
export function goToPlace(map:MapSurface,place:Place){
  const target=placeTarget(place);
  if(!target)return;
  if(target.extent){
    const [w,s,e,n]=target.extent;
    map.fitBounds([[w,s],[e<w?e+360:e,n]],{padding:24,maxZoom:18});
  }else map.flyTo({center:target.point,zoom:Math.max(15,map.getZoom())});
}
