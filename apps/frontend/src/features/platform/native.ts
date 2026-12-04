import {desktopEntry} from "../../../../web-next/src/entry-route";
import {desktop, unified, localPlugins, nativeProviders} from "../../../../web-next/src/desktop/transport";

export type StandaloneDocument =
  | {store:"desktop"; handle:string}
  | {store:"unified"; handle:string; revision:string};

async function standalone() {
  if (!desktopEntry(new URL(location.href))) throw Error("DESKTOP_HOST_REQUIRED");
  const caps = await desktop.capabilities();
  if (caps.protocol_version !== 1 || caps.standalone !== true) throw Error("STANDALONE_UNAVAILABLE");
  return caps;
}

export async function nativeDiagnostics() {
  const capabilities = await standalone();
  const [providers, plugins, status] = await Promise.all([nativeProviders.status(),localPlugins.catalog(),localPlugins.status()]);
  return {capabilities,providers,plugins,status};
}

// The native entry supplies the handle obtained from opening this Standalone store.
// A Web project UUID is never converted to a native handle here.
export async function backupStandalone(document:StandaloneDocument) {
  await standalone();
  if (!document.handle) throw Error("STANDALONE_DOCUMENT_REQUIRED");
  if (document.store === "desktop") return desktop.backupProject(document.handle);
  if (document.store === "unified" && document.revision) return unified.backup(document.handle,document.revision);
  throw Error("UNSUPPORTED_STORE");
}

export async function restoreStandalone(store:StandaloneDocument["store"]) {
  await standalone();
  if (store === "desktop") return desktop.restoreProject();
  if (store === "unified") return unified.restore();
  throw Error("UNSUPPORTED_STORE");
}
