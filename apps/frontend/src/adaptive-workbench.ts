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
const groups:Record<Exclude<MapArea,"gis">,readonly string[]>={
 flycam:["OPEN","LAYERS","ADD","IMPORT","GEOREF","RASTER","RGB","RASTERCALC","RASTERCLIP","MOSAIC","RESAMPLE","NDVI","NDWI","NDBI","CHANGE","SENTINEL","TERRAIN","SLOPE","ASPECT","HILLSHADE","CONTOUR","ZONAL","TOOLBOX","ATTR","JOBS","EXPORT"],
 data:["OPEN","LAYERS","SAVE","ADD","NEWLAYER","LA","LAYER","ATTR","ATTR_EDIT","ATTR_FORM","QUERY","SCHEMA","CALC","JOIN","SPATIALJOIN","STATS","BULK","IMPORT","EXPORT","CRS","WMS","HISTORY","RELOAD","TOOLBOX"],
 layout:["OPEN","LAYERS","SAVE","VIEW","LAYOUT","PRINTCLASSIC","EXPORT","STYLE","LABEL","CRS"],
 plugin:["OPEN","LAYERS","PLUGIN","OPS","REVIEW","FIELD"],
 ai:["OPEN","LAYERS","WORKSPACE","TOOLBOX","ATTR","QUERY","MODELER","JOBS"],
};
export function areaHasCommand(area:MapArea,command:{alias:string;pluginMenu?:unknown}){
 return area==="gis"||groups[area].includes(command.alias)||(area==="plugin"&&!!command.pluginMenu);
}
export function areaQuickCommands(area:Exclude<MapArea,"gis">){
 return groups[area].filter(x=>x!=="OPEN");
}
export function isMapArea(value:unknown):value is MapArea{
 return typeof value==="string"&&["gis","flycam","data","layout","plugin","ai"].includes(value);
}
