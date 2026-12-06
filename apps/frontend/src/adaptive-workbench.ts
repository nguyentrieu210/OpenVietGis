// Presentation grouping only. Command IDs, execution and authorization stay with
// the existing CoreCommand host / semantic catalog and ModeCoordinator.
export type WorkArea="home"|"gis"|"cad"|"flycam"|"3d"|"data"|"layout"|"plugin"|"ai";
export type MapArea=Exclude<WorkArea,"home"|"cad"|"3d">;
export const workAreas:readonly {id:WorkArea;label:string;caption:string}[]=[
 {id:"home",label:"Home",caption:"Dự án và tổ chức"},
 {id:"gis",label:"GIS",caption:"Bản đồ, vector, biên tập, phân tích"},
 {id:"cad",label:"CAD",caption:"Kho bản vẽ, biên tập CAD"},
 {id:"flycam",label:"Flycam",caption:"Ảnh Flycam, raster và GCP"},
 {id:"3d",label:"3D",caption:"Cảnh 3D và địa hình"},
 {id:"data",label:"Data",caption:"Nguồn dữ liệu, bảng và truy vấn"},
 {id:"layout",label:"Layout",caption:"Bố cục, bản in và xuất"},
 {id:"plugin",label:"Plugin",caption:"Plugin và kết nối"},
 {id:"ai",label:"AI",caption:"AI Copilot"},
];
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
