import type {ReactNode} from "react";
import type {ExtensionActivation} from "@openvietgis/client-sdk";
import {Actions, Button} from "@openvietgis/ui-react/compat";
import {PluginCatalog, type CatalogFilter} from "@openvietgis/ui-react/workbench/extension-catalog";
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
  children?: (filter: CatalogFilter) => ReactNode;
};

export function AppMarket({installed, activations, choice, busy, canManage, open, toggle, openIntegrations, children}: Props) {
  const active = new Map(activations.filter(a => a.status === "active").map(a => [a.extension_key, a]));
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
          title={canManage ? undefined : "Cần quyền quản trị dự án để cài hoặc gỡ"}
          onClick={() => toggle(m, !activation)}>{activation ? "Gỡ khỏi dự án" : "Cài vào dự án"}</Button>
      </Actions>
    </>;
  }

  return <><PluginCatalog installed={installed} isActive={m=>active.has(m.extension_key)} status={status} actions={actions}
    sourceLabel="Plugin chính thức" core={{active:!choice,open:()=>open("")}} openIntegrations={openIntegrations}>{children}</PluginCatalog>
    {!canManage && <p className="ovg-market-note">Cần quyền quản trị dự án để cài hoặc gỡ ứng dụng.</p>}</>;
}
