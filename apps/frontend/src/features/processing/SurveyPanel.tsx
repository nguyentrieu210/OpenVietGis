import {lazy, Suspense, useEffect, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {useGis} from "../gis/context";
import type {Map as MapSurface} from "../../../../web-next/src/map-surface";
import {Vn2000Projection} from "../../../../web-next/src/Vn2000Projection";
import "./RasterPanel.css";

const SurveyWorkbench = lazy(() => import("../../../../web-next/src/SurveyWorkbench")
  .then(module => ({default: module.SurveyWorkbench})));

const Terrain = lazy(()=>import("../../../../web-next/src/SurveyTerrain").then(m=>({default:m.SurveyTerrain})));

function TerrainProfile({map,close}:{map:MapSurface;close:()=>void}) {
  useEffect(()=>{
    const pitch=map.getPitch();
    return ()=>queueMicrotask(()=>{
      if(map.getContainer().isConnected && !map.getTerrain())map.setPitch(pitch);
    });
  },[map]);
  return <Terrain map={map} onClose={close}/>;
}

function SurveyDocument({lang,project,client}:WorkbenchFeatureContext) {
  const [open, setOpen] = useState(false);
  const [profile,setProfile]=useState(false);
  const {access,surface,editDraft,editBusy}=useGis();
  const map=surface.current;
  const canProfile=access.full && !!map && !editDraft && !editBusy;
  useEffect(()=>{if(!canProfile)setProfile(false);},[canProfile]);
  const vi = lang === "vi";
  return <section className="desk-toolbox-runner desk-survey-panel">
    <h3>{vi ? "Trắc địa trên lưới phẳng" : "Plane surveying"}</h3>
    <p className="desk-toolbox-note">{vi
      ? "Nhập tọa độ Đông, Bắc theo mét để tính đường chuyền, bình sai Bowditch, khoảng cách và diện tích."
      : "Enter easting and northing in metres for traverses, Bowditch adjustment, distances and areas."}</p>
    <Button size="small" onClick={() => setOpen(true)}>{vi ? "Mở sổ tính trắc địa" : "Open survey worksheet"}</Button>
    {access.full && <Vn2000Projection client={client} org={project.organization_id} pid={project.id}/>}
    {canProfile && !profile && <Button size="small" disabled={!!map?.getTerrain()}
      onClick={()=>setProfile(true)}>{vi?"Mở mặt cắt bằng DEM công cộng (Mapterhorn / AWS)":"Open elevation profile with public DEM (Mapterhorn / AWS)"}</Button>}
    {canProfile && profile && map && <Suspense fallback={<p role="status">{vi?"Đang mở địa hình…":"Opening terrain…"}</p>}>
      <TerrainProfile map={map} close={()=>setProfile(false)}/>
      <Button size="small" onClick={()=>setProfile(false)}>{vi?"Trở về bản đồ 2D":"Return to the 2D map"}</Button>
    </Suspense>}
    <p className="desk-toolbox-note">{vi
      ? "Để thu điểm bằng máy GNSS hoặc nhận hiệu chỉnh NTRIP, mở Khảo sát GPS trong ứng dụng Mobile."
      : "For receiver fixes and NTRIP corrections, open GPS survey in the Mobile app."}</p>
    {open && <Suspense fallback={<p role="status">{vi ? "Đang mở…" : "Opening…"}</p>}>
      <SurveyWorkbench close={() => setOpen(false)}/>
    </Suspense>}
  </section>;
}

export function SurveyPanel(context: WorkbenchFeatureContext) {
  return <SurveyDocument key={JSON.stringify([context.accountId, context.project.organization_id, context.project.id])}
    {...context}/>;
}
