import {useId, useState, type ReactNode} from "react";
import {Button, Input, Tabs} from "../compat";
import {matchesPlugin} from "./catalog-search";
/** Structural presentation contract; no application or backend dependency. */
export type WorkbenchExtensionManifest={
 extension_key:string;display_name:string;version:string;description?:string;
 permissions?:readonly string[];commands?:readonly {id:string;label:string}[];
 listing?:{category:string;summary:string;icon:string;color:string;permissionLabels?:Record<string,string>};
};
type Manifest=WorkbenchExtensionManifest;
import "./extension-catalog.css";

export type CatalogFilter = { query: string; category: string };

type Props<T extends Manifest> = {
  installed: T[];
  isActive: (manifest: T) => boolean;
  status: (manifest: T) => string;
  actions: (manifest: T) => ReactNode;
  sourceLabel: string;
  core?: {active: boolean; open: () => void};
  openIntegrations?: () => void;
  children?: (filter: CatalogFilter) => ReactNode;
};

function ModuleDetails({manifest}: {manifest: Manifest}) {
  const permissions = manifest.permissions ?? [];
  const commands = manifest.commands ?? [];
  return <div className="ovg-market-disclosures">
    {permissions.length > 0 && <details>
      <summary>Quyền khai báo ({permissions.length})</summary>
      <ul>{permissions.map(id => <li key={id}>{manifest.listing?.permissionLabels?.[id] ?? id}</li>)}</ul>
    </details>}
    {commands.length > 0 && <details>
      <summary>Lệnh của plugin ({commands.length})</summary>
      <ul>{commands.map(command => <li key={command.id}>{command.label}</li>)}</ul>
    </details>}
  </div>;
}

