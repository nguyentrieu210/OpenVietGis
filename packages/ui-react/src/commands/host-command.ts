import {useLayoutEffect,useRef} from "react";
import {CommandRegistry,type Command,type CommandContext} from "./index";
import {normalizeCommand} from "./discovery";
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

/** Web host commands already enforce capability, layer and draft gates in
 * their disabled predicates and domain handlers. Register those predicates
 * as the authority rather than treating display metadata as granted rights.
 * Existing IDs/aliases and the domain-specific argument parser stay intact. */
function hostId(c:CoreCommand){
 const alias=normalizeCommand(c.alias),safe=alias.toLowerCase().replace(/[^a-z0-9_.-]/g,"_");
 let hash=2166136261;for(const ch of alias)hash=Math.imul(hash^ch.codePointAt(0)!,16777619);
 return c.semanticId??"host."+safe.slice(0,78)+"."+((hash>>>0).toString(16));
}
function hostConflicts(commands:readonly CoreCommand[]){
 const aliases=new Map<string,number>(),ids=new Map<string,number>(),blocked=new Set<string>();
 for(const c of commands){const alias=normalizeCommand(c.alias),id=hostId(c);aliases.set(alias,(aliases.get(alias)??0)+1);ids.set(id,(ids.get(id)??0)+1)}
 for(const c of commands){const alias=normalizeCommand(c.alias);if(!alias||aliases.get(alias)!>1||ids.get(hostId(c))!>1)blocked.add(alias)}
 return blocked;
}
export function createHostCommandBinding(registry:CommandRegistry,scope:string,commands:readonly CoreCommand[]){
 const byAlias=new Map<string,CoreCommand>(),ids=new Map<string,string>(),descriptors:Command[]=[];
 const blocked=hostConflicts(commands);
 for(const c of commands){
  const alias=normalizeCommand(c.alias);
  if(blocked.has(alias))continue;
  const id=hostId(c);
  byAlias.set(alias,c);ids.set(alias,id);
  descriptors.push({id,labels:{vi:c.label,en:c.label},group:c.group,acceptsArguments:true,enabled:()=>!c.disabled,run:(_ctx,args)=>c.run(args)});
 }
 registry.replaceAll(descriptors);
 const context=():CommandContext=>({scope,locale:"vi",platform:"web",capabilities:new Set()});
 return {commands,context,byAlias,ids,blocked};
}
/** The mounted workspace owns exactly one registry. Re-read the committed
 * binding on every invocation; an old callback cannot execute for another
 * project or newly-disabled layer. */
export function useHostCommands(scope:string,commands:readonly CoreCommand[],report:(message:string)=>void):CoreCommand[]{
 const registry=useRef<CommandRegistry|null>(null);if(!registry.current)registry.current=new CommandRegistry();
 const binding=useRef<ReturnType<typeof createHostCommandBinding>|null>(null);
 const reportRef=useRef(report),bindingError=useRef("");
 useLayoutEffect(()=>{
  reportRef.current=report;
  try{binding.current=createHostCommandBinding(registry.current!,scope,commands);bindingError.current="";}
  catch(e){binding.current=null;bindingError.current=e instanceof Error?e.message:String(e);reportRef.current(bindingError.current);}
  return ()=>{binding.current=null;};
 },[scope,commands,report]);
 const conflicts=hostConflicts(commands);
 return commands.map(c=>({...c,...(conflicts.has(normalizeCommand(c.alias))?{disabled:true,disabledReason:"Lệnh bị trùng định danh."}:{}),run:async(args:string)=>{
  const live=binding.current;
  if(!live||live.context().scope!==scope)throw Error(bindingError.current||"Không gian làm việc đã thay đổi.");
  const alias=normalizeCommand(c.alias),current=live.byAlias.get(alias);
  if(live.blocked.has(alias))throw Error("Lệnh bị trùng định danh: "+alias);
  if(!current)throw Error("Lệnh không còn khả dụng.");
  if(current.disabled)throw Error(commandDisabledReason(current));
  const id=live.ids.get(alias);
  if(!id)throw Error("Lệnh không còn khả dụng.");
  await registry.current!.execute(id,live.context,args);
 }}));
}
