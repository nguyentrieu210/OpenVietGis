import {sharedPanel,type PanelSpec} from "@openvietgis/ui-react/workbench";

// Panel IDs are persisted in saved workspaces on both hosts.
export function projectMapPanels(map:PanelSpec["render"],layers:PanelSpec["render"],attributes:PanelSpec["render"],keepLayersOpen=false):PanelSpec[]{
 return [
  sharedPanel("map",map),
  sharedPanel("layers",layers,{persistent:keepLayersOpen}),
  sharedPanel("attributes",attributes,{title:"Bảng thuộc tính",placement:"below",referencePanel:"map"}),
 ];
}
