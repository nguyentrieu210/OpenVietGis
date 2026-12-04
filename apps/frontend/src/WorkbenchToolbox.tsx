import {useEffect, useId, useState, type FormEvent} from "react";
import {Button, Input} from "@openvietgis/ui-react/arco";
import {IconDown, IconInfoCircle, IconRight, IconSearch, IconStorage} from "@openvietgis/ui-react/arco-icons";
import {layerSearchText} from "@openvietgis/ui-react/gis";
import type {SpatialLayer} from "./project-data";
import type {WorkbenchFeatureContext} from "./feature-panels";
import {listProcessingAlgorithms, type ProcessingAlgorithm} from "../../../packages/client-sdk/src/platform";
import {filterProcessingToolboxEntries, processingToolboxEntries, searchProcessingToolboxEntries} from "../../web-next/src/processing/processing-toolbox-registry";
import {gisTools, type Algorithm} from "./WorkbenchGisProcessing";
import {loadProcessingAccess} from "./features/processing/processing-access";
import "./workbench-toolbox.css";

type Lang = "vi" | "en";
export type WorkbenchToolId = "feature-count" | "layer-metadata";
type Source = SpatialLayer["source"];
export type WorkbenchToolLayer = Pick<SpatialLayer, "id" | "name"> & {
  source: Pick<Source, "feature_count" | "feature_count_state" | "stored_crs"> & {
    schema: Pick<Source["schema"], "geometry_family">;
  };
};

const tools = {
  "feature-count": {
    name: {vi: "Số đối tượng", en: "Feature count"},
    summary: {vi: "Xem tổng số đối tượng đã ghi nhận của lớp.", en: "Read the recorded feature count for the layer."},
    icon: IconStorage
  },
  "layer-metadata": {
    name: {vi: "Thông tin lớp", en: "Layer information"},
    summary: {vi: "Xem hình học, hệ tọa độ lưu trữ và số đối tượng.", en: "Read geometry, stored coordinate system and feature count."},
    icon: IconInfoCircle
  }
} as const;

const categories: {id: string; name: Record<Lang, string>; tools: readonly WorkbenchToolId[]}[] = [
  {id: "statistics", name: {vi: "Thống kê", en: "Statistics"}, tools: ["feature-count"]},
  {id: "metadata", name: {vi: "Siêu dữ liệu", en: "Metadata"}, tools: ["layer-metadata"]}
];

const geometryLabels: Record<Source["schema"]["geometry_family"], Record<Lang, string>> = {
  Point: {vi: "Điểm", en: "Point"},
  LineString: {vi: "Đường", en: "Line"},
  Polygon: {vi: "Vùng", en: "Polygon"},
  mixed: {vi: "Hỗn hợp", en: "Mixed"},
  unsupported: {vi: "Chưa hỗ trợ", en: "Unsupported"},
  unknown: {vi: "Chưa xác định", en: "Unknown"}
};

type ProjectTools = Pick<WorkbenchFeatureContext, "client" | "project" | "accountId"> & {onAlgorithm: (id: Algorithm) => void};

