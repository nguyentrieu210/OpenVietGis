import 'dart:convert';
import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_status.dart';
void main(){
 const id='12345678-1234-1234-1234-123456789abc';
 test('distinguishes unknown and conflict without treating receipt as delta',(){
  final page=SyncQueuePage.parse(jsonEncode({'state':'active','cursor':'14','items':[{'operation_id':'a','source_id':id,'state':'unknown'},{'operation_id':'b','source_id':id,'state':'conflict'},{'operation_id':'c','source_id':id,'state':'acknowledged'}]}));
  expect(page.items.where((x)=>x.needsReview).length,2);
  expect(page.cursor,'14');
  expect(page.canEdit,false);
 });
 test('rejects locked data and stale cursor order',(){
  expect(()=>SyncQueuePage.parse('{"state":"locked","cursor":"0","items":[]}'),throwsStateError);
  expect(()=>SyncQueuePage.parse(jsonEncode({'state':'active','cursor':'14','items':[{'operation_id':'a','source_id':id,'state':'queued'}]}),after:'a'),throwsStateError);
 });
}
