import {useRef,useState} from "react";
import {desktop,type WorkspaceDisplay} from "../platform/desktop";
export default function DesktopDisplayControl({locked}:{locked:boolean}){
 const [items,setItems]=useState<WorkspaceDisplay[]>([]),[busy,setBusy]=useState(false),[notice,setNotice]=useState("");
 const flight=useRef(false),guard=useRef(locked);guard.current=locked;
 const run=async(target?:WorkspaceDisplay)=>{
  if(flight.current||guard.current)return;
  flight.current=true;setBusy(true);setNotice("");
  try{
   if(target){const current=await desktop.displays();if(guard.current)return;const match=current.find(d=>JSON.stringify(d.key)===JSON.stringify(target.key));if(!match)throw Error("DISPLAY_CHANGED");if(!match.current)await desktop.moveDisplay(match.key)}
   setItems(await desktop.displays());
  }catch{setNotice("Không thể chuyển màn hình. Kiểm tra lại màn hình đang kết nối.")}
  finally{flight.current=false;setBusy(false)}
 };
 return <details data-surface="popover" className="ovg-desktop-display"><summary>Màn hình</summary><div><button type="button" disabled={locked||busy} onClick={()=>void run()}>Làm mới danh sách</button>{items.map(d=><button key={JSON.stringify(d.key)} type="button" disabled={locked||busy||d.current} onClick={()=>void run(d)}>{d.name} · {d.key.width}×{d.key.height}{d.current?" (hiện tại)":""}</button>)}<small>Di chuyển toàn bộ cửa sổ chính, không nhân bản phiên chỉnh sửa. Cửa sổ native độc lập chưa được hỗ trợ.</small>{notice&&<small role="status">{notice}</small>}</div></details>
}
