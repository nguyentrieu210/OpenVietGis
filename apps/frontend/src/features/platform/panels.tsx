import {lazy, Suspense, type ComponentType} from "react";
import type {WorkbenchFeatureContext, WorkbenchFeaturePanel} from "../../feature-panels";

function dock(load:() => Promise<{default:ComponentType<WorkbenchFeatureContext>}>) {
  const Component = lazy(load);
  return function PlatformDock(context:WorkbenchFeatureContext) {
    return <Suspense fallback={<p role="status">{context.lang === "vi" ? "Đang mở…" : "Opening…"}</p>}>
      <Component key={JSON.stringify([context.accountId,context.project.organization_id,context.project.id])} {...context}/>
    </Suspense>;
  };
}
export const featurePanels:readonly WorkbenchFeaturePanel[] = [
  {id:"plugins",title:{vi:"Quản lý plugin",en:"Plugin manager"},component:dock(() => import("./plugins"))},
  {id:"house-numbering",title:{vi:"Quản lý số nhà",en:"House numbering"},component:dock(() => import("./house-numbering"))},
  {id:"land-asset",title:{vi:"Tài sản đất",en:"Land and assets"},component:dock(() => import("./land-asset"))},
  {id:"ai",title:{vi:"Trợ lý AI / MCP",en:"AI / MCP assistant"},component:dock(() => import("./ai"))},
  {id:"diagnostics",title:{vi:"Chẩn đoán dịch vụ",en:"Service diagnostics"},component:dock(() => import("./diagnostics"))}
].map(panel => ({...panel,placement:"right" as const,referencePanel:"map",initialWidth:370}));
