import type {PanelSpec} from "../workbench";

// Panel IDs are persisted in saved workspaces on both hosts.
export function projectMapPanels(map:PanelSpec["render"],layers:PanelSpec["render"],attributes:PanelSpec["render"],keepLayersOpen=false):PanelSpec[]{
 return [
  {id:"map",title:"Bản đồ",render:map,persistent:true,hideHeaderWhenAlone:true},
  {id:"layers",title:"Lớp",render:layers,persistent:keepLayersOpen,placement:"left",initialWidth:250},
  {id:"attributes",title:"Bảng thuộc tính",render:attributes,placement:"below",referencePanel:"map",initialHeight:220},
 ];
}
