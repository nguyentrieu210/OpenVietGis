import type {PluginV2Runtime,listMarketplaceV2} from "../../../../../packages/client-sdk/src/external-plugins";
import type {ExtensionManifest,ExtensionActivation} from "../../../../../packages/client-sdk/src/platform";

type Catalog=Awaited<ReturnType<typeof listMarketplaceV2>>;
export type EtlInstallation={manifest:string;key:string;version:string;release:string;activation:string;revision:number};

export function matchEtlInstallations(catalog:Catalog,manifests:ExtensionManifest[],activations:ExtensionActivation[]):EtlInstallation[] {
  const host=catalog.host_availability;
  if(!catalog.web_read_only_enabled || host?.platform!=="web" || host.profile!=="web_read_only" || !host.online_execution)return [];
  return catalog.items.flatMap(({envelope,release_digest})=>{
    const key=envelope.extension_key,version=envelope.version;
    if(!envelope.platforms.includes("web") || !envelope.permissions.includes("ext."+key+".professional_preview") ||
      !/^[a-f0-9]{64}$/.test(release_digest))return [];
    const manifest=manifests.find(m=>m.enabled && m.extension_key===key && m.version===version);
    const activation=manifest && activations.find(a=>a.manifest_id===manifest.id && a.extension_key===key && a.status==="active" &&
      a.manifest_version===version && a.runtime_compatible!==false && (a.revision ?? 0)>0);
    return manifest && activation ? [{manifest:manifest.id,key,version,release:release_digest,activation:activation.id,revision:activation.revision!}] : [];
  });
}
export function etlRuntimePin(runtime:PluginV2Runtime,installation:EtlInstallation) {
  const root=runtime.dependency_lock.at(-1);
  const permission="ext."+installation.key+".professional_preview";
  if(runtime.profile!=="web_read_only" || !runtime.granted || !runtime.permissions.includes(permission) ||
    runtime.manifest_id!==installation.manifest || runtime.release_digest!==installation.release ||
    runtime.activation_revision!==installation.revision || root?.key!==installation.key || root.version!==installation.version ||
    root.activation_id!==installation.activation || root.manifest_id!==installation.manifest || root.release_digest!==installation.release ||
    root.activation_revision!==installation.revision)return null;
  const action=runtime.document.actions.find(a=>a.command_id==="gis_professional_preview" && a.consent==="read" && a.permission===permission &&
    Object.keys(a.input).length===1 && a.input.request?.kind==="text" && a.input.request.required);
  return action ? {action:action.id,identity:JSON.stringify([installation.key,installation.release,installation.manifest,installation.activation,
    installation.revision,runtime.lock_digest,runtime.catalog_epoch,runtime.grant_revision,action.id])} : null;
}
export function etlInput(text:string) {
  if(text.length>4096)throw Error("Tối đa 4.096 ký tự cho yêu cầu ETL.");
  const request=JSON.parse(text);
  if(request?.operation!=="etl_transform" || !Array.isArray(request.features) || !Array.isArray(request.mapping))
    throw Error("Yêu cầu cần operation etl_transform, mapping và features.");
  return JSON.stringify(request);
}
