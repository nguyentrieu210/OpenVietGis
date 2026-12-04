// Generic discovery only; never name a business module in Core.
import type {ExtensionActivation,ExtensionManifest} from "@openvietgis/client-sdk";
import type {StudioPlugin} from "./studio-contract";
import {sourceModules, type SourceManifest} from "../../frontend-lab/src/official-module-manifests";
type MarketListing = {category:string;summary:string;icon:string;color:string;nameEn?:string;searchAliases?:string[];permissionLabels?:Record<string,string>};
export type Manifest=SourceManifest & {listing?:MarketListing};
const loaders=import.meta.glob<StudioPlugin>("../../../modules/*/frontend/studio.tsx",{import:"default"});
const listings=import.meta.glob<MarketListing>("../../../modules/*/frontend/marketplace.json",{eager:true,import:"default"});
const studioPath=(id:string)=>`../../../modules/${id}/frontend/studio.tsx`;
export const installed:Manifest[]=sourceModules.filter(m=>m.api_compatibility==="1.x"&&Object.hasOwn(loaders,studioPath(m.extension_key)))
  .map(m=>{
    const listing=listings[`../../../modules/${m.extension_key}/frontend/marketplace.json`];
    return listing ? {...m,listing} : m;
  });
export const loadPlugin=(id:string)=>loaders[studioPath(id)]?.();

export const compatibleActivation=(m:Manifest,a:ExtensionActivation)=>a.extension_key===m.extension_key&&a.status==="active"&&a.manifest_version===m.version&&a.runtime_compatible===true;
export const compatibleRegistration=(m:Manifest,a:ExtensionManifest)=>a.extension_key===m.extension_key&&a.version===m.version&&a.api_compatibility===m.api_compatibility&&a.enabled===true;
