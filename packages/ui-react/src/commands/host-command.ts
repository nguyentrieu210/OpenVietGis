import {commandSpec,type CatalogCommandId} from "./catalog.generated";
export type CoreCommand={alias:string;semanticId?:string;label:string;group:string;ribbonGroup?:string;hint?:string;shortcut?:string|null;capability?:string|null;permission?:string|null;pluginMenu?:{id:string;name:string;label:string;checked?:boolean;section?:string};disabled?:boolean;disabledReason?:string;run:(args:string)=>void|Promise<void>};
export const aliases:Record<string,string>={L:"LINE",PL:"POLYGON",PO:"POINT",M:"MOVE",CO:"COPY",CP:"COPY",O:"OFFSET",RO:"ROTATE",SC:"SCALE",S:"STRETCH",TR:"TRIM",EX:"EXTEND",F:"FILLET",E:"ERASE",DI:"DIST",AA:"AREA",P:"PAN",Z:"ZOOM",U:"UNDO",OS:"OSNAP",QSELECT:"SELRECT",RE:"RELOAD"};
const needs:Record<string,string>={MOVE:"Chọn một điểm có quyền sửa hình học.",POINT:"Chọn layer điểm có quyền tạo đối tượng.",LINE:"Chọn layer đường có quyền tạo đối tượng.",POLYGON:"Chọn layer vùng có quyền tạo đối tượng.",ZL:"Chọn layer trong cây lớp.",ZS:"Chọn một đối tượng trên bản đồ.",LAYER:"Chọn layer trong cây lớp.",VERTEX:"Chọn đối tượng hình học có quyền sửa.",ERASE:"Chọn đối tượng có quyền xóa.",END:"Bắt đầu phép đo hoặc bản vẽ trước.",ESC:"Chỉ dùng khi có thao tác đang thực hiện.",LAYOUT:"Chờ bản đồ sẵn sàng.",DESELECT:"Chưa có đối tượng được chọn."};
export function commandDisabledReason(c:CoreCommand){
 return c.disabledReason??needs[c.alias]??"Cần chọn layer/đối tượng, quyền phù hợp hoặc hoàn tất công cụ đang mở.";
}

/** Attach canonical catalog metadata without changing legacy handler/arguments or ACL. */
export function bindCatalogCommands<T extends CoreCommand>(commands:readonly T[],mapping:Readonly<Partial<Record<string,CatalogCommandId>>>):CoreCommand[]{
 return commands.map(c=>{
  const semanticId=Object.hasOwn(mapping,c.alias)?mapping[c.alias]:undefined;
  if(!semanticId)return c;
  const spec=commandSpec(semanticId);
  return {...c,semanticId,label:spec.labels.vi,shortcut:spec.shortcut,capability:spec.capability,permission:spec.permission,hint:c.hint??semanticId};
 });
}
