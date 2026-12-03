/** Public catalog metadata can be loaded without importing any plugin code. */
export type SourceManifest = {
  extension_key: string;
  display_name: string;
  version: string;
  description?: string;
  api_compatibility: string;
  capabilities?: string[];
  permissions?: string[];
  commands?: {id: string; label: string; required_permission?: string}[];
};

export const sourceModules = Object.values(import.meta.glob<SourceManifest>(
  "../../../modules/*/manifest.json", {eager: true, import: "default"},
));