function RegistryTools({client, project, accountId, onAlgorithm, query, lang}: ProjectTools & {query: string; lang: Lang}) {
  const [catalog, setCatalog] = useState<ProcessingAlgorithm[] | null>(null);
  const [editable, setEditable] = useState(false);
  const [fault, setFault] = useState(false);
  const [tick, setTick] = useState(0);
  const [provider, setProvider] = useState("");
  const [category, setCategory] = useState("");
  const org = project.organization_id, pid = project.id;
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  useEffect(() => {
    let active = true;
    Promise.all([listProcessingAlgorithms(client, org, pid), loadProcessingAccess(client, org, pid, accountId)])
      .then(([registry, access]) => {
        if (!active) return;
        if (!access.canRead || !access.unrestricted) throw Error("access");
        setEditable(access.canEdit && project.status === "active"); setCatalog(registry.items); setFault(false);
      }).catch(() => {if (active) {setCatalog([]); setEditable(false); setFault(true);}});
    return () => {active = false;};
  }, [client, org, pid, accountId, project.status, tick]);
  if (fault) return <p role="status">{t("Không đọc được danh mục máy chủ.", "Server registry unavailable.")}{" "}
    <button type="button" onClick={() => setTick(n => n + 1)}>{t("Thử lại", "Retry")}</button></p>;
  if (!catalog) return <p role="status">{t("Đang tải thuật toán…", "Loading algorithms…")}</p>;
  const commands = catalog.filter(item => Object.hasOwn(gisTools, item.id)).map(item => ({
    alias: item.id.replaceAll("_", "").toUpperCase(), label: lang === "vi" ? gisTools[item.id] : item.name, group: "Phân tích",
    disabled: !editable, run: () => onAlgorithm(item.id)
  }));
  const registered = processingToolboxEntries(commands, catalog);
  const providers = new Map(registered.map(({algorithm}) => [algorithm.provider_id, algorithm.provider_name]));
  const groups = new Set(registered.map(({algorithm}) => algorithm.category));
  const matching = searchProcessingToolboxEntries(filterProcessingToolboxEntries(registered, {
    providerId: providers.has(provider) ? provider : undefined, category: groups.has(category) ? category : undefined
  }), query);
  return <section className="desk-toolbox-category">
    <h3>{t("Xử lý trên máy chủ", "Server processing")}</h3>
    {providers.size > 1 && <label>{t("Nhà cung cấp", "Provider")} <select value={provider} onChange={e => setProvider(e.target.value)}>
      <option value="">{t("Tất cả", "All")}</option>
      {Array.from(providers, ([id, name]) => <option key={id} value={id}>{name}</option>)}
    </select></label>}
    {groups.size > 1 && <label>{t("Nhóm", "Category")} <select value={category} onChange={e => setCategory(e.target.value)}>
      <option value="">{t("Tất cả", "All")}</option>
      {Array.from(groups, group => <option key={group}>{group}</option>)}
    </select></label>}
    {matching.length ? <ul className="desk-toolbox-list">{matching.map(({algorithm, command}) =>
      <li key={algorithm.id}><button className="desk-toolbox-choice" type="button" disabled={command.disabled}
        title={algorithm.description} onClick={() => onAlgorithm(algorithm.id)}>{command.label}
        <small>{algorithm.provider_name}</small></button></li>)}</ul> :
      <p className="desk-toolbox-note">{t("Không có thuật toán khớp.", "No matching algorithms.")}</p>}
    {!editable && <p className="desk-toolbox-note">{t("Cần quyền sửa để chạy thuật toán.", "Project edit access is required to run algorithms.")}</p>}
  </section>;
}

export function WorkbenchToolbox({lang, selected, onSelect, processing}: {
  lang: Lang; selected?: WorkbenchToolId | null; onSelect: (id: WorkbenchToolId) => void;
  processing?: ProjectTools;
}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const id = useId();
  const [query, setQuery] = useState("");
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(() => new Set());
  const key = layerSearchText(query.trim());
  const matches = categories.map(category => ({
    ...category,
    tools: category.tools.filter(tool =>
      layerSearchText([category.name[lang], tools[tool].name[lang], tools[tool].summary[lang]].join(" ")).includes(key))
  })).filter(category => category.tools.length);

  function toggle(category: string) {
    setCollapsed(previous => {
      const next = new Set(previous);
      if (next.has(category)) next.delete(category);
      else next.add(category);
      return next;
    });
  }

  const searchLabel = t("Tìm công cụ", "Find a tool");
  return <section className="desk-toolbox" aria-label={t("Công cụ xử lý", "Processing tools")}>
    <label className="desk-toolbox-search">
      <Input allowClear value={query} onChange={setQuery} prefix={<IconSearch aria-hidden="true"/>}
        aria-label={searchLabel} placeholder={searchLabel}/>
    </label>
    {processing && <RegistryTools key={JSON.stringify([processing.accountId, processing.project.organization_id, processing.project.id])}
      {...processing} query={query} lang={lang}/>}
    {!processing && matches.length === 0 && <p className="desk-toolbox-note" role="status">
      {t("Không tìm thấy công cụ.", "No matching tools.")}</p>}
    {matches.map(category => {
      const expanded = !!key || !collapsed.has(category.id);
      const groupId = id + category.id;
      return <div className="desk-toolbox-category" key={category.id}>
        <button type="button" className="desk-toolbox-group" aria-controls={groupId}
          aria-expanded={expanded} disabled={!!key} onClick={() => toggle(category.id)}>
          {expanded ? <IconDown aria-hidden="true"/> : <IconRight aria-hidden="true"/>}
          <span>{category.name[lang]}</span>
        </button>
        <ul className="desk-toolbox-list" id={groupId} hidden={!expanded}>
          {category.tools.map(tool => {
            const Icon = tools[tool].icon;
            return <li key={tool}><button type="button" className="desk-toolbox-choice"
              aria-pressed={tool === selected} onClick={() => onSelect(tool)}>
              <Icon aria-hidden="true"/><span>{tools[tool].name[lang]}</span>
            </button></li>;
          })}
        </ul>
      </div>;
    })}
  </section>;
}

