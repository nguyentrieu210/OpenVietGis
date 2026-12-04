import {lazy, Suspense, type ComponentType} from "react";
import type {WorkbenchFeatureContext, WorkbenchFeaturePanel} from "../../feature-panels";
import {desktopEntry} from "../../../../web-next/src/entry-route";
import {useActorClient} from "./scoped-client";
import "./panels.css";

function scoped(load: () => Promise<{default: ComponentType<WorkbenchFeatureContext>}>) {
  const Content = lazy(load);
  function Scope(context: WorkbenchFeatureContext) {
    const client = useActorClient(context.client, context.accountId);
    const waiting = <p role="status">{context.lang === "vi" ? "Đang mở bảng…" : "Opening panel…"}</p>;
    return <div className="ovg-collaboration-panel"><Suspense fallback={waiting}>
      {client ? <Content {...context} client={client}/> : waiting}
    </Suspense></div>;
  }
  return function ScopedPanel(context: WorkbenchFeatureContext) {
    const {accountId, project} = context;
    if (desktopEntry(new URL(location.href), import.meta.env.VITE_OVG_DESKTOP === "1")) {
      return <p role="status">{context.lang === "vi" ? "Host Desktop chưa cung cấp phiên Managed cho bảng này." :
        "The Desktop host has not supplied a Managed session for this panel."}</p>;
    }
    return <Scope key={accountId + ":" + project.organization_id + ":" + project.id} {...context}/>;
  };
}

export const featurePanels: readonly WorkbenchFeaturePanel[] = [
  {id: "project-sharing", title: {vi: "Chia sẻ dự án", en: "Project sharing"},
    component: scoped(async () => ({default: (await import("./team")).ProjectSharing})), placement: "right"},
  {id: "collaboration", title: {vi: "Cộng tác", en: "Collaboration"},
    component: scoped(async () => ({default: (await import("./activity")).Collaboration})), placement: "right"},
  {id: "versions", title: {vi: "Phiên bản và duyệt", en: "Versions and review"},
    component: scoped(async () => ({default: (await import("./team")).Versions})), placement: "right"},
  {id: "data-sources", title: {vi: "Nguồn dữ liệu", en: "Data sources"},
    component: scoped(async () => ({default: (await import("./connectors")).DataSources})), placement: "right"},
  {id: "qgis", title: {vi: "Kết nối QGIS", en: "QGIS connector"},
    component: scoped(async () => ({default: (await import("./connectors")).Qgis})), placement: "right"},
  {id: "field-offline", title: {vi: "Gói hiện trường", en: "Field packages"},
    component: scoped(async () => ({default: (await import("./field")).FieldOffline})), placement: "right"},
];
