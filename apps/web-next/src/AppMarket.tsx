import React, {useState} from "react";
import type {ExtensionActivation} from "@openvietgis/client-sdk";
import {Actions, Button, Input, Tabs} from "./ui/primitives";
import {normalizeCommand} from "./command-search";
import {compatibleActivation, type Manifest} from "./official-module-registry";

type Props = {
  installed: Manifest[];
  activations: ExtensionActivation[];
  choice: string;
  busy: boolean;
  canManage: boolean;
  open: (key: string) => void;
  toggle: (manifest: Manifest, on: boolean) => void;
  openIntegrations: () => void;
  children?: React.ReactNode;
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

export function AppMarket({installed, activations, choice, busy, canManage, open, toggle, openIntegrations, children}: Props) {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("Tất cả");
  const [view, setView] = useState<"list" | "cards">("list");
  const [selected, setSelected] = useState("");
  const categories = ["Tất cả", "Đã cài", "Chưa cài", ...new Set(installed.map(m => m.listing?.category ?? "Khác")), "Kết nối"];
  const words = normalizeCommand(query).split(/\s+/).filter(Boolean);
  const matches = (text: string) => words.every(word => normalizeCommand(text).includes(word));
  const active = new Map(activations.filter(a => a.status === "active").map(a => [a.extension_key, a]));
  const apps = installed.filter(m => {
    const group = m.listing?.category ?? "Khác";
    const isActive = active.has(m.extension_key);
    const inGroup = category === "Tất cả" || category === group ||
      (category === "Đã cài" && isActive) || (category === "Chưa cài" && !isActive);
    return inGroup && matches([m.display_name, m.extension_key, group, m.description, m.listing?.summary].join(" "));
  });
  const detail = apps.find(m => m.extension_key === selected) ?? apps[0];
  const showCore = (category === "Tất cả" || category === "Đã cài") && matches("GIS Core");
  const showConnectors = (category === "Tất cả" || category === "Kết nối") &&
    matches("Kết nối phần mềm QGIS AutoCAD PostGIS Địa chính 3D");

  function status(m: Manifest) {
    const activation = active.get(m.extension_key);
    if (!activation) return "Chưa cài";
    if (!compatibleActivation(m, activation)) return "Không tương thích";
    return choice === m.extension_key ? "Đang sử dụng" : "Đã cài";
  }

  function actions(m: Manifest) {
    const activation = active.get(m.extension_key);
    const compatible = activation && compatibleActivation(m, activation);
    return <>
      {activation && !compatible && <p>Phiên bản trên dự án: v{activation.manifest_version}. Bản đi kèm Workbench: v{m.version}.</p>}
      <Actions className="ovg-plugin-manager-actions">
        {compatible && <Button variant="primary" onClick={() => open(m.extension_key)}>Mở</Button>}
        {compatible && choice === m.extension_key && <Button onClick={() => open("")}>Ngừng sử dụng</Button>}
        <Button variant={activation ? "default" : "primary"} disabled={busy || !canManage}
          onClick={() => toggle(m, !activation)}>{activation ? "Gỡ khỏi dự án" : "Cài vào dự án"}</Button>
      </Actions>
    </>;
  }

  return <div className="ovg-market ovg:min-w-0 ovg:w-full">
    <div className="ovg-market-top">
      <div className="ovg-market-view"><b>Quản lý và cài đặt plugin</b>
        <Button aria-pressed={view === "list"} onClick={() => setView("list")}>Danh sách</Button>
        <Button aria-pressed={view === "cards"} onClick={() => setView("cards")}>Thẻ</Button>
      </div>
      <Input type="search" placeholder="Tìm ứng dụng…" aria-label="Tìm ứng dụng" value={query} onChange={e => setQuery(e.target.value)}/>
      <Tabs tabs={categories.map(c => [c,c] as const)} tab={category} set={setCategory} className="ovg-market-cats" label="Lọc ứng dụng"/>
    </div>
    {category !== "Kết nối" && view === "list" && <div className="ovg-plugin-manager">
      <div className="ovg-plugin-list" role="group" aria-label="Danh sách plugin">
        {apps.map(m => <button type="button" key={m.extension_key} aria-pressed={detail === m} onClick={() => setSelected(m.extension_key)}>
          <span className="ovg-plugin-list-status" aria-hidden="true">{active.has(m.extension_key) ? (status(m) === "Không tương thích" ? "!" : "✓") : "○"}</span>
          <span>{m.display_name}<small>{status(m)} · v{m.version}</small></span>
        </button>)}
        {!apps.length && <p>Không có plugin phù hợp.</p>}
      </div>
      <div className="ovg-plugin-details ovg:min-w-0">{detail && <>
        <h3>{detail.display_name}</h3><p>{detail.listing?.summary ?? detail.description}</p>
        <dl><dt>Phiên bản</dt><dd>{detail.version}</dd><dt>Nguồn</dt><dd>Plugin chính thức</dd><dt>Trạng thái</dt><dd>{status(detail)}</dd></dl>
        <ModuleDetails manifest={detail}/>{actions(detail)}
      </>}</div>
    </div>}
    {category !== "Kết nối" && view === "cards" && <div className="ovg-market-grid">
      {showCore && <article className="ovg-app">
        <span className="ovg-app-icon" aria-hidden="true" style={{background:"#0f4c81"}}>🗺️</span>
        <div><b>GIS Core</b><p>Bản đồ, lớp dữ liệu, thuộc tính, nhập và biên tập</p></div>
        <footer><span className="ovg-app-badge on">{choice ? "Có sẵn" : "Đang dùng"}</span><Button onClick={() => open("")}>Mở</Button></footer>
      </article>}
      {apps.map(m => <article key={m.extension_key} className="ovg-app">
        <span className="ovg-app-icon" aria-hidden="true" style={{background:m.listing?.color ?? "#7c3aed"}}>{m.listing?.icon ?? "🧩"}</span>
        <div><b>{m.display_name}</b><small>{m.listing?.category ?? "Khác"} · v{m.version} · Chính thức</small>
          <p>{m.listing?.summary ?? m.description}</p><ModuleDetails manifest={m}/>
        </div>
        <footer><span className="ovg-app-badge">{status(m)}</span>{actions(m)}</footer>
      </article>)}
      {!apps.length && !showCore && !showConnectors && <p>Không có ứng dụng phù hợp.</p>}
    </div>}
    {showConnectors && <><h4>Kết nối phần mềm</h4><div className="ovg-market-grid"><article className="ovg-app">
      <span className="ovg-app-icon" aria-hidden="true" style={{background:"#ea580c"}}>⇄</span>
      <div><b>QGIS, AutoCAD, PostGIS, Địa chính, 3D</b><p>Đồng bộ dự án với phần mềm máy bàn và hệ thống khác</p></div>
      <footer><Button variant="primary" onClick={openIntegrations}>Mở trung tâm kết nối</Button></footer>
    </article></div></>}
    {category === "Kết nối" && !showConnectors && <p>Không có kết nối phù hợp.</p>}
    {category === "Tất cả" && !words.length && children && <><h4>Ứng dụng đối tác</h4>{children}</>}
    {!canManage && <p className="ovg-market-note">Cần quyền quản trị dự án để cài hoặc gỡ ứng dụng.</p>}
  </div>;
}
