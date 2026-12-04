import {useLayoutEffect,useRef,useState} from "react";
import {listMapHistory} from "../../../../../packages/client-sdk/src/maps";
import {loadProcessingAccess} from "../processing/processing-access";
import {errorText,useGis} from "./context";

type Revision = {revision:number;actor:string;created:string;layerCount:number};

export function MapHistory({mapId}:{mapId:string}) {
  const {accountId,client,project,lang}=useGis();
  const t=(vi:string,en:string)=>lang==="vi"?vi:en;
  const [rows,setRows]=useState<Revision[]>([]),[next,setNext]=useState<number|null>(null);
  const [loading,setLoading]=useState(false),[error,setError]=useState("");
  const request=useRef(0);
  useLayoutEffect(()=>()=>{request.current++;},[]);
  function clear(){
    setRows([]);setNext(null);setError("");
  }
  async function read(cursor?:number) {
    const seq=++request.current;
    clear();setLoading(true);
    try {
      const {organization_id:org,id:pid}=project;
      const check=async()=>{
        const rights=await loadProcessingAccess(client,org,pid,accountId);
        if(!rights.unrestricted || !rights.canRead)throw Error(t("Cần quyền đọc toàn dự án.","Full project read access is required."));
      };
      await check();
      if(request.current!==seq)return;
      const page=await listMapHistory(client,org,pid,{limit:10,after_revision:cursor});
      let previous=cursor ?? Infinity;
      if(!Array.isArray(page.items) || page.items.length>10)throw Error(t("Trang lịch sử không hợp lệ.","Invalid history page."));
      const summary=page.items.map(item=>{
        const revision=item.configuration_revision;
        if(item.map_id!==mapId || !Number.isSafeInteger(revision) || revision<1 || revision>=previous ||
          item.prior_revision!==revision-1 || !Array.isArray(item.after_configuration?.layers))
          throw Error(t("Lịch sử không khớp bản đồ hoặc revision.","History does not match the map or revision."));
        previous=revision;
        return {revision,actor:item.actor_display_snapshot,created:item.created_at,layerCount:item.after_configuration.layers.length};
      });
      if(page.next_after_revision!==null && (!summary.length || page.next_after_revision!==previous))
        throw Error(t("Con trỏ lịch sử không hợp lệ.","Invalid history cursor."));
      await check();
      if(request.current===seq){setRows(summary);setNext(page.next_after_revision);}
    }catch(e){if(request.current===seq)setError(errorText(e));}
    finally{if(request.current===seq)setLoading(false);}
  }
  return <details className="gis-map-history" onToggle={e=>{
    if(e.currentTarget.open)void read();else {request.current++;clear();setLoading(false);}
  }}>
    <summary>{t("Lịch sử cấu hình bản đồ","Map configuration history")}</summary>
    {loading && <p role="status">{t("Đang đọc lịch sử…","Loading history…")}</p>}
    {error && <p role="alert">{error}</p>}
    {!loading && !error && !rows.length && <p>{t("Chưa có phiên bản đã lưu.","No saved revisions.")}</p>}
    {!!rows.length && <ul>{rows.map(r=><li key={r.revision}>v{r.revision} · {r.actor} · {r.layerCount} {t("lớp","layers")} · <time dateTime={r.created}>{new Date(r.created).toLocaleString(lang)}</time></li>)}</ul>}
    <button disabled={loading} onClick={()=>void read()}>{t("Đọc lại lịch sử","Reload history")}</button>
    {next!==null && <button disabled={loading} onClick={()=>void read(next)}>{t("Phiên bản cũ hơn","Older revisions")}</button>}
  </details>;
}