type RunnerProps = {
  lang: Lang;
  tool?: WorkbenchToolId | null;
  layers: readonly WorkbenchToolLayer[];
  initialLayerId?: string | null;
  projectName?: string | null;
  onResult?: (result: WorkbenchToolResult) => void;
};

export type WorkbenchToolResult = {
  tool: WorkbenchToolId;
  title: string;
  layerId: string;
  layerName: string;
  rows: readonly {label: string; value: string}[];
};

export function WorkbenchToolRunner({tool, ...props}: RunnerProps) {
  if (!tool) return <section className="desk-toolbox-runner">
    <p className="desk-toolbox-note">{props.lang === "vi" ? "Chọn một công cụ để bắt đầu." : "Select a tool to get started."}</p>
  </section>;
  return <ToolRun key={tool} tool={tool} {...props}/>;
}

function readToolRows(layer: WorkbenchToolLayer, tool: WorkbenchToolId, lang: Lang): WorkbenchToolResult["rows"] {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const {source} = layer;
  const authoritativeCount = source.feature_count;
  const count = source.feature_count_state === "known" && authoritativeCount != null &&
    Number.isFinite(authoritativeCount) ? authoritativeCount.toLocaleString(lang) : t("Chưa có số liệu", "Unavailable");
  const rows = [{label: t("Số đối tượng", "Feature count"), value: count}];
  if (tool === "feature-count") return rows;
  const crs = source.stored_crs;
  return [
    {label: t("Hình học", "Geometry"), value: geometryLabels[source.schema.geometry_family][lang]},
    {label: t("Hệ tọa độ lưu trữ", "Stored coordinate system"), value: crs ? crs.authority + ":" + crs.code : t("Chưa xác định", "Unknown")},
    ...rows
  ];
}

function ToolRun({lang, tool, layers, initialLayerId, projectName, onResult}: Omit<RunnerProps, "tool"> & {tool: WorkbenchToolId}) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [layerId, setLayerId] = useState<string | null>(null);
  const [completedLayerId, setCompletedLayerId] = useState<string | null>(null);
  const active = layers.find(layer => layer.id === (layerId ?? initialLayerId)) ?? layers[0];
  const result = active?.id === completedLayerId ? active : undefined;

  function run(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!active) return;
    setCompletedLayerId(active.id);
    onResult?.({tool, title: tools[tool].name[lang], layerId: active.id, layerName: active.name, rows: readToolRows(active, tool, lang)});
  }

  return <section className="desk-toolbox-runner" aria-label={tools[tool].name[lang]}>
    <h3>{tools[tool].name[lang]}</h3>
    <p className="desk-toolbox-note">{tools[tool].summary[lang]}</p>
    {!active ? <p className="desk-toolbox-note" role="status">{projectName
      ? t("Dự án chưa có lớp bạn được phép xem thông tin.", "No layers in this project are available for inspection.")
      : t("Mở dự án có dữ liệu để dùng công cụ này.", "Open a project with data to use this tool.")}</p> :
      <form className="desk-toolbox-form" onSubmit={run}>
        <label>{t("Lớp đầu vào", "Input layer")}
          <select value={active.id} onChange={event => {setLayerId(event.target.value); setCompletedLayerId(null);}}>
            {layers.map(layer => <option key={layer.id} value={layer.id}>{layer.name}</option>)}
          </select>
        </label>
        <Button type="primary" size="small" htmlType="submit">{t("Chạy", "Run")}</Button>
      </form>}
    <div role="status" aria-atomic="true">
      {result && <dl className="desk-toolbox-result">
        {readToolRows(result, tool, lang).map(({label, value}) => <div key={label}>
          <dt>{label}</dt><dd>{value}</dd>
        </div>)}
      </dl>}
    </div>
  </section>;
}
