import type {SpatialLayer} from "../../../../packages/client-sdk/src/spatial";
import {completeSnapshot} from "./snapshot-guard";
import type {CacheScope,CacheEntry} from "./snapshot-storage";
export function cacheAuthorized(restricted:boolean,permissions:readonly string[],layer:SpatialLayer){
  return layer.lifecycle==="active"&&restricted===false&&permissions.includes("project.read")&&layer.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized);
}
// Permissions and capabilities are freshly fetched, never inferred from cache.
export function permissionFingerprint(permissions:readonly string[]):string{
 return JSON.stringify([...new Set(permissions)].sort());
}
export function cacheScopeMatches(e:CacheEntry,l:SpatialLayer,scope:CacheScope,permissions:readonly string[]){
 return e.scope.account===scope.account&&e.scope.org===scope.org&&e.scope.project===scope.project&&
 e.key===JSON.stringify([scope.account,scope.org,scope.project,l.id])&&
 l.organization_id===scope.org&&l.project_id===scope.project&&
 e.layer.organization_id===scope.org&&e.layer.project_id===scope.project&&
 e.layer.id===l.id&&e.layer.source_id===l.source_id&&
 e.permissionKey===permissionFingerprint(permissions)&&
 JSON.stringify(e.layer.capabilities)===JSON.stringify(l.capabilities);
}
export function cacheMatches(e:CacheEntry,l:SpatialLayer,scope:CacheScope,permissions:readonly string[]){
 return cacheScopeMatches(e,l,scope,permissions)&&e.layer.layer_revision===l.layer_revision&&e.layer.source.schema_revision===l.source.schema_revision&&e.layer.source.content_revision===l.source.content_revision&&completeSnapshot(e.rows,l.source.feature_count);
}
