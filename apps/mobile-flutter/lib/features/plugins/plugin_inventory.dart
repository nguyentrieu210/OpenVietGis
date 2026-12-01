import 'package:openvietgis_sdk/openvietgis_sdk.dart';

/// Metadata inventory only. Server activation never implies a qualified mobile runtime.
class PluginInventory{
 final List<Map<String,dynamic>> manifests,activations;
 const PluginInventory(this.manifests,this.activations);
 static PluginInventory parse(Map<String,dynamic> registered,Map<String,dynamic> active,Scope scope){
  List<Map<String,dynamic>> items(Map<String,dynamic> root){
   final rows=root['items'];
   if(rows is! List||rows.length>1000)throw StateError('INVALID_PLUGIN_INVENTORY');
   return rows.map((row){
    if(row is! Map<String,dynamic>)throw StateError('INVALID_PLUGIN_ROW');
    return Map<String,dynamic>.unmodifiable(row);
   }).toList(growable:false);
  }
  final manifests=items(registered),activations=items(active);
  final ids=<String>{};
  for(final m in manifests){
   final id=m['id'];
   if(id is! String||!Scope.isUuid(id)||!ids.add(id)||m['organization_id']!=scope.organization||m['extension_key'] is! String||m['version'] is! String||m['enabled'] is! bool)throw StateError('INVALID_MANIFEST');
  }
  final activationIds=<String>{};
  for(final a in activations){
   final id=a['id'],manifest=a['manifest_id'];
   if(id is! String||!Scope.isUuid(id)||!activationIds.add(id)||manifest is! String||!Scope.isUuid(manifest)||a['extension_key'] is! String||a['status'] is! String||a['revision'] is! int)throw StateError('INVALID_ACTIVATION');
  }
  return PluginInventory(List.unmodifiable(manifests),List.unmodifiable(activations));
 }
 static Future<PluginInventory> load(ManagedClient client)async{
  final registered=await client.installedManifests();
  final active=await client.projectActivations();
  return parse(registered,active,client.scope);
 }
 String releaseStatus(String extension,String version){
  final registered={for(final m in manifests.where((m)=>m['extension_key']==extension)) m['id']:m};
  final states=<String>[];
  for(final a in activations.where((a)=>a['extension_key']==extension)){
   final manifest=registered[a['manifest_id']];
   final reported=a['manifest_version'];
   final actual=reported??manifest?['version'];
   if(actual is! String||actual.isEmpty||(reported!=null&&manifest!=null&&reported!=manifest['version'])){
    states.add('Chưa xác minh được phiên bản trong dự án');
    continue;
   }
   final status=switch(a['status']){'active'=>'Đang bật','disabled'=>'Đã tắt',_=>'Trạng thái chưa xác định'};
   states.add('$status v$actual trong dự án${actual==version?"":" · Đang xem v$version"}');
  }
  if(states.isNotEmpty)return states.join('\n');
  if(registered.values.any((m)=>m['version']==version))return 'Đã đăng ký v$version trong tổ chức · Chưa bật trong dự án';
  return 'Chưa đăng ký v$version trong tổ chức';
 }
}
