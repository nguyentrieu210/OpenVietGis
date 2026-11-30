import 'dart:convert';

/// Compare three versions. Only user-changed fields are candidates for
/// replacement. Concurrent changes require an explicit choice, including geometry.
bool sameJson(Object? a,Object? b){
 if(a is Map&&b is Map)return a.length==b.length&&a.keys.every((k)=>b.containsKey(k)&&sameJson(a[k],b[k]));
 if(a is List&&b is List)return a.length==b.length&&List.generate(a.length,(i)=>i).every((i)=>sameJson(a[i],b[i]));
 return a==b;
}
final class ConflictField{
 final String key;
 final Object? base,local,remote;
 final bool concurrent;
 const ConflictField(this.key,this.base,this.local,this.remote,this.concurrent);
}
List<ConflictField> changedFields(Map<String,dynamic> base,Map<String,dynamic> local,Map<String,dynamic> remote){
 if(!sameJson(base.keys.toList()..sort(),local.keys.toList()..sort())||!sameJson(base.keys.toList()..sort(),remote.keys.toList()..sort()))throw StateError('SCHEMA_CHANGED');
 return [for(final k in base.keys)if(!sameJson(base[k],local[k])&&!sameJson(local[k],remote[k]))ConflictField(k,base[k],local[k],remote[k],!sameJson(base[k],remote[k]))];
}
Map<String,dynamic> reviewedProperties(Map<String,dynamic> remote,List<ConflictField> fields,Map<String,bool> choices){
 final result=Map<String,dynamic>.of(remote);
 for(final f in fields){
  if(!choices.containsKey(f.key))throw StateError('REVIEW_REQUIRED');
  if(choices[f.key]==true)result[f.key]=f.local;
 }
 return result;
}
String displayValue(Object? value){final raw=jsonEncode(value);return raw.length>4096?'${raw.substring(0,4096)}…':raw;}
