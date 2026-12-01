import type {PanelSpec} from "./workbench";

// One canonical panel vocabulary for the browser and packaged Studio.
// Only adapters/content differ by host. Keep identifiers stable for saved layouts.
export const SHARED_PANEL_IDS = [
  "map", "layers", "inspector", "attributes", "processing", "modeler",
  "ai", "scene", "cad", "controls", "tools", "data", "photos", "overview",
] as const;
export type SharedPanelId = (typeof SHARED_PANEL_IDS)[number];
type SpecWithoutRender = Omit<PanelSpec, "render">;
const catalog: Record<SharedPanelId, SpecWithoutRender> = {
  map: {id:"map",title:"Bản đồ",persistent:true},
  layers: {id:"layers",title:"Lớp",placement:"left",initialWidth:250},
  inspector: {id:"inspector",title:"Thông tin",placement:"right",initialWidth:300},
  attributes: {id:"attributes",title:"Thuộc tính",placement:"below",initialHeight:220},
  processing: {id:"processing",title:"Hộp công cụ xử lý",placement:"right",initialWidth:340},
  modeler: {id:"modeler",title:"Processing Modeler",placement:"below",initialHeight:460},
  ai: {id:"ai",title:"AI Copilot",placement:"right",initialWidth:440},
  scene: {id:"scene",title:"Các lớp 3D",placement:"right",initialWidth:300},
  cad: {id:"cad",title:"CAD",placement:"right",initialWidth:320},
  controls: {id:"controls",title:"Dự án và lớp",placement:"left",initialWidth:260},
  tools: {id:"tools",title:"Công cụ và in ấn",placement:"right",initialWidth:320},
  data: {id:"data",title:"Dữ liệu và tài nguyên",placement:"within",referencePanel:"tools"},
  photos: {id:"photos",title:"Ảnh khảo sát",placement:"right",initialWidth:280},
  overview: {id:"overview",title:"Tổng quan không gian",placement:"right",initialWidth:280,readOnlyPopout:true},
};

export function sharedPanel(
  id:SharedPanelId,
  render:PanelSpec["render"],
  overrides:Partial<Omit<PanelSpec,"id"|"render">>={},
):PanelSpec {
  // Never allow platform-specific overrides to change the stable panel ID.
  return {...catalog[id], ...overrides, id, render};
}
