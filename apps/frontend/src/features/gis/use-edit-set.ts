import {useEffect,useLayoutEffect,useRef,useState} from "react";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import {errorText,useGis} from "./context";
import {commitEditSet,reconcileSourceEdits} from "./commit-edit-set";
import type {EditOperation} from "./edit-set";

export function useEditSet(entry:WorkbenchLayer,key:string) {
  const {client,accountId,project,editDraft,editBusy,setEditBusy,access,refreshLayers}=useGis();
  const scope={account:accountId,org:project.organization_id,project:project.id};
  const editable=project.status==="active" && access.full && access.write && !editDraft && !entry.view.locked &&
    entry.layer.source.stored_crs?.code===4326 && entry.layer.capabilities.some(c=>c.name==="edit" && c.available && c.actor_authorized);
  const [message,setMessage]=useState(""),[plan,setPlan]=useState<{key:string;ops:EditOperation[]}|null>(null);
  const [loading,setLoading]=useState(false);
  const latest=useRef<string|null>(null),flight=useRef(false);
  useLayoutEffect(()=>{latest.current=editable?key:null;return ()=>{latest.current=null;};},[key,editable]);
  useEffect(()=>{setPlan(null);setMessage("");},[key,editable]);
  const current=()=>latest.current===key;
  async function preview(build:()=>Promise<EditOperation[]>) {
    if(flight.current || !current() || editBusy)return;
    flight.current=true;setLoading(true);setMessage("");setPlan(null);
    try {
      const ops=await build();
      if(!ops.length)throw Error("Không có đối tượng cần thay đổi.");
      if(current())setPlan({key,ops});
    }catch(e){if(current())setMessage(errorText(e));}
    finally{flight.current=false;setLoading(false);}
  }
  async function save(summary:string) {
    if(flight.current || !current() || editBusy || !plan || plan.key!==key)return;
    flight.current=true;setEditBusy(true);setMessage("");
    try{
      const receipt=await commitEditSet(client,scope,entry.layer,plan.ops,summary,current);
      setPlan(null);setMessage("Đã xác nhận changeset "+receipt.id);refreshLayers();
    }catch(e){setPlan(null);setMessage(errorText(e));}
    finally{flight.current=false;setEditBusy(false);}
  }
  async function reconcile() {
    if(flight.current || editBusy || !access.full)return;
    flight.current=true;setLoading(true);
    try{
      const remaining=await reconcileSourceEdits(client,scope,entry.layer.source_id);
      setMessage("Số giao dịch còn chờ xác nhận: "+remaining);if(!remaining)refreshLayers();
    }catch(e){setMessage(errorText(e));}finally{flight.current=false;setLoading(false);}
  }
  return {editable,disabled:editBusy||loading,preview,save,reconcile,ops:plan?.key===key ? plan.ops:null,message};
}
