import {useEffect,useState} from "react";
import {desktop,type DetachedPayload} from "../../../frontend/src/platform/desktop";
import "./desktop.css";
import "./studio.css";

export default function DesktopDetachedEntry(){
 const [payload,setPayload]=useState<DetachedPayload>();const [error,setError]=useState("");
 useEffect(()=>{let disposed=false;let timer:ReturnType<typeof setTimeout>|undefined;
  // Snapshot is the only allowed child IPC; no global event subscription grant.
  const refresh=async()=>{try{const next=await desktop.detachedSnapshot();if(!disposed){setPayload(next);setError("")}}catch(_){if(!disposed){setPayload(undefined);setError("DETACHED_WINDOW_STALE")}}finally{if(!disposed)timer=setTimeout(refresh,1000)}};
  void refresh();return()=>{disposed=true;if(timer!==undefined)clearTimeout(timer)};
 },[]);
 return <main className="studio-detached" aria-live="polite"><header><span className="studio-project-icon">OVG</span><div><small>CỬA SỔ PHỤ · CHỈ ĐỌC</small><h1>{payload?.title??"OpenVietGIS Studio"}</h1></div></header>{error?<p role="alert">Không thể đọc trạng thái cửa sổ chính.</p>:payload?<dl><div><dt>Dự án</dt><dd>{payload.project}</dd></div><div><dt>Không gian</dt><dd>{payload.mode}</dd></div><div><dt>Trạng thái</dt><dd>{payload.status}</dd></div></dl>:<p role="status">Đang đồng bộ trạng thái…</p>}<footer>Cửa sổ này không sở hữu project session và không có quyền chỉnh sửa dữ liệu.</footer></main>;
}
