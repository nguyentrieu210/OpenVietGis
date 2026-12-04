import type {ApiClient} from "@openvietgis/client-sdk";
import {invalidateProjectAccess} from "./project-access-flight";
import {observeOnlineActor} from "./workbenches/features/offline/offline-store";
import {clearAccountPointCheckpoints} from "../../frontend/src/platform/edit-recovery";

// Shared actor-transition cleanup. Never reuse project grants or drafts across actors.
export async function reconcileSessionActor(client:ApiClient,previous:string|null,next:string|null){
 observeOnlineActor(next);
 if(previous===next)return;
 invalidateProjectAccess(client);
 client.setCsrfToken(undefined);
 if(previous){
  clearAccountPointCheckpoints(sessionStorage,previous);
  const [{clearSpatialCache},{clearCadDrafts}]=await Promise.all([import("./SpatialCache"),import("./cad/CadDraftStorage")]);
  await Promise.all([clearSpatialCache(previous),clearCadDrafts(previous)]);
 }
}
