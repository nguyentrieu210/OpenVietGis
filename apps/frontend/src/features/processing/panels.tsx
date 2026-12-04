import {Component, lazy, Suspense, useEffect, useState, type ComponentType, type ReactNode} from "react";
import type {WorkbenchFeatureContext, WorkbenchFeaturePanel} from "../../feature-panels";
import type {ProcessingJob} from "../../../../../packages/client-sdk/src/platform";
import {GisProcessingResults} from "../../WorkbenchGisProcessing";
import "../../workbench-toolbox.css";

const Transfer = lazy(() => import("./TransferPanel").then(m => ({default: m.TransferPanel})));
const Models = lazy(() => import("./ModelPanel").then(m => ({default: m.ModelPanel})));
const Raster = lazy(() => import("./RasterPanel").then(m => ({default: m.RasterPanel})));
const Survey = lazy(() => import("./SurveyPanel").then(m => ({default: m.SurveyPanel})));
const Scene = lazy(() => import("./ScenePanel").then(m => ({default: m.ScenePanel})));
const Photo = lazy(() => import("./PhotoPanel").then(m => ({default: m.PhotoPanel})));
const Cad = lazy(() => import("./CadPanel").then(m => ({default: m.CadPanel})));

class PanelError extends Component<{children: ReactNode; message: string}, {failed: boolean}> {
  state = {failed: false};
  static getDerivedStateFromError() {return {failed: true};}
  render() {return this.state.failed ? <p className="desk-processing-message" role="alert">{this.props.message}</p> : this.props.children;}
}

function scoped(Panel: ComponentType<WorkbenchFeatureContext>) {
  return function ScopedPanel(ctx: WorkbenchFeatureContext) {
    return <PanelError key={JSON.stringify([ctx.accountId, ctx.project.organization_id, ctx.project.id, ctx.project.status])}
      message={ctx.lang === "vi" ? "Không mở được công cụ. Đóng khung rồi thử lại." : "Tool unavailable. Close and reopen the panel to retry."}>
      <Suspense fallback={<p className="desk-processing-message" role="status">{ctx.lang === "vi" ? "Đang mở công cụ…" : "Opening tool…"}</p>}>
        <Panel {...ctx}/>
      </Suspense>
    </PanelError>;
  };
}

function Jobs(ctx: WorkbenchFeatureContext) {
  const [requested, setRequested] = useState<ProcessingJob | null>(null);
  const findLayer = (job: ProcessingJob) => ctx.layers.find(l => l.id === job.output_layer_id && l.source_id === job.output_source_id &&
    l.source.id === l.source_id && l.organization_id === ctx.project.organization_id && l.project_id === ctx.project.id &&
    l.source.organization_id === l.organization_id && l.source.project_id === l.project_id &&
    (!("output_content_revision" in job) || job.output_content_revision === l.source.content_revision) &&
    l.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized));
  const select = requested ? findLayer(requested)?.id : undefined;
  useEffect(() => {
    if (select) {setRequested(null); ctx.selectLayer(select);ctx.openPanel("attributes");}
  }, [select, ctx.selectLayer,ctx.openPanel]);
  function inspect(job: ProcessingJob) {
    if (!job.output_layer_id) return;
    if (findLayer(job)) {
      setRequested(null); ctx.selectLayer(job.output_layer_id);ctx.openPanel("attributes");
    } else {
      setRequested(job); ctx.refreshLayers();
    }
  }
  return <section className="desk-toolbox-runner">
    <GisProcessingResults client={ctx.client} org={ctx.project.organization_id} project={ctx.project.id}
      account={ctx.accountId} latest={null} lang={ctx.lang} activeProject={ctx.project.status === "active"}
      onOutput={inspect} onPublished={ctx.refreshLayers}/>
    {requested && <p role="status">{ctx.lang === "vi" ? "Đã yêu cầu làm mới. Lớp kết quả chưa có trong danh mục được phép đọc."
      : "Refresh requested. The output layer is not in the readable catalog."}</p>}
  </section>;
}

export const featurePanels: readonly WorkbenchFeaturePanel[] = [
  {id: "transfer", title: {vi: "Nhập / xuất dữ liệu", en: "Data transfer"}, component: scoped(Transfer), placement: "right", referencePanel: "map", initialWidth: 440},
  {id: "processing-jobs", title: {vi: "Lịch sử xử lý", en: "Processing history"}, component: scoped(Jobs), placement: "below", referencePanel: "map", initialHeight: 240},
  {id: "processing-models", title: {vi: "Thiết kế mô hình", en: "Model designer"}, component: scoped(Models), document: true, placement: "within", referencePanel: "map"},
  {id: "raster", title: {vi: "Raster và địa hình", en: "Raster and terrain"}, component: scoped(Raster), placement: "right", referencePanel: "map", initialWidth: 440},
  {id: "survey", title: {vi: "Sổ tính trắc địa", en: "Survey worksheet"}, component: scoped(Survey), placement: "right", referencePanel: "map", initialWidth: 400},
  {id: "scene-3d", title: {vi: "Cảnh 3D", en: "3D scene"}, component: scoped(Scene), document: true, placement: "within", referencePanel: "map"},
  {id: "photogrammetry", title: {vi: "Đo ảnh UAV", en: "UAV photogrammetry"}, component: scoped(Photo), placement: "right", referencePanel: "map", initialWidth: 320},
  {id: "cad", title: {vi: "Bản vẽ OpenCAD Studio", en: "OpenCAD Studio drawings"}, component: scoped(Cad), document: true, placement: "within", referencePanel: "map"}
];
