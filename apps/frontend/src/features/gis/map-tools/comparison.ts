import type {StudioFeatureCollection} from "../../../../../web-next/src/studio-contract";
import type {SpatialLayer} from "../../../project-data";

type Pin=Pick<SpatialLayer,"id"|"source_id">&{source:Pick<SpatialLayer["source"],"content_revision"|"schema_revision">};
export function comparisonFeatures(input:StudioFeatureCollection,layer:Pin):StudioFeatureCollection["features"]{
  return input.features.flatMap(f=>{
    const p=f.properties;
    if(!p || !f.geometry || p.ovgLayerId!==layer.id || p.ovgSourceId!==layer.source_id ||
      p.ovgContent!==layer.source.content_revision || p.ovgSchema!==layer.source.schema_revision ||
      typeof p.ovgFeatureId!=="string" || !p.ovgFeatureId || p.ovgKey!==layer.source_id+":"+p.ovgFeatureId)return [];
    // SecondaryMapView and TemporalMapView consume layerId and the canonical feature key.
    return [{type:"Feature" as const,id:layer.id+":"+p.ovgKey,geometry:f.geometry,properties:{key:p.ovgKey,layerId:layer.id,
      ovgColor:p.ovgColor,ovgOpacity:p.ovgOpacity,ovgRadius:p.ovgRadius,ovgWidth:p.ovgWidth}}];
  });
}
