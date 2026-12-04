import {lazy, Suspense, useSyncExternalStore} from "react";
import {projectPath} from "../../workspace-route";
import "./panels.css";

const OfflinePage = lazy(() => import("../../../../web-next/src/workbenches/features/offline/OfflineFieldPage")
  .then(module => ({default: module.OfflineFieldPage})));

function subscribeShell(listener: () => void) {
  navigator.serviceWorker?.addEventListener("controllerchange", listener);
  return () => navigator.serviceWorker?.removeEventListener("controllerchange", listener);
}
function qualifiedShell() {
  const worker = navigator.serviceWorker?.controller;
  return window.top === window.self && window.isSecureContext && location.protocol === "https:" &&
    worker?.scriptURL === location.origin + "/offline-shell-sw.js" && worker.state === "activated" &&
    new URL(import.meta.env.VITE_OPENVIETGIS_API_BASE_URL ?? "/api/v1", location.origin).href === location.origin + "/api/v1";
}
export const useFieldShell = () => useSyncExternalStore(subscribeShell, qualifiedShell);

export function FieldEntry({org, project, lang}: {org: string; project: string; lang: "vi" | "en"}) {
  const available = useFieldShell();
  const back = projectPath(org, project);
  if (!available) return <main className="ovg-handoff"><h1>{lang === "vi" ? "Gói hiện trường" : "Field packages"}</h1>
    <p role="status">{lang === "vi" ? "Trình duyệt này chưa có bộ chạy ngoại tuyến OpenVietGIS. Mở bảng Gói hiện trường trong dự án để chuẩn bị gói trực tuyến." :
      "The OpenVietGIS offline shell is unavailable. Open Field packages in the project to prepare a package online."}</p>
    <a href={back}>{lang === "vi" ? "Mở dự án" : "Open project"}</a></main>;
  return <Suspense fallback={<p role="status">{lang === "vi" ? "Đang mở gói…" : "Opening field package…"}</p>}>
    <OfflinePage project={{organizationId: org, projectId: project}} onReturn={() => location.assign(back)}/>
  </Suspense>;
}
