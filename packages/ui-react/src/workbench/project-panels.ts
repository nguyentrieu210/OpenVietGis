import type {PanelSpec} from "../workbench";

// Panel IDs are persisted in saved workspaces on both hosts.
export function projectMapPanels(map:PanelSpec["render"],layers:PanelSpec["render"],attributes:PanelSpec["render"],keepLayersOpen=false):PanelSpec[]{
 return [
  {id:"map",title:"Bản đồ",render:map,persistent:true,hideHeaderWhenAlone:true},
  {id:"layers",title:"Lớp",render:layers,persistent:keepLayersOpen,placement:"left",initialWidth:250},
  {id:"attributes",title:"Bảng thuộc tính",render:attributes,placement:"below",referencePanel:"map",initialHeight:220},
 ];
}

/** Default dock arrangement per work area (SPEC 084, Wave 20). The same panel registry and Dockview serve every
 * area; an area only changes which docks open by default and how much room they get. `open` names panels the
 * host opens through its registered commands the first time an area is used; a saved area layout always wins. */
export type AreaLayout={readonly open:readonly string[];readonly sizes:Readonly<Record<string,Readonly<Pick<PanelSpec,"placement"|"initialWidth"|"initialHeight">>>>};
export const AREA_LAYOUTS:Readonly<Record<string,AreaLayout>>={
 // Map first: layers on the left, inspector/toolbox/table only on demand.
 gis:{open:[],sizes:{layers:{initialWidth:280}}},
 // Imagery and raster: the processing toolbox sits beside the map for raster/terrain tools.
 flycam:{open:["processing"],sizes:{layers:{initialWidth:260},processing:{initialWidth:380}}},
 // Tables and queries: the attribute table takes the lower half.
 data:{open:["attributes"],sizes:{layers:{initialWidth:300},attributes:{initialHeight:360}}},
 // Print/layout: the map gets the room; layers narrower.
 layout:{open:[],sizes:{layers:{initialWidth:240}}},
 plugin:{open:[],sizes:{layers:{initialWidth:240}}},
 ai:{open:["ai"],sizes:{layers:{initialWidth:240},ai:{initialWidth:420}}},
};
/** The registry as one area sees it: same ids and titles (saved layouts stay valid), area sizes applied. */
export function areaPanels(specs:readonly PanelSpec[],area:string|undefined):PanelSpec[]{
 const layout=area?AREA_LAYOUTS[area]:undefined;
 return layout?specs.map(s=>layout.sizes[s.id]?{...s,...layout.sizes[s.id]}:s):[...specs];
}
/** Saved layouts are kept per area; GIS keeps the key existing users already have. */
export const areaWorkspace=(workspace:string,area:string|undefined)=>!area||area==="gis"?workspace:workspace+":"+area;
