import type {WorkbenchLayer} from "../../WorkbenchLayerTree";

type Hit = {layer:string; fid:string};
type ScreenPoint = {x:number; y:number};
type Rendered = {source:string; layer:{id:string}; properties:Record<string,unknown>};
type PickCycle = ScreenPoint & {signature:string; index:number; hit:Hit};

export function currentHit(rendered:Rendered, entries:ReadonlyMap<string,WorkbenchLayer>, visible:ReadonlySet<string>):Hit | null {
  const {ovgLayerId:id,ovgFeatureId:fid,ovgSourceId,ovgContent,ovgSchema,ovgSelectable} = rendered.properties;
  if (typeof id!=="string" || typeof fid!=="string" || !fid || !visible.has(id) || ovgSelectable!==true ||
      rendered.source!=="layer-"+id || rendered.layer.id!==rendered.source) return null;
  const entry=entries.get(id);
  if (!entry?.canDisplay || !entry.view.selectable || entry.layer.source_id!==ovgSourceId ||
      entry.layer.source.content_revision!==ovgContent || entry.layer.source.schema_revision!==ovgSchema) return null;
  return {layer:id,fid};
}

export function cycleHit(hits:Hit[], point:ScreenPoint, previous:PickCycle | null):PickCycle | null {
  const unique=new Map(hits.map(hit=>[JSON.stringify([hit.layer,hit.fid]),hit]));
  if (!unique.size) return null;
  const signature=JSON.stringify([...unique.keys()]);
  const same=previous && previous.signature===signature && Math.abs(previous.x-point.x)<4 && Math.abs(previous.y-point.y)<4;
  const index=same ? (previous.index+1)%unique.size : 0;
  return {x:point.x,y:point.y,signature,index,hit:[...unique.values()][index]!};
}
