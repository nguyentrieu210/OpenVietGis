export type SourceManifest={extension_key:string;display_name:string;description?:string;version:string;api_compatibility:string;permissions?:string[]};
/** Gateway: only manifest data of the official modules, never their code. */
export const sourceModules=Object.values(import.meta.glob<SourceManifest>("../../../modules/*/manifest.json",{eager:true,import:"default"}));
