import type {AllowlistedHost, ExternalConnection, ExternalProviderPreview} from "../../../../../../packages/client-sdk/src/platform";

export function allowedEndpoint(input: string, host: AllowlistedHost) {
  if (!host.enabled || !/^https?:\/\//.test(input) || /[?#\\\s]/.test(input) || input.length > 1000) return false;
  const authority = input.split("://")[1]?.split("/")[0];
  if (!authority || /[@%]/.test(authority)) return false;
  try {
    const url = new URL(input);
    return url.hostname === host.hostname && host.allowed_schemes.includes(url.protocol.slice(0,-1)) &&
      host.allowed_ports.includes(Number(url.port || (url.protocol === "https:" ? 443 : 80)));
  } catch { return false; }
}

export const activeSource = (row: ExternalConnection) => row.lifecycle === "active" && row.availability !== "revoked" && row.read_only;

export function previewMatches(source: ExternalConnection, sample: ExternalProviderPreview, viewport: boolean) {
  return activeSource(source) && sample.connection_id === source.id && sample.cache_generation === source.cache_generation &&
    sample.availability === "available" && sample.scope === (viewport ? "operator_approved_viewport" : "operator_approved_sample");
}
