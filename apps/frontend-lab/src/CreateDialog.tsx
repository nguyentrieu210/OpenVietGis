import {useRef,useState} from "react";
import {Alert,Input,Modal} from "@openvietgis/ui-react/arco";
import {loadCsrfToken} from "@openvietgis/client-sdk";
import {apiClient} from "../../frontend/src/platform/web";
import {failStatus} from "./read";
import {useSession} from "./session";

// Slug shape of apps/web-next (LiveApp), without the "--" or leading "-" the server's slug check rejects.
const slugOf=(name:string)=>name.normalize("NFD").replace(/[̀-ͯ]/g,"").replace(/đ/g,"d").toLowerCase().replace(/[^a-z0-9]+/g,"-").replace(/^-|-$/g,"").slice(0,40).replace(/-$/,"");
const identity=(name:string)=>({name,slug:[slugOf(name),crypto.randomUUID().slice(0,6)].filter(Boolean).join("-")});

/** Names a new organization or project. `create` closes the dialog once the server has confirmed. */
export function CreateDialog({title,create,close}:{title:string;create:(input:{name:string;slug:string})=>Promise<void>;close:()=>void}){
 const {refresh}=useSession();
 const [name,setName]=useState(""),[busy,setBusy]=useState(false),[error,setError]=useState(""),flight=useRef(false);
 const submit=async()=>{
  const value=name.trim();
  if(!value||flight.current)return;
  flight.current=true;setBusy(true);setError("");
  try{await loadCsrfToken(apiClient);await create(identity(value));}
  catch(e){
   const status=failStatus(e);
   if(status===401)void refresh();
   setError(status===403?"Máy chủ từ chối quyền tạo.":status===400||status===409||status===422?"Máy chủ từ chối yêu cầu tạo. Kiểm tra tên và trạng thái hệ thống.":"Không xác nhận được kết quả. Làm mới danh sách trước khi tạo lại.");
  }finally{flight.current=false;setBusy(false);}
 };
 return <Modal visible title={title} okText="Tạo" cancelText="Hủy" confirmLoading={busy} okButtonProps={{disabled:!name.trim()}} cancelButtonProps={{disabled:busy}} maskClosable={false} closable={!busy} escToExit={!busy} onOk={()=>void submit()} onCancel={()=>{if(!flight.current)close();}}>
  <Input autoFocus aria-label="Tên" placeholder="Tên" maxLength={200} value={name} disabled={busy} onChange={setName} onPressEnter={()=>void submit()}/>
  {error&&<Alert type="error" content={error}/>}
 </Modal>;
}
