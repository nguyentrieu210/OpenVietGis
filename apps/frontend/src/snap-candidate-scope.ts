/** Only real rendered GIS geometry is eligible, not labels, task pins or edit previews.
 * A source feature may be rendered by multiple layers; use the largest eligible tolerance. */
type Hit={source?:string;properties?:Record<string,unknown>|null};
export function snapCandidateLimits(hits:readonly Hit[],exclude:string|undefined,limit:(layer:string)=>number|null){const result=new Map<string,number>();for(const hit of hits){if(hit.source!=='core')continue;const key=hit.properties?.key,id=hit.properties?.layerId;if(typeof key!=='string'||!key||key===exclude||typeof id!=='string'||!id)continue;const radius=limit(id);if(radius===null||!Number.isFinite(radius)||radius<=0)continue;result.set(key,Math.max(result.get(key)??0,radius))}return result}
