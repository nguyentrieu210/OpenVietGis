import 'package:openvietgis_sdk/openvietgis_sdk.dart';

/// Strictly presentation metadata. No geometry download or write capability.
final class MobileCatalogPage {
 final List<Map<String,dynamic>> rows;
 final String? next;
 const MobileCatalogPage(this.rows,this.next);
 static MobileCatalogPage parse(Map<String,dynamic> response,Scope scope,{required bool plugins,String? after}){
  if(response['organization_id']!=scope.organization||response['project_id']!=scope.project)throw StateError('CATALOG_SCOPE_MISMATCH');
  if(plugins&&response['profile']!='mobile_read_only')throw StateError('CATALOG_PROFILE_MISMATCH');
  final raw=response['items'];
  if(raw is! List||raw.length>(plugins?1000:50))throw StateError('CATALOG_LIMIT');
  final rows=<Map<String,dynamic>>[],ids=<String>{};
  var last=after;
  for(final row in raw){
   if(row is! Map<String,dynamic>)throw StateError('CATALOG_ROW');
   final id=row['id'];
   if(id is! String||!Scope.isUuid(id)||!ids.add(id))throw StateError('CATALOG_ID');
   if(plugins){
    if(row['extension_key'] is! String||row['manifest_version'] is! String||row['status'] is! String||row['mobile_runtime_available']!=false||row['revision'] is! int)throw StateError('CATALOG_PLUGIN');
    rows.add(Map.unmodifiable({'id':id,'name':row['extension_key'],'version':row['manifest_version'],'status':row['status'],'revision':row['revision']}));
   }else{
    if(row['organization_id']!=scope.organization||row['project_id']!=scope.project||row['name'] is! String||row['lifecycle']!='active'||row['layer_revision'] is! int||last!=null&&id.compareTo(last)<=0)throw StateError('CATALOG_LAYER');
    last=id;
    final source=row['source'];
    rows.add(Map.unmodifiable({'id':id,'name':row['name'],'revision':row['layer_revision'],'geometry':source is Map?source['geometry_family']:null,'crs':source is Map?source['stored_crs']:null}));
   }
  }
  final next=response['next_after_id'];
  if(plugins&&next!=null||next!=null&&(next is! String||next!=last||rows.isEmpty))throw StateError('CATALOG_CURSOR');
  return MobileCatalogPage(List.unmodifiable(rows),next as String?);
 }
}
