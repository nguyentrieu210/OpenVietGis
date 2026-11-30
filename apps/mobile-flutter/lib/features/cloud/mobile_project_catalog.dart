import 'package:openvietgis_sdk/openvietgis_sdk.dart';

/// Presentation metadata with canonical source revision pins for online reads.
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
    rows.add(Map.unmodifiable({'id':id,'manifest_id':row['manifest_id'],'name':row['extension_key'],'version':row['manifest_version'],'status':row['status'],'revision':row['revision']}));
   }else{
    if(row['organization_id']!=scope.organization||row['project_id']!=scope.project||row['name'] is! String||row['lifecycle']!='active'||row['layer_revision'] is! int||last!=null&&id.compareTo(last)<=0)throw StateError('CATALOG_LAYER');
    last=id;
    final source=row['source'];
    final schema=source is Map?source['schema']:null;
    rows.add(Map.unmodifiable({'id':id,'name':row['name'],'revision':row['layer_revision'],'geometry':schema is Map?schema['geometry_family']:null,'crs':source is Map?source['stored_crs']:null,'source_id':row['source_id'],'content_revision':source is Map?source['content_revision']:null,'schema_revision':source is Map?source['schema_revision']:null,'ready':source is Map&&source['validation_state']=='ready'}));
   }
  }
  final next=response['next_after_id'];
  if(plugins&&next!=null||next!=null&&(next is! String||next!=last||rows.isEmpty))throw StateError('CATALOG_CURSOR');
  return MobileCatalogPage(List.unmodifiable(rows),next as String?);
 }
}


/// Read-only pinned feature page. No offline persistence; reject mismatched scope,
/// revisions, coordinate reference or cursor before exposing attributes.
final class MobileFeaturePage {
 final List<Map<String,dynamic>> rows;
 final String? next;
 const MobileFeaturePage(this.rows,this.next);
 static bool canRead(Map<String,dynamic> layer){
  final pin=RegExp(r'^[a-f0-9]{64}$');
  return layer['ready']==true&&layer['id'] is String&&Scope.isUuid(layer['id'] as String)&&layer['source_id'] is String&&Scope.isUuid(layer['source_id'] as String)&&layer['content_revision'] is String&&pin.hasMatch(layer['content_revision'] as String)&&layer['schema_revision'] is String&&pin.hasMatch(layer['schema_revision'] as String);
 }
 static MobileFeaturePage parse(Map<String,dynamic> response,Scope scope,Map<String,dynamic> layer,{String? after}){
  if(!canRead(layer))throw StateError('INVALID_LAYER_PIN');
  final context=response['context'],items=response['items'];
  if(context is! Map||context['organization_id']!=scope.organization||context['project_id']!=scope.project||context['layer_id']!=layer['id']||context['source_id']!=layer['source_id']||context['content_revision']!=layer['content_revision']||context['schema_revision']!=layer['schema_revision']||context['geometry_included']!=true||context['response_crs'] is! Map||context['response_crs']['code']!=4326||items is! List||items.length>50)throw StateError('FEATURE_SCOPE_OR_PIN');
  final rows=<Map<String,dynamic>>[];
  var last=after;
  for(final item in items){
   if(item is! Map<String,dynamic>)throw StateError('FEATURE_ROW');
   final id=item['feature_id'],geometry=item['geometry'],attrs=item['attributes'];
   if(id is! String||!RegExp(r'^[A-Za-z0-9_-]{1,128}$').hasMatch(id)||last!=null&&id.compareTo(last)<=0||attrs is! Map<String,dynamic>||geometry is! Map||geometry['coordinate_reference'] is! Map||geometry['coordinate_reference']['code']!=4326||!['Point','MultiPoint','LineString','MultiLineString','Polygon','MultiPolygon'].contains(geometry['type'])||geometry['coordinates'] is! List)throw StateError('FEATURE_ROW');
   var vertices=0;
   bool check(dynamic c,int depth){
    if(c is! List||c.isEmpty||depth>4)return false;
    if(c.length==2&&c.every((x)=>x is num)){vertices++;return vertices<=4096&&(c[0] as num).isFinite&&(c[1] as num).isFinite&&(c[0] as num).abs()<=180&&(c[1] as num).abs()<=90;}
    return c.every((x)=>check(x,depth+1));
   }
   if(!check(geometry['coordinates'],0))throw StateError('FEATURE_COORDINATES');
   rows.add(Map.unmodifiable({'feature_id':id,'attributes':Map<String,dynamic>.unmodifiable(attrs),'geometry':Map.unmodifiable({'type':geometry['type'],'coordinates':geometry['coordinates']})}));
   last=id;
  }
  final next=response['next_after_feature_id'];
  if(next!=null&&(next is! String||next!=last||rows.isEmpty))throw StateError('FEATURE_CURSOR');
  return MobileFeaturePage(List.unmodifiable(rows),next as String?);
 }
}