export function PluginCatalog<T extends Manifest>({installed,isActive,status,actions,sourceLabel,core,openIntegrations,children}: Props<T>) {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("Tất cả");
  const [view, setView] = useState<"list" | "cards">("list");
  const [selected, setSelected] = useState("");
  const searchId = useId();
  const categories = ["Tất cả", "Đã cài", "Chưa cài", ...new Set(installed.map(m => m.listing?.category ?? "Khác")), ...(openIntegrations ? ["Kết nối"] : [])];
  const matches = (text: string) => matchesPlugin(query,[text]);
  const apps = installed.filter(m => {
    const group = m.listing?.category ?? "Khác";
    const active = isActive(m);
    const inGroup = category === "Tất cả" || category === group ||
      (category === "Đã cài" && active) || (category === "Chưa cài" && !active);
    return inGroup && matches([m.display_name, m.extension_key, group, m.description, m.listing?.summary, m.version, ...(m.commands ?? []).map(c=>c.label)].join(" "));
  });
  const showCore = core && (category === "Tất cả" || category === "Đã cài") && matches("GIS Core");
  const coreSelected = !!showCore && (selected === "@core" || !apps.length);
  const detail = coreSelected ? undefined : apps.find(m => m.extension_key === selected) ?? apps[0];
  const showConnectors = openIntegrations && (category === "Tất cả" || category === "Kết nối") &&
    matches("Kết nối phần mềm QGIS AutoCAD PostGIS Địa chính 3D");

  return <div className="ovg-market ovg:min-w-0 ovg:w-full">
    <div className="ovg-market-top">
      <div className="ovg-market-view"><b>Quản lý và cài đặt plugin</b>
        <Button aria-pressed={view === "list"} onClick={() => setView("list")}>Danh sách</Button>
        <Button aria-pressed={view === "cards"} onClick={() => setView("cards")}>Thẻ</Button>
      </div>
      <div className="ovg-market-search">
        <Input id={searchId} type="search" placeholder="Tìm ứng dụng…" aria-label="Tìm ứng dụng" maxLength={200} value={query} onChange={e => setQuery(e.target.value)}/>
        {(query || category !== "Tất cả") && <Button onClick={()=>{
          setQuery(""); setCategory("Tất cả"); document.getElementById(searchId)?.focus();
        }}>Xóa bộ lọc</Button>}
      </div>
      <Tabs tabs={categories.map(c => [c,c] as const)} tab={category} set={setCategory} className="ovg-market-cats" label="Lọc ứng dụng"/>
    </div>
    {category !== "Kết nối" && view === "list" && <div className="ovg-plugin-manager">
      <div className="ovg-plugin-list" role="group" aria-label="Danh sách plugin">
        {apps.map(m => <button type="button" key={m.extension_key} aria-pressed={detail === m} onClick={() => setSelected(m.extension_key)}>
          <span className="ovg-plugin-list-status" data-status={!isActive(m)?"available":status(m)==="Không tương thích"?"error":"active"} aria-hidden="true">{isActive(m) ? (status(m) === "Không tương thích" ? "!" : "✓") : "○"}</span>
          <span>{m.display_name}<small>{status(m)} · v{m.version}</small></span>
        </button>)}
        {showCore && <button type="button" aria-pressed={coreSelected} onClick={()=>setSelected("@core")}>
          <span aria-hidden="true">✓</span><span>GIS Core<small>{core.active?"Đang dùng":"Có sẵn"}</small></span></button>}
        {!apps.length && !showCore && <p>Không tìm thấy plugin {sourceLabel.toLocaleLowerCase("vi")} phù hợp.</p>}
      </div>
      <div className="ovg-plugin-details ovg:min-w-0">{detail && <>
        <h3>{detail.display_name}</h3><p>{detail.listing?.summary ?? detail.description}</p>
        <dl><dt>Phiên bản</dt><dd>{detail.version}</dd><dt>Nguồn</dt><dd>{sourceLabel}</dd><dt>Trạng thái</dt><dd>{status(detail)}</dd></dl>
        <ModuleDetails manifest={detail}/>{actions(detail)}
      </>}{coreSelected && core && <><h3>GIS Core</h3><p>Bản đồ, lớp dữ liệu, thuộc tính, nhập và biên tập</p>
        <Button onClick={core.open}>Mở bản đồ</Button></>}</div>
    </div>}
    {category !== "Kết nối" && view === "cards" && <div className="ovg-market-grid">
      {showCore && <article className="ovg-app">
        <span className="ovg-app-icon" aria-hidden="true" style={{background:"var(--ovg-ui-primary)"}}>🗺️</span>
        <div><b>GIS Core</b><p>Bản đồ, lớp dữ liệu, thuộc tính, nhập và biên tập</p></div>
        <footer><span className="ovg-app-badge on">{core.active ? "Đang dùng" : "Có sẵn"}</span><Button onClick={core.open}>Mở</Button></footer>
      </article>}
      {apps.map(m => <article key={m.extension_key} className="ovg-app">
        <span className="ovg-app-icon" aria-hidden="true" style={{background:m.listing?.color ?? "var(--ovg-ui-primary)"}}>{m.listing?.icon ?? "🧩"}</span>
        <div><b>{m.display_name}</b><small>{m.listing?.category ?? "Khác"} · v{m.version} · {sourceLabel}</small>
          <p>{m.listing?.summary ?? m.description}</p><ModuleDetails manifest={m}/>
        </div>
        <footer><span className="ovg-app-badge">{status(m)}</span>{actions(m)}</footer>
      </article>)}
      {!apps.length && !showCore && !showConnectors && <p>Không có ứng dụng phù hợp.</p>}
    </div>}
    {showConnectors && <><h4>Kết nối phần mềm</h4><div className="ovg-market-grid"><article className="ovg-app">
      <span className="ovg-app-icon" aria-hidden="true" style={{background:"var(--ovg-ui-primary)"}}>⇄</span>
      <div><b>QGIS, AutoCAD, PostGIS, Địa chính, 3D</b><p>Đồng bộ dự án với phần mềm máy bàn và hệ thống khác</p></div>
      <footer><Button variant="primary" onClick={openIntegrations}>Mở trung tâm kết nối</Button></footer>
    </article></div></>}
    {category === "Kết nối" && !showConnectors && <p>Không có kết nối phù hợp.</p>}
    {children && ["Tất cả","Đã cài","Chưa cài"].includes(category) && <><h4>Ứng dụng đối tác</h4>{children({query,category})}</>}
  </div>;
}
