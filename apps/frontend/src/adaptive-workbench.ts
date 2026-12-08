// Presentation grouping only. Command IDs, execution and authorization stay with
// the existing CoreCommand host / semantic catalog and ModeCoordinator.
export type WorkArea="home"|"gis"|"cad"|"3d"|"flycam";
export type RailUtility="ai"|"plugin";
export type RailEntry=WorkArea|RailUtility;
// Legacy context IDs remain valid for saved layouts and command grouping, not rail navigation.
export type MapArea="gis"|"flycam"|"data"|"layout"|"plugin"|"ai";
type RailItem<T extends RailEntry>={id:T;label:string;caption:string};
export const workAreas:readonly RailItem<WorkArea>[]=[
 {id:"home",label:"Home",caption:"Dự án, tổ chức và quyền truy cập"},
 {id:"gis",label:"GIS",caption:"Bản đồ, vector, raster, dữ liệu và phân tích"},
 {id:"cad",label:"CAD",caption:"Bản vẽ kỹ thuật"},
 {id:"3d",label:"3D",caption:"Cảnh 3D và địa hình"},
 {id:"flycam",label:"Flycam",caption:"Ảnh Flycam, raster và GCP"},
];
export const railUtilities:readonly RailItem<RailUtility>[]=[
 {id:"ai",label:"AI",caption:"AI Copilot trong không gian hiện tại"},
 {id:"plugin",label:"Plugin",caption:"Plugin và chợ ứng dụng"},
];
export function restoreMapWorkspace(value:unknown):"gis"|"flycam"{return value==="flycam"?"flycam":"gis"}
// Presentation groups; every alias remains discoverable in the existing ribbon and palette.
// Only promote commands actually supplied by the host; absence never creates a new capability.
export type AreaCommandSection={id:string;label:string;primary:readonly string[];more:readonly string[]};
const section=(id:string,label:string,primary:readonly string[],more:readonly string[]=[]):AreaCommandSection=>({id,label,primary,more});
const sections:Record<Exclude<MapArea,"gis">,readonly AreaCommandSection[]>={
 flycam:[
  section("source","Nguồn ảnh",["LAYERS","ADD","IMPORT"],["OPEN","GEOREF"]),
  section("raster","Raster",["RASTER","RGB"],["RASTERCALC","RASTERCLIP","MOSAIC","RESAMPLE"]),
  section("analysis","Phân tích",["NDVI","TERRAIN"],["NDWI","NDBI","CHANGE","SENTINEL","SLOPE","ASPECT","HILLSHADE","CONTOUR","ZONAL"]),
  section("output","Kết quả",["TOOLBOX","EXPORT"],["ATTR","JOBS"]),
 ],
 data:[
  section("source","Nguồn dữ liệu",["LAYERS","ADD"],["OPEN","SAVE","NEWLAYER","LA","LAYER","IMPORT","RELOAD","WMS","CRS"]),
  section("table","Bảng",["ATTR","QUERY"],["ATTR_EDIT","ATTR_FORM","SCHEMA","CALC","BULK","HISTORY"]),
  section("analysis","Xử lý",["JOIN","STATS"],["SPATIALJOIN","TOOLBOX"]),
  section("output","Xuất",["EXPORT"]),
 ],
 layout:[
  section("design","Bản in",["LAYOUT","PRINTCLASSIC"],["OPEN","SAVE","VIEW"]),
  section("style","Trình bày",["LAYERS","STYLE"],["LABEL","CRS"]),
  section("output","Xuất",["EXPORT"]),
 ],
 plugin:[
  section("extension","Ứng dụng",["LAYERS","PLUGIN"],["OPEN","OPS"]),
  section("review","Nghiệp vụ",["REVIEW","FIELD"]),
 ],
 ai:[
  section("context","Ngữ cảnh",["LAYERS","WORKSPACE"],["OPEN","ATTR","QUERY"]),
  section("tools","Công cụ",["TOOLBOX","MODELER"],["JOBS"]),
 ],
};
export function areaCommandSections(area:Exclude<MapArea,"gis">){return sections[area].map(s=>({...s,more:s.more.filter(alias=>alias!=="OPEN")}))}
export function areaHasCommand(area:MapArea,command:{alias:string;pluginMenu?:unknown}){
 return area==="gis"||sections[area].some(s=>s.primary.includes(command.alias)||s.more.includes(command.alias))||(area==="plugin"&&!!command.pluginMenu);
}
export function areaQuickCommands(area:Exclude<MapArea,"gis">){
 return sections[area].flatMap(s=>[...s.primary,...s.more]).filter(x=>x!=="OPEN");
}
export function isMapArea(value:unknown):value is MapArea{
 return typeof value==="string"&&["gis","flycam","data","layout","plugin","ai"].includes(value);
}
