import {useEffect,useState} from "react";
import {Alert,Button,Space} from "@openvietgis/ui-react/arco";
import {ApiError} from "@openvietgis/client-sdk";
import {useSession} from "./session";

export type Load<T>={kind:"loading"|"ready"|"error";data:T;status?:number};
export const failStatus=(e:unknown)=>e instanceof ApiError?e.status:0;
/** One scoped server read. Data is dropped as soon as any dependency changes, so it never crosses scopes. */
export function useRead<T>(load:()=>Promise<T>,empty:T,dependencies:readonly unknown[]){
 const [rev,retry]=useState(0),scope=JSON.stringify([...dependencies,rev]);
 const [result,setResult]=useState<Load<T>&{scope:string}>({scope,kind:"loading",data:empty});
 useEffect(()=>{let alive=true;setResult({scope,kind:"loading",data:empty});load().then(data=>{if(alive)setResult({scope,kind:"ready",data});}).catch(e=>{if(alive)setResult({scope,kind:"error",data:empty,status:failStatus(e)});});return()=>{alive=false;};},[scope]);
 const scoped:Load<T>=result.scope===scope?result:{kind:"loading",data:empty};
 return {...scoped,retry:()=>retry(n=>n+1)};
}
export function ReadFailure({status,retry}:{status?:number;retry:()=>void}){const {refresh}=useSession();return <Alert type={status===403?"error":"warning"} title={status===403?"Không có quyền truy cập":status===404?"Không tìm thấy dữ liệu":status===409?"Dữ liệu đã thay đổi":"Không tải được dữ liệu"} content={<Space wrap><span>{status===403?"Máy chủ từ chối quyền đối với tài nguyên này.":status===404?"Tài nguyên không tồn tại hoặc không được phép hiển thị.":status===409?"Phiên bản đang đọc không còn hiện hành. Tải lại để đọc phiên bản mới.":"Kiểm tra kết nối API và thử lại."}</span><Button size="small" onClick={()=>{if(status===401)void refresh();else retry();}}>Thử lại</Button></Space>}/>}
