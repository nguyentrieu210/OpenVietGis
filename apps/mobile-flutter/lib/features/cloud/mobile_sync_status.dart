import 'dart:convert';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

enum SyncQueueState { queued, sending, unknown, conflict, acknowledged, discarded, superseded }
enum SyncAvailability { unavailable, locked, active }

final class SyncQueueItem {
 final String id,source;
 final SyncQueueState state;
 const SyncQueueItem(this.id,this.source,this.state);
 bool get needsReview=>state==SyncQueueState.conflict||state==SyncQueueState.unknown;
}
final class SyncQueuePage {
 final SyncAvailability availability;
 final String? cursor;
 final List<SyncQueueItem> items;
 final bool canEdit;
 const SyncQueuePage(this.availability,this.cursor,this.items,{this.canEdit=false});
 factory SyncQueuePage.parse(String raw,{String? after,int limit=25}){
  if(raw.length>131072||limit<1||limit>100)throw StateError('SYNC_PAGE_LIMIT');
  final data=jsonDecode(raw);
  if(data is! Map<String,dynamic>||data['items'] is! List)throw StateError('SYNC_PAGE_INVALID');
  final availability=SyncAvailability.values.byName(data['state'] as String);
  final rows=data['items'] as List;
  if(rows.length>limit)throw StateError('SYNC_PAGE_LIMIT');
  final cursor=data['cursor'];
  if(availability!=SyncAvailability.active){
   if(rows.isNotEmpty||cursor!=null)throw StateError('SYNC_LOCKED_DATA');
   return SyncQueuePage(availability,null,const []);
  }
  if(cursor is! String||!RegExp(r'^[0-9]{1,19}$').hasMatch(cursor)||BigInt.parse(cursor)>BigInt.parse('9223372036854775807'))throw StateError('SYNC_CURSOR_INVALID');
  final items=<SyncQueueItem>[];
  var last=after;
  for(final row in rows){
   if(row is! Map<String,dynamic>||row.length!=3)throw StateError('SYNC_ROW_INVALID');
   final id=row['operation_id'],source=row['source_id'];
   if(id is! String||!RegExp(r'^[A-Za-z0-9_.:-]{1,128}$').hasMatch(id)||last!=null&&id.compareTo(last)<=0||source is! String||!Scope.isUuid(source))throw StateError('SYNC_ROW_INVALID');
   final state=SyncQueueState.values.byName(row['state'] as String);
   items.add(SyncQueueItem(id,source,state));last=id;
  }
  if(data['can_edit']!=null&&data['can_edit'] is! bool)throw StateError('SYNC_PERMISSION_INVALID');
  return SyncQueuePage(availability,cursor,List.unmodifiable(items),canEdit:data['can_edit']==true);
 }
}
