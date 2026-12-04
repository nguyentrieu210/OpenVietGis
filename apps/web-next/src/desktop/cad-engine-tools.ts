import type {EngineEdit,EngineStep,GisCreate,NativeFrame,NativeHistoryNavigation} from "../../../frontend/src/platform/desktop";

export type CadXY=[number,number];
export type CadBounds=[number,number,number,number];
export type CadAffine=NativeFrame["pixel_to_world"];
const finiteBounded=(n:number)=>Number.isFinite(n)&&Math.abs(n)<=1e12;
const decimal=/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i;
export function cadNumber(raw:string):number|null {
 const text=raw.trim();
 if(!decimal.test(text))return null;
 const n=Number(text);
 return Number.isFinite(n)?n:null;
}
export function cadHandle(value:string){return /^[0-9A-F]{1,16}$/.test(value)}
export function validateCadEdit(mode:EngineEdit["type"],raw:string[]):EngineEdit|null{
 const count=mode==="move"?2:3;
 if(raw.length!==count)return null;
 const n=raw.map(cadNumber);
 if(n.some(v=>v===null))return null;
 const [a,b,c]=n as number[];
 if(a===undefined||b===undefined||!finiteBounded(a)||!finiteBounded(b))return null;
 if(mode==="move")return a===0&&b===0?null:{type:mode,dx:a,dy:b};
 if(c===undefined)return null;
 if(mode==="rotate")return Math.abs(c)<=360&&c%360!==0?{type:mode,x:a,y:b,angle:c}:null;
 return Math.abs(c)>=1e-6&&Math.abs(c)<=1e6&&c!==1?{type:mode,x:a,y:b,factor:c}:null;
}
export type CadCommand={kind:"step";step:EngineStep}|{kind:"fit"}|{kind:"measure"}|{kind:"select";handle:string};
export function parseCadCommand(input:string,selected:string):CadCommand{
 const parts=input.trim().split(/\s+/);
 const command=parts.shift()?.toUpperCase();
 if(command==="FIT"&&parts.length===0)return {kind:"fit"};
 if(command==="DIST"&&parts.length===0)return {kind:"measure"};
 if(command==="SELECT"&&parts.length===1&&cadHandle(parts[0]!))return {kind:"select",handle:parts[0]!};
 if((command==="UNDO"||command==="REDO")&&parts.length===0)return {kind:"step",step:{type:command==="UNDO"?"undo":"redo"}};
 const mode=command==="MOVE"?"move":command==="ROTATE"?"rotate":command==="SCALE"?"scale":null;
 if(mode){
  if(!cadHandle(selected))throw Error("Chọn Handle hợp lệ trước khi nhập lệnh biến đổi.");
  const edit=validateCadEdit(mode,parts);
  if(!edit)throw Error("Tham số biến đổi không hợp lệ hoặc không làm thay đổi bản vẽ.");
  return {kind:"step",step:{type:"transform",entity:selected,edit}};
 }
 throw Error("Lệnh không hợp lệ. Dùng SELECT HANDLE, MOVE dx dy, ROTATE x y độ, SCALE x y hệ_số, UNDO, REDO, FIT hoặc DIST.");
}
export function validateCadCreation(type:GisCreate["type"],fields:{radius:string;angles:string[];block:string;scale:string;rotation:string}):GisCreate|null{
 if(type==="point"||type==="line"||type==="polyline"||type==="hatch")return {type};
 if(type==="circle"||type==="arc"){
  const radius=cadNumber(fields.radius);
  if(radius===null||!finiteBounded(radius)||radius<=0)return null;
  if(type==="circle")return {type,radius};
  const start=cadNumber(fields.angles[0]??""),end=cadNumber(fields.angles[1]??"");
  if(start===null||end===null||start<0||start>360||end<0||end>360||
     ((end-start)%360+360)%360<=1e-10)return null;
  return {type,radius,start,end};
 }
 const name=fields.block.trim(),scale=cadNumber(fields.scale),rotation=cadNumber(fields.rotation);
 if(!name||new TextEncoder().encode(name).length>128||name.startsWith("*")||/[\u0000-\u001f\u007f-\u009f]/.test(name)||
    scale===null||scale<1e-6||scale>1e6||rotation===null||Math.abs(rotation)>360)return null;
 return {type:"block",name,scale,rotation};
}
/** Predict only the typed history cursor, not geometry or native save outcome. */
export function cadHistoryAfter(nav:NativeHistoryNavigation|undefined,steps:readonly EngineStep[]):NativeHistoryNavigation|null{
 if(!nav||!Number.isSafeInteger(nav.position)||!Number.isSafeInteger(nav.length)||nav.length<1||
    nav.position<0||nav.position>=nav.length||!Number.isSafeInteger(nav.commands)||!Number.isSafeInteger(nav.limit)||
    nav.commands<0||nav.limit<1||nav.commands+steps.length>nav.limit||steps.length>16)return null;
 let position=nav.position,length=nav.length;
 for(const step of steps){
  if(step.type==="transform"){
   if(!cadHandle(step.entity))return null;
   const e=step.edit;
   const raw=e.type==="move"?[e.dx,e.dy]:e.type==="rotate"?[e.x,e.y,e.angle]:[e.x,e.y,e.factor];
   if(!validateCadEdit(e.type,raw.map(String)))return null;
   position++;length=position+1;
  }else if(step.type==="undo"){
   if(position===0)return null;position--;
  }else{
   if(position+1>=length)return null;position++;
  }
 }
 return {position,length,undo:position>0,redo:position+1<length,commands:nav.commands+steps.length,limit:nav.limit};
}
export function cadWorldPoint(matrix:CadAffine,pixel:CadXY):CadXY|null{
 if(matrix.length!==6||!matrix.every(Number.isFinite)||!pixel.every(Number.isFinite))return null;
 const [a,b,c,d,x,y]=matrix,det=a*d-b*c;
 if(!Number.isFinite(det)||det===0)return null;
 const p:CadXY=[a*pixel[0]+b*pixel[1]+x,c*pixel[0]+d*pixel[1]+y];
 return p.every(finiteBounded)?p:null;
}
export function cadPixelPoint(matrix:CadAffine,world:CadXY):CadXY|null{
 if(matrix.length!==6||!matrix.every(Number.isFinite)||!world.every(Number.isFinite))return null;
 const [a,b,c,d,x,y]=matrix,det=a*d-b*c;
 if(!Number.isFinite(det)||det===0)return null;
 const dx=world[0]-x,dy=world[1]-y;
 const pixel:CadXY=[(d*dx-b*dy)/det,(-c*dx+a*dy)/det];
 return pixel.every(Number.isFinite)?pixel:null;
}
export function cadDistance(a:CadXY,b:CadXY){return Math.hypot(b[0]-a[0],b[1]-a[1])}
export function cadViewBounds(frame:Pick<NativeFrame,"pixel_to_world"|"width"|"height">,factor:number,anchor?:CadXY,delta:CadXY=[0,0]):CadBounds|null{
 if(!Number.isFinite(factor)||factor<=0||!Number.isFinite(frame.width)||!Number.isFinite(frame.height)||frame.width<=0||frame.height<=0)return null;
 const m=frame.pixel_to_world;
 const corners=[[0,0],[frame.width,0],[0,frame.height],[frame.width,frame.height]].map(p=>cadWorldPoint(m,p as CadXY));
 if(corners.some(p=>p===null))return null;
 const pts=corners as CadXY[];
 const lo:CadXY=[Math.min(...pts.map(p=>p[0])),Math.min(...pts.map(p=>p[1]))],hi:CadXY=[Math.max(...pts.map(p=>p[0])),Math.max(...pts.map(p=>p[1]))];
 const pivot=anchor?cadWorldPoint(m,anchor):[(lo[0]+hi[0])/2,(lo[1]+hi[1])/2] as CadXY;
 if(!pivot)return null;
 const [a,b,c,d]=m,dx=a*delta[0]+b*delta[1],dy=c*delta[0]+d*delta[1];
 const out:CadBounds=[pivot[0]+(lo[0]-pivot[0])*factor-dx,pivot[1]+(lo[1]-pivot[1])*factor-dy,pivot[0]+(hi[0]-pivot[0])*factor-dx,pivot[1]+(hi[1]-pivot[1])*factor-dy];
 return out.every(finiteBounded)&&out[0]<out[2]&&out[1]<out[3]?out:null;
}
