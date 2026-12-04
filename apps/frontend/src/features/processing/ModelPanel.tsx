import {useEffect, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {ProcessingModeler} from "../../../../web-next/src/processing/ProcessingModeler";
import {subscribeProjectAccessInvalidation} from "../../../../web-next/src/project-access-sync";
import {projectApiPath} from "../../../../../packages/client-sdk/src/http";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {loadProcessingAccess} from "./processing-access";

type ModelSummary = {id: string; name: string; revision: number; graph: {nodes: {id: string; name: string; algorithm: string}[]}};
const noRasterInputs: [] = [];

export function ModelPanel({client, project, accountId, lang, layers, closePanel, refreshLayers}: WorkbenchFeatureContext) {
  const {organization_id: org, id: pid} = project;
  const [edit, setEdit] = useState(false);
  const [busy, setBusy] = useState(false);
  const [tick, setTick] = useState(0);
  const [models, setModels] = useState<ModelSummary[] | null>(null);
  const [denied, setDenied] = useState(false);
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  useEffect(() => {
    let live = true;
    let generation = 0;
    async function refresh() {
      const request = ++generation;
      try {
        const access = await loadProcessingAccess(client, org, pid, accountId);
        if (!live || generation !== request) return;
        if (!access.canRead || !access.unrestricted) throw Error("access");
        const writable = access.canEdit && project.status === "active";
        setEdit(writable);
        if (!writable) {
          const result = await client.request<{items: ModelSummary[]}>(projectApiPath(org, pid) + "/processing/models");
          if (!live || generation !== request) return;
          setModels(result.items);
        }
        setDenied(false);
      } catch {
        if (live && generation === request) {setEdit(false); setModels(null); setDenied(true);}
      }
    }
    void refresh();
    window.addEventListener("focus", refresh);
    const unsubscribe = subscribeProjectAccessInvalidation(scope => {
      if (scope.account === accountId && scope.org === org && scope.project === pid) {
        setEdit(false); setModels(null); void refresh();
      }
    });
    return () => {live = false; unsubscribe(); window.removeEventListener("focus", refresh);};
  }, [client, org, pid, project.status, accountId, tick]);

  if (denied) return <div className="desk-processing-message" role="status">
    {t("Không đọc được mô hình trong phạm vi tài khoản và dự án.", "Models are unavailable for this account and project.")}
    <Button size="small" onClick={() => setTick(n => n + 1)}>{t("Kiểm tra lại", "Check again")}</Button>
  </div>;
  if (!edit) return <section className="desk-toolbox">
    {models === null ? <p role="status">{t("Đang kiểm tra quyền…", "Checking access…")}</p> :
      models.length ? models.map(model => <details key={model.id} className="desk-job-row">
        <summary>{model.name} · v{model.revision}</summary>
        <ol>{model.graph.nodes.map(node => <li key={node.id}>{node.name} · {node.algorithm}</li>)}</ol>
      </details>) : <p>{t("Chưa có mô hình đã lưu.", "There are no saved models.")}</p>}
  </section>;
  // The vector runner persists requests, source pins and receipts. Raster or mixed graphs
  // use the older non-journaled runner, so no raster input authority is offered here.
  return <section className="desk-model-host" aria-busy={busy}>
    <p className="desk-processing-message">{t("Mô hình vector chạy trên máy chủ dự án. Xử lý raster riêng trong khung Raster.",
      "Vector models run on the project server. Run raster operations in the Raster panel.")}</p>
    <ProcessingModeler client={client} org={org} pid={pid} accountId={accountId} layers={Array.from(layers)}
      rasters={noRasterInputs} onBusy={setBusy} onRefresh={refreshLayers} onRaster={refreshLayers}
      close={() => closePanel("processing-models")}/>
  </section>;
}
