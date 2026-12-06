import type {PanelSpec} from "../workbench";

// Semantic layout defaults. Hosts provide only content and stable compatibility IDs/titles.
const panelRoles={
 map:{id:"map",title:"Bản đồ",persistent:true,document:true,hideHeaderWhenAlone:true},
 layers:{id:"layers",title:"Lớp",placement:"left",initialWidth:250},
 attributes:{id:"attributes",title:"Bảng thuộc tính",placement:"below",referencePanel:"map",initialHeight:220},
 inspector:{id:"inspector",title:"Thông tin",placement:"right",initialWidth:300,dockGroup:"right-tools"},
 processing:{id:"processing",title:"Hộp công cụ xử lý",placement:"right",initialWidth:340,dockGroup:"right-tools"},
 tools:{id:"tools",title:"Công cụ GIS",placement:"right",initialWidth:480,dockGroup:"right-tools"},
 modeler:{id:"modeler",title:"Processing Modeler",placement:"below",initialHeight:460},
 ai:{id:"ai",title:"AI Copilot",placement:"right",initialWidth:440,dockGroup:"right-tools"},
 scene:{id:"scene",title:"Các lớp 3D",placement:"right",initialWidth:300},
 overview:{id:"overview",title:"Tổng quan không gian",placement:"right",initialWidth:280,readOnlyPopout:true},
 data:{id:"data",title:"Dữ liệu và tài nguyên",placement:"right",initialWidth:300},
 cad:{id:"cad",title:"CAD native",placement:"right",initialWidth:300},
 "cad-links":{id:"cad-links",title:"Liên kết GIS",placement:"right",initialWidth:300},
 photo:{id:"photo",title:"Xử lý ảnh Flycam",document:true,placement:"within",referencePanel:"map"},
} satisfies Record<string,Omit<PanelSpec,"render">>;
export type ProjectPanelRole=keyof typeof panelRoles;
export function projectPanel(role:ProjectPanelRole,render:PanelSpec["render"],overrides:Partial<Omit<PanelSpec,"render">>={}):PanelSpec{
 return {...panelRoles[role],...overrides,layoutRole:role,render};
}
// IDs/titles are persisted; do not rename old host aliases during layout migration.
export function projectMapPanels(map:PanelSpec["render"],layers:PanelSpec["render"],attributes:PanelSpec["render"],keepLayersOpen=false):PanelSpec[]{
 return [projectPanel("map",map),projectPanel("layers",layers,{persistent:keepLayersOpen}),projectPanel("attributes",attributes)];
}
/** Default dock arrangement per work area (SPEC 084, Wave 20). The same panel registry and Dockview serve every
 * area; an area only changes which docks open by default and how much room they get. `open` names panels the
 * host opens through its registered commands the first time an area is used; a saved area layout always wins. */
export type AreaLayout={readonly open:readonly string[];readonly sizes:Readonly<Record<string,Readonly<Pick<PanelSpec,"placement"|"initialWidth"|"initialHeight">>>>};
export const AREA_LAYOUTS:Readonly<Record<string,AreaLayout>>={
 // Map first: layers on the left, inspector/toolbox/table only on demand.
 gis:{open:[],sizes:{layers:{initialWidth:280}}},
 cad:{open:[],sizes:{layers:{initialWidth:260},"cad-links":{initialWidth:300},cad:{initialWidth:340}}},
 "3d":{open:[],sizes:{layers:{initialWidth:260},scene:{initialWidth:320}}},
 analysis:{open:["processing"],sizes:{layers:{initialWidth:260},processing:{initialWidth:380}}},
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
 return layout?specs.map(s=>{const size=layout.sizes[s.layoutRole??s.id];return size?{...s,...size}:s}):[...specs];
}
/** Saved layouts are kept per area; GIS keeps the key existing users already have. */
export const areaWorkspace=(workspace:string,area:string|undefined)=>!area||area==="gis"?workspace:workspace+":"+area;
