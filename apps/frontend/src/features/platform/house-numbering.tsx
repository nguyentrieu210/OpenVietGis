import {lazy, Suspense, useCallback, useState} from "react";
import {listProjectActivations} from "../../../../../packages/client-sdk/src/platform";
import {searchHouseNumbers, searchHouseNumbersNear} from "../../../../../modules/house_numbering/frontend/api";
import manifest from "../../../../../modules/house_numbering/manifest.json";
import {label, ProjectAccess, useResult, type Context} from "./access";
import {moduleReady} from "./policy";
import "../../../../../modules/house_numbering/frontend/house-numbering.css";

const Registry = lazy(() => import("../../../../../modules/house_numbering/frontend/Workspace").then(m => ({default:m.RegistryPanel})));
const Numbering = lazy(() => import("../../../../../modules/house_numbering/frontend/NumberingPanel").then(m => ({default:m.NumberingPanel})));
const Proposal = lazy(() => import("../../../../../modules/house_numbering/frontend/ProposalPanel").then(m => ({default:m.ProposalPanel})));
const Reconcile = lazy(() => import("../../../../../modules/house_numbering/frontend/ReconcilePanel").then(m => ({default:m.ReconcilePanel})));
const Survey = lazy(() => import("../../../../../modules/house_numbering/frontend/SurveyPanel").then(m => ({default:m.SurveyPanel})));
const Documents = lazy(() => import("../../../../../modules/house_numbering/frontend/DocumentsPanel").then(m => ({default:m.DocumentsPanel})));
const SearchExport = lazy(() => import("../../../../../modules/house_numbering/frontend/SearchExportPanel").then(m => ({default:m.SearchExportPanel})));
const tabs = [
  ["lookup","Tra cứu","Search"], ["registry","Danh bộ","Registry"], ["number","Đánh số","Numbering"],
  ["survey","Khảo sát","Survey"], ["proposal","Phương án","Proposals"], ["reconcile","Đối soát","Reconciliation"],
  ["documents","Hồ sơ","Documents"], ["export","Xuất dữ liệu","Export"]
] as const;

function Lookup({context:c}: {context:Context}) {
  const {client, project} = c;
  const org = project.organization_id, pid = project.id;
  const [input,setInput] = useState("");
  const [query,setQuery] = useState<string | {x:number;y:number;crs_code:number;max_distance:number}>();
  const result = useResult(useCallback(async () => {
    if (!query) return [];
    return (typeof query === "string" ? await searchHouseNumbers(client,org,pid,query) :
      await searchHouseNumbersNear(client,org,pid,{...query,limit:100})).items;
  }, [client,org,pid,query]));
  return <><form onSubmit={e => {e.preventDefault(); setQuery(input.trim()); if (query === input.trim()) result.refresh();}}>
    <label>{label(c,"Số nhà, tuyến hoặc thửa", "House number, route or parcel")} <input maxLength={200} value={input} onChange={e => setInput(e.target.value)}/></label>
    <button disabled={!input.trim()}>{label(c,"Tìm", "Search")}</button></form>
    <details><summary>{label(c,"Tìm quanh tọa độ","Search near a coordinate")}</summary>
      <form onSubmit={e => {
        e.preventDefault();
        const f = new FormData(e.currentTarget);
        setQuery({x:Number(f.get("x")),y:Number(f.get("y")),crs_code:Number(f.get("epsg")),max_distance:Number(f.get("radius"))});
      }}>
        <label>X <input type="number" name="x" step="any" required/></label>
        <label>Y <input type="number" name="y" step="any" required/></label>
        <label>EPSG <input type="number" name="epsg" step="1" min="1" defaultValue="4326" required/></label>
        <label>{label(c,"Bán kính (m)","Radius (m)")} <input type="number" name="radius" step="any" min="0.01" max="10000" defaultValue="100" required/></label>
        <button>{label(c,"Tìm trong bán kính", "Search within radius")}</button>
      </form></details>
    {result.error && <p role="alert">{result.error}</p>}
    {query && result.value && <table><caption>{result.value.length} {label(c,"kết quả", "results")}</caption><tbody>{result.value.map((row,i) =>
      <tr key={String(row.building_id ?? i)}><th>{String(row.house_number ?? "—")}</th><td>{String(row.route_name ?? "—")}</td><td>{String(row.parcel_number ?? "—")}</td></tr>)}</tbody></table>}
  </>;
}

function HouseTools({context:c, rights}: {context:Context; rights:Set<string>}) {
  const {client, project, layers, activeLayerId, selectedFeatureId} = c;
  const org = project.organization_id, pid = project.id;
  const [tab, setTab] = useState<string>("lookup");
  const [mapLink,setMapLink] = useState("");
  const state = useResult(useCallback(() => listProjectActivations(client, org, pid), [client, org, pid]),true);
  const pin = state.value?.items.find(a => a.extension_key === manifest.extension_key);
  if (!moduleReady(pin, manifest.extension_key, manifest.version)) return <p role="status">
    {state.error ?? (state.value ? label(c,"Cần kích hoạt phiên bản số nhà tương thích.", "Activate the compatible house numbering module.") : "…")}
    <button onClick={state.refresh}>{label(c,"Kiểm tra lại", "Check again")}</button> <button onClick={() => c.openPanel("plugins")}>Plugins</button></p>;
  const props = {organizationId:org, projectId:pid};
  const available = tabs.filter(([id]) => id === "lookup" || rights.has("project.edit") &&
    (!["proposal","documents","export","reconcile"].includes(id) || rights.has("project.manage")));
  const selected = available.some(([id]) => id === tab) ? tab : "lookup";
  const panels = {number:Numbering, survey:Survey, proposal:Proposal, reconcile:Reconcile, documents:Documents, export:SearchExport};
  const Tool = panels[selected as keyof typeof panels];
  function showSource(sourceId:string, featureId:string) {
    const matches = layers.filter(l => l.source_id === sourceId && l.organization_id === org && l.project_id === pid &&
      l.capabilities.some(cap => cap.name === "feature_read" && cap.available && cap.actor_authorized));
    const layer = matches.find(l => l.id === activeLayerId) ?? matches[0];
    if (!layer) {setMapLink(label(c,"Lớp liên kết chưa khả dụng.", "Linked layer unavailable."));return;}
    c.selectLayer(layer.id);setMapLink(layer.name + " · " + featureId);c.openPanel("attributes");
  }
  return <section className="platform-pane"><label>{label(c,"Nghiệp vụ", "Workflow")} <select value={selected} onChange={e => setTab(e.target.value)}>
    {available.map(([id,vi,en]) => <option key={id} value={id}>{label(c,vi,en)}</option>)}</select></label>
    <Suspense key={JSON.stringify([pin?.id,pin?.manifest_id,pin?.revision])} fallback={<p role="status">…</p>}>{selected === "lookup" ? <Lookup context={c}/> : selected === "registry" ?
      <Registry {...props} onGoto={showSource} handoffSource={layers.find(l => l.id === activeLayerId)?.source_id ?? ""} handoffFeature={selectedFeatureId ?? ""}/> :
      Tool && <Tool {...props}/>}</Suspense>{mapLink && <p role="status">{mapLink}</p>}</section>;
}
export default function House(c:Context) {
  return <ProjectAccess context={c}>{rights => <HouseTools context={c} rights={rights}/>}</ProjectAccess>;
}
