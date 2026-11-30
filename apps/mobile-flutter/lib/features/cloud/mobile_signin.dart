import 'dart:async';
import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';
import 'package:path_provider/path_provider.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:http/http.dart' as http;
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_identity_links.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_credential_vault.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_status.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

/// Candidate identity only: no managed project authorization is inferred.
final class MobileSignIn {
 final MobileIdentityLinks links;
 final MobileCredentialVault vault;
 final http.Client Function() clientFactory;
 NativeIdentityClient? _identity;
 MobileCredentials? _credentials;
 ManagedClient? _catalog;
 bool get catalogReady=>signedIn&&_catalog!=null;
 String? get deviceId=>_device;
 String? _device;
 Uri? _origin;
 String? _organization,_project;
 bool _pending=false,_busy=false,_remember=false;
 static const restoreEnabled=bool.fromEnvironment('OVG_MOBILE_IDENTITY_RESTORE_CANDIDATE');
 static const _resumeKey='ovg.mobile.resume.v1';
 bool get remembered=>_remember;
 int _epoch=0;
 MobileSignIn({MobileIdentityLinks? links,MobileCredentialVault? vault,http.Client Function()? clientFactory}):
  links=links??MobileIdentityLinks(),vault=vault??MobileCredentialVault(),clientFactory=clientFactory??http.Client.new;
 bool get pending=>_pending;
 bool get busy=>_busy;
 Scope? get identityScope=>_credentials?.scope;
 bool get signedIn=>_credentials!=null&&!_credentials!.expiring;
 Duration get identityLifetime=>_credentials?.lifetime??Duration.zero;
 static String newDevice(){
  final rng=Random.secure(),b=List<int>.generate(16,(_)=>rng.nextInt(256));
  b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;
  final h=b.map((x)=>x.toRadixString(16).padLeft(2,'0')).join();
  return '${h.substring(0,8)}-${h.substring(8,12)}-${h.substring(12,16)}-${h.substring(16,20)}-${h.substring(20)}';
 }
 Future<bool> available(Uri origin)=>links.available(origin);
 Future<void> begin(Uri origin,{required String organization,required String project,bool remember=false})async{
  if(_busy||_pending||_credentials!=null)throw StateError('SIGN_IN_ACTIVE');
  if(!Scope.isUuid(organization)||!Scope.isUuid(project))throw ArgumentError('INVALID_PROJECT_SCOPE');
  final epoch=++_epoch;_busy=true;
  try{
   if(remember&&!restoreEnabled)throw StateError('RESTORE_DISABLED');
   if(remember&&await savedSession()!=null)throw StateError('FORGET_OLD_SESSION_FIRST');
   _remember=remember;
   final device=newDevice();
   _origin=origin;_device=device;_organization=organization;_project=project;
   await links.begin(origin:origin,device:device);
   if(epoch!=_epoch)throw StateError('SIGN_IN_CANCELLED');
   _pending=true;
  }catch(_){if(epoch==_epoch){await cancel();}rethrow;}
  finally{if(epoch==_epoch)_busy=false;}
 }
 Future<bool> complete(Uri origin)async{
  if(!_pending||_busy||_origin!=origin)return false;
  final epoch=_epoch;_busy=true;
  NativeIdentityClient? identity;
  MobileCredentials? credentials;
  final device=_device!,organization=_organization!,project=_project!;
  try{
   final grant=await links.take(origin);
   if(epoch!=_epoch)return false;
   if(grant==null)return false;
   _pending=false;
   if(grant.device!=device)throw StateError('DEVICE_MISMATCH');
   identity=NativeIdentityClient(origin,clientFactory());
   _identity=identity;
   credentials=await identity.exchangeReviewedGrant(code:grant.code,verifier:grant.verifier,device:device,organization:organization,project:project);
   await identity.verifySession(credentials,device:device);
   if(epoch!=_epoch)throw StateError('SIGN_IN_CANCELLED');
   // Verify native storage. Persist only after explicit restore consent;
   // otherwise the destructive read leaves no refresh token on disk.
   await vault.save(credentials,device);
   final token=await vault.take(credentials.scope,device);
   if(token!=credentials.refresh)throw StateError('VAULT_MISMATCH');
   if(_remember)await _persist(credentials,device);
   if(epoch!=_epoch)throw StateError('SIGN_IN_CANCELLED');
   _attach(credentials);
   return true;
  }catch(_){
   if(credentials!=null){
    try{await vault.delete(credentials.scope,device);}catch(_){}
    if(_remember){try{await (await SharedPreferences.getInstance()).remove(_resumeKey);}catch(_){}}
    try{await identity?.revoke(credentials);}catch(_){}
   }
   identity?.close();
   if(epoch==_epoch){_catalog?.close();_catalog=null;}
   if(epoch==_epoch){_identity=null;_credentials=null;_pending=false;}
   rethrow;
  }finally{if(epoch==_epoch)_busy=false;}
 }
 /// Non-secret resume descriptor only. Refresh credentials never enter preferences.
 Future<({Scope scope,String device})?> savedSession()async{
  if(!restoreEnabled)return null;
  final raw=(await SharedPreferences.getInstance()).getString(_resumeKey);
  if(raw==null)return null;
  if(raw.length>2048)throw StateError('INVALID_RESUME_DESCRIPTOR');
  final v=jsonDecode(raw) as Map<String,dynamic>;
  if(v.length!=7)throw StateError('INVALID_RESUME_DESCRIPTOR');
  final scope=Scope(origin:v['origin'] as String,issuer:v['issuer'] as String,subject:v['subject'] as String,organization:v['organization'] as String,project:v['project'] as String,session:v['session'] as String);
  final device=v['device'] as String;
  if(!Scope.isUuid(device)||scope.issuer!=scope.origin.origin)throw StateError('INVALID_RESUME_DESCRIPTOR');
  return (scope:scope,device:device);
 }
 Future<void> _persist(MobileCredentials c,String device)async{
  final scope=c.scope;
  final prefs=await SharedPreferences.getInstance();
  // Publish metadata only after the native vault has successfully stored the token.
  await vault.save(c,device);
  if(!await prefs.setString(_resumeKey,jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'session':scope.session,'device':device}))){
   await vault.delete(scope,device);throw StateError('RESUME_DESCRIPTOR_FAILED');
  }
 }
 void _attach(MobileCredentials c){
  _credentials=c;
  final client=clientFactory();
  try{_catalog=ManagedClient(c.scope,ScopedMobileTransport(scope:c.scope,credentials:c,rotate:(_)async=>throw StateError('REAUTHENTICATE'),client:client,dedicatedReadOnly:true));}
  catch(_){client.close();_credentials=null;rethrow;}
 }
 Future<void> restore(Uri origin)async{
  if(!restoreEnabled||_busy||_pending||_credentials!=null)throw StateError('RESTORE_UNAVAILABLE');
  final epoch=++_epoch;_busy=true;
  NativeIdentityClient? identity;MobileCredentials? next;
  ({Scope scope,String device})? saved;
  try{
   saved=await savedSession();
   if(saved==null||saved.scope.origin.origin!=origin.origin||!await available(origin)||epoch!=_epoch)throw StateError('RESTORE_SCOPE_DENIED');
   final token=await vault.take(saved.scope,saved.device);
   if(token==null||epoch!=_epoch)throw StateError('REAUTHENTICATE');
   identity=NativeIdentityClient(origin,clientFactory());
   next=await identity.restoreReviewedSession(saved.scope,token,device:saved.device);
   if(epoch!=_epoch)throw StateError('RESTORE_CANCELLED');
   await _persist(next,saved.device);
   if(epoch!=_epoch)throw StateError('RESTORE_CANCELLED');
   _identity=identity;_origin=origin;_device=saved.device;_organization=saved.scope.organization;_project=saved.scope.project;_remember=true;
   _attach(next);
  }catch(_){
   if(next!=null){try{await identity?.revoke(next);}catch(_){}}
   identity?.close();
   if(saved!=null&&saved.scope.origin.origin==origin.origin){
    try{await vault.delete(saved.scope,saved.device);}catch(_){}
    try{await (await SharedPreferences.getInstance()).remove(_resumeKey);}catch(_){}
   }
   if(epoch==_epoch){_identity=null;_credentials=null;_catalog?.close();_catalog=null;_remember=false;}
   rethrow;
  }finally{if(epoch==_epoch)_busy=false;}
 }
 Future<void> forgetSaved()async{
  if(_busy||_pending||_credentials!=null)throw StateError('SESSION_ACTIVE');
  final saved=await savedSession();
  if(saved!=null)await vault.delete(saved.scope,saved.device);
  await (await SharedPreferences.getInstance()).remove(_resumeKey);
 }
 /// Leave a remembered session locally. All native data authority closes;
 /// restoring it requires an online refresh plus a freshly signed lease.
 Future<void> suspend()async{
  if(!_remember||_busy||_pending){await cancel();return;}
  ++_epoch;_catalog?.close();_catalog=null;_identity?.close();_identity=null;
  _credentials=null;_device=null;_origin=null;_organization=null;_project=null;_remember=false;
  await managedSyncLock();await links.cancel();
 }
 Future<T> _read<T>(Future<T> Function(ManagedClient) action)async{
  final client=_catalog,epoch=_epoch;
  if(!catalogReady||client==null)throw StateError('PROJECT_READ_UNAVAILABLE');
  try{
   final value=await action(client).timeout(const Duration(seconds:30));
   if(epoch!=_epoch||!catalogReady||!identical(client,_catalog))throw StateError('SCOPE_CLOSED');
   return value;
  }on ProtocolError catch(e){
   // Stale revision or oversized page is recoverable by re-reading metadata;
   // permission errors remain fail-closed.
   if(![409,413,422].contains(e.status)&&epoch==_epoch&&identical(client,_catalog)){client.close();_catalog=null;}
   rethrow;
  }catch(_){
   if(epoch==_epoch&&identical(client,_catalog)){client.close();_catalog=null;}
   rethrow;
  }
 }
 Future<Map<String,dynamic>> readLayers({String? afterId})=>_read((c)=>c.mobileProjectLayers(afterId:afterId,limit:50));
 Future<Map<String,dynamic>> readCurrentFeature(String layer,String feature)=>_read((c)=>c.mobileCurrentFeature(layer,feature));
 Future<Map<String,dynamic>> aiRequest(String action,Map<String,dynamic> body)=>_read((c)=>c.mobileAi(action,body));
 Future<Map<String,dynamic>> readTilesets()=>_read((c)=>c.mobileTilesets());
 Future<Map<String,dynamic>> readTile(String id,String uri)=>_read((c)=>c.mobileTile(id,uri));
 Future<Map<String,dynamic>> readTilesetManifest(String id)=>_read((c)=>c.mobileTilesetManifest(id));
 Future<Map<String,dynamic>> readPluginRuntime(String manifest,String host)=>_read((c)=>c.mobilePluginRuntime(manifest,host));
 Future<Map<String,dynamic>> invokePlugin(String manifest,String host,Map<String,dynamic> input)=>_read((c)=>c.mobilePluginInvoke(manifest,host,input));
 Future<Map<String,dynamic>> readPlugins()=>_read((c)=>c.mobileProjectPlugins());
 Future<Map<String,dynamic>> readFeatures(String layer,{required String contentRevision,required String schemaRevision,String? after})=>_read((c)=>c.mobileProjectFeatures(layer,contentRevision:contentRevision,schemaRevision:schemaRevision,afterFeatureId:after));
 /// Status is tied to the exact live human identity and native enrolled scope.
 Future<SyncQueuePage> readSyncStatus({String? after})async{
  final scope=identityScope,device=_device,epoch=_epoch;
  if(!signedIn||scope==null||device==null)throw StateError('SYNC_IDENTITY_REQUIRED');
  final raw=await managedSyncStatus(scopeJson:jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session}),after:after,limit:25);
  if(epoch!=_epoch||!signedIn||!scope.same(identityScope!))throw StateError('SCOPE_CLOSED');
  return SyncQueuePage.parse(raw,after:after);
 }
 /// One explicit online commit, no automatic retry.
 Future<Map<String,dynamic>> commitOnline(Map<String,dynamic> body)async{
  final client=_catalog,epoch=_epoch;
  if(!catalogReady||client==null)throw StateError('PROJECT_READ_UNAVAILABLE');
  final value=await client.mobileCommit(body).timeout(const Duration(seconds:30));
  if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CLOSED');
  return value;
 }
 Future<Map<String,dynamic>> readOnlineReceipt(String id)async{
  final client=_catalog,epoch=_epoch;
  if(!catalogReady||client==null)throw StateError('PROJECT_READ_UNAVAILABLE');
  final value=await client.mobileReceipt(id).timeout(const Duration(seconds:30));
  if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CLOSED');
  return value;
 }
 Future<void> lockSync()=>managedSyncLock();
 Future<({List<Map<String,dynamic>> rows,Map<String,dynamic> pins,String cursor})> offlineFeatures(String layer,{String? after})async{
  final scope=identityScope,device=_device,epoch=_epoch;
  if(!signedIn||scope==null||device==null||!Scope.isUuid(layer))throw StateError('OFFLINE_SCOPE_REQUIRED');
  final raw=await managedOfflineFeatures(scopeJson:jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session}),layerId:layer,after:after);
  if(epoch!=_epoch||!signedIn)throw StateError('SCOPE_CLOSED');
  final result=jsonDecode(raw);
  if(result is! Map||result['layer_id']!=layer||result['crs']!=4326||result['items'] is! List||(result['items'] as List).length>50)throw StateError('OFFLINE_PAGE_INVALID');
  final pins=result['pins'],cursor=result['cursor'];
  final revision=RegExp(r'^[a-f0-9]{64}
   if(item is! Map||item['feature_id'] is! String||item['geometry'] is! Map||item['properties'] is! Map)throw StateError('OFFLINE_FEATURE_INVALID');
   return <String,dynamic>{'feature_id':item['feature_id'],'geometry':item['geometry'],'attributes':Map<String,dynamic>.from(item['properties'] as Map)};
  }).toList();
  return (rows:rows,pins:Map<String,dynamic>.unmodifiable(pins),cursor:cursor);
 }
 Future<void> enrollOffline(List<String> layers,{bool requestEdit=false})async{
  final scope=identityScope,device=_device,epoch=_epoch;
  if(!catalogReady||scope==null||device==null)throw StateError('SYNC_IDENTITY_REQUIRED');
  final scopeJson=jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
  try{
   // A replacement grant must start from a closed native view. The store
   // refuses replacement if unresolved edits remain or the cursor regresses.
   await lockSync();
   final root=await getApplicationSupportDirectory();
   final challenge=await managedOfflineBegin(scopeJson:scopeJson);
   final response=await _read((c)=>c.mobileOfflinePackage(layers,challenge:challenge,consent:true,requestEdit:requestEdit));
   if(epoch!=_epoch||!catalogReady||response['profile']!=(requestEdit?'mobile_offline_edit_candidate':'mobile_offline_read_only'))throw StateError('SCOPE_CLOSED');
   Uint8List bytes(String field,int max){
    final s=response[field];
    if(s is! String||s.length>((max+2)~/3)*4)throw StateError('OFFLINE_PACKAGE_LIMIT');
    final b=base64Decode(s);if(b.length>max)throw StateError('OFFLINE_PACKAGE_LIMIT');return b;
   }
   await managedOfflineInstall(rootPath:root.path,scopeJson:scopeJson,lease:bytes('lease',8192),signature:bytes('signature',64),challengeSignature:bytes('challenge_signature',64),package:bytes('package',10*1024*1024));
   if(epoch!=_epoch||!catalogReady){await lockSync();throw StateError('SCOPE_CLOSED');}
  }catch(_){await lockSync();rethrow;}
 }
 String _nativeScope(){
  final scope=identityScope,device=_device;
  if(!signedIn||scope==null||device==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  return jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
 }
 Future<void> stageOffline(Map<String,dynamic> layer,Map<String,dynamic> operation)async{
  final scope=identityScope;if(scope==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  final intent={'session_id':scope.session,'source_id':layer['source_id'],'base_content_revision':layer['content_revision'],'base_schema_revision':layer['schema_revision'],'operation_id':'mobile-${scope.session}-${newDevice()}','allow_deletes':false,'operations':[operation]};
  await managedStageEdit(scopeJson:_nativeScope(),intentJson:jsonEncode(intent));
 }
 Future<Map<String,dynamic>> inspectOffline(String id)async=>jsonDecode(await managedOutboxIntent(scopeJson:_nativeScope(),operationId:id)) as Map<String,dynamic>;
 Future<void> discardOffline(String id)=>managedDiscardEdit(scopeJson:_nativeScope(),operationId:id);
 Future<void> _acceptReceipt(String nativeScope,Map<String,dynamic> receipt)async{
  Uint8List decode(String name,int max){
   final value=receipt[name];if(value is! String||value.length>((max+2)~/3)*4)throw StateError('RECEIPT_LIMIT');
   final raw=base64Decode(value);if(raw.length>max)throw StateError('RECEIPT_LIMIT');return raw;
  }
  await managedAcceptSignedReceipt(scopeJson:nativeScope,payload:decode('payload',65536),signature:decode('signature',64));
 }
 Future<void> sendOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  // The Rust store transitions to sending before handing out immutable bytes.
  // Any timeout or ambiguous failure is recorded as unknown, never retried.
  final raw=await managedBeginSend(scopeJson:nativeScope,operationId:id);
  try{
   final intent=jsonDecode(raw) as Map<String,dynamic>;
   if(intent['operation_id']!=id||epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   final receipt=await client.mobileCommit({'source_id':intent['source_id'],'operation_id':id,'base_content_revision':intent['base_content_revision'],'base_schema_revision':intent['base_schema_revision'],'operations':intent['operations'],'consent':true,'signed_receipt':true}).timeout(const Duration(seconds:30));
   if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   await _acceptReceipt(nativeScope,receipt);
  }on ProtocolError catch(e){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:e.status==409||e.status==422||e.status==413);}catch(_){}
   rethrow;
  }catch(_){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:false);}catch(_){}
   rethrow;
  }
 }
 Future<void> recoverOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  final receipt=await client.mobileSignedReceipt(id).timeout(const Duration(seconds:30));
  if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
  await _acceptReceipt(nativeScope,receipt);
 }
 /// Close local state first. Revocation is best effort and never retried
 /// with an uncertain token; return false if server revocation is unknown.
 Future<bool> cancel()async{
  ++_epoch;_pending=false;_busy=false;
  _catalog?.close();_catalog=null;
  final identity=_identity,credentials=_credentials,device=_device;
  _identity=null;_credentials=null;_device=null;_origin=null;_organization=null;_project=null;
  final remembered=_remember;_remember=false;
  var confirmed=true;
  if(remembered){try{await (await SharedPreferences.getInstance()).remove(_resumeKey);}catch(_){confirmed=false;}}
  try{await managedSyncLock();}catch(_){confirmed=false;}
  await links.cancel();
  if(credentials!=null&&device!=null){
   try{await vault.delete(credentials.scope,device);}catch(_){confirmed=false;}
   try{if(identity==null){confirmed=false;}else{await identity.revoke(credentials);}}catch(_){confirmed=false;}
  }
  identity?.close();
  return confirmed;
 }
}
);
  if(pins is! Map<String,dynamic>||pins['source_id'] is! String||!Scope.isUuid(pins['source_id'] as String)||pins['content_revision'] is! String||!revision.hasMatch(pins['content_revision'] as String)||pins['schema_revision'] is! String||!revision.hasMatch(pins['schema_revision'] as String)||cursor is! String||!RegExp(r'^[0-9]{1,19}
   if(item is! Map||item['feature_id'] is! String||item['geometry'] is! Map||item['properties'] is! Map)throw StateError('OFFLINE_FEATURE_INVALID');
   return <String,dynamic>{'feature_id':item['feature_id'],'geometry':item['geometry'],'attributes':Map<String,dynamic>.from(item['properties'] as Map)};
  }).toList();
 }
 Future<void> enrollOffline(List<String> layers,{bool requestEdit=false})async{
  final scope=identityScope,device=_device,epoch=_epoch;
  if(!catalogReady||scope==null||device==null)throw StateError('SYNC_IDENTITY_REQUIRED');
  final scopeJson=jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
  try{
   // A replacement grant must start from a closed native view. The store
   // refuses replacement if unresolved edits remain or the cursor regresses.
   await lockSync();
   final root=await getApplicationSupportDirectory();
   final challenge=await managedOfflineBegin(scopeJson:scopeJson);
   final response=await _read((c)=>c.mobileOfflinePackage(layers,challenge:challenge,consent:true,requestEdit:requestEdit));
   if(epoch!=_epoch||!catalogReady||response['profile']!=(requestEdit?'mobile_offline_edit_candidate':'mobile_offline_read_only'))throw StateError('SCOPE_CLOSED');
   Uint8List bytes(String field,int max){
    final s=response[field];
    if(s is! String||s.length>((max+2)~/3)*4)throw StateError('OFFLINE_PACKAGE_LIMIT');
    final b=base64Decode(s);if(b.length>max)throw StateError('OFFLINE_PACKAGE_LIMIT');return b;
   }
   await managedOfflineInstall(rootPath:root.path,scopeJson:scopeJson,lease:bytes('lease',8192),signature:bytes('signature',64),challengeSignature:bytes('challenge_signature',64),package:bytes('package',10*1024*1024));
   if(epoch!=_epoch||!catalogReady){await lockSync();throw StateError('SCOPE_CLOSED');}
  }catch(_){await lockSync();rethrow;}
 }
 String _nativeScope(){
  final scope=identityScope,device=_device;
  if(!signedIn||scope==null||device==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  return jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
 }
 Future<void> stageOffline(Map<String,dynamic> layer,Map<String,dynamic> operation)async{
  final scope=identityScope;if(scope==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  final intent={'session_id':scope.session,'source_id':layer['source_id'],'base_content_revision':layer['content_revision'],'base_schema_revision':layer['schema_revision'],'operation_id':'mobile-${scope.session}-${newDevice()}','allow_deletes':false,'operations':[operation]};
  await managedStageEdit(scopeJson:_nativeScope(),intentJson:jsonEncode(intent));
 }
 Future<Map<String,dynamic>> inspectOffline(String id)async=>jsonDecode(await managedOutboxIntent(scopeJson:_nativeScope(),operationId:id)) as Map<String,dynamic>;
 Future<void> discardOffline(String id)=>managedDiscardEdit(scopeJson:_nativeScope(),operationId:id);
 Future<void> _acceptReceipt(String nativeScope,Map<String,dynamic> receipt)async{
  Uint8List decode(String name,int max){
   final value=receipt[name];if(value is! String||value.length>((max+2)~/3)*4)throw StateError('RECEIPT_LIMIT');
   final raw=base64Decode(value);if(raw.length>max)throw StateError('RECEIPT_LIMIT');return raw;
  }
  await managedAcceptSignedReceipt(scopeJson:nativeScope,payload:decode('payload',65536),signature:decode('signature',64));
 }
 Future<void> sendOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  // The Rust store transitions to sending before handing out immutable bytes.
  // Any timeout or ambiguous failure is recorded as unknown, never retried.
  final raw=await managedBeginSend(scopeJson:nativeScope,operationId:id);
  try{
   final intent=jsonDecode(raw) as Map<String,dynamic>;
   if(intent['operation_id']!=id||epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   final receipt=await client.mobileCommit({'source_id':intent['source_id'],'operation_id':id,'base_content_revision':intent['base_content_revision'],'base_schema_revision':intent['base_schema_revision'],'operations':intent['operations'],'consent':true,'signed_receipt':true}).timeout(const Duration(seconds:30));
   if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   await _acceptReceipt(nativeScope,receipt);
  }on ProtocolError catch(e){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:e.status==409||e.status==422||e.status==413);}catch(_){}
   rethrow;
  }catch(_){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:false);}catch(_){}
   rethrow;
  }
 }
 Future<void> recoverOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  final receipt=await client.mobileSignedReceipt(id).timeout(const Duration(seconds:30));
  if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
  await _acceptReceipt(nativeScope,receipt);
 }
 /// Close local state first. Revocation is best effort and never retried
 /// with an uncertain token; return false if server revocation is unknown.
 Future<bool> cancel()async{
  ++_epoch;_pending=false;_busy=false;
  _catalog?.close();_catalog=null;
  final identity=_identity,credentials=_credentials,device=_device;
  _identity=null;_credentials=null;_device=null;_origin=null;_organization=null;_project=null;
  final remembered=_remember;_remember=false;
  var confirmed=true;
  if(remembered){try{await (await SharedPreferences.getInstance()).remove(_resumeKey);}catch(_){confirmed=false;}}
  try{await managedSyncLock();}catch(_){confirmed=false;}
  await links.cancel();
  if(credentials!=null&&device!=null){
   try{await vault.delete(credentials.scope,device);}catch(_){confirmed=false;}
   try{if(identity==null){confirmed=false;}else{await identity.revoke(credentials);}}catch(_){confirmed=false;}
  }
  identity?.close();
  return confirmed;
 }
}
).hasMatch(cursor))throw StateError('OFFLINE_PINS_INVALID');
  final rows=(result['items'] as List).map((item){
   if(item is! Map||item['feature_id'] is! String||item['geometry'] is! Map||item['properties'] is! Map)throw StateError('OFFLINE_FEATURE_INVALID');
   return <String,dynamic>{'feature_id':item['feature_id'],'geometry':item['geometry'],'attributes':Map<String,dynamic>.from(item['properties'] as Map)};
  }).toList();
 }
 Future<void> enrollOffline(List<String> layers,{bool requestEdit=false})async{
  final scope=identityScope,device=_device,epoch=_epoch;
  if(!catalogReady||scope==null||device==null)throw StateError('SYNC_IDENTITY_REQUIRED');
  final scopeJson=jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
  try{
   // A replacement grant must start from a closed native view. The store
   // refuses replacement if unresolved edits remain or the cursor regresses.
   await lockSync();
   final root=await getApplicationSupportDirectory();
   final challenge=await managedOfflineBegin(scopeJson:scopeJson);
   final response=await _read((c)=>c.mobileOfflinePackage(layers,challenge:challenge,consent:true,requestEdit:requestEdit));
   if(epoch!=_epoch||!catalogReady||response['profile']!=(requestEdit?'mobile_offline_edit_candidate':'mobile_offline_read_only'))throw StateError('SCOPE_CLOSED');
   Uint8List bytes(String field,int max){
    final s=response[field];
    if(s is! String||s.length>((max+2)~/3)*4)throw StateError('OFFLINE_PACKAGE_LIMIT');
    final b=base64Decode(s);if(b.length>max)throw StateError('OFFLINE_PACKAGE_LIMIT');return b;
   }
   await managedOfflineInstall(rootPath:root.path,scopeJson:scopeJson,lease:bytes('lease',8192),signature:bytes('signature',64),challengeSignature:bytes('challenge_signature',64),package:bytes('package',10*1024*1024));
   if(epoch!=_epoch||!catalogReady){await lockSync();throw StateError('SCOPE_CLOSED');}
  }catch(_){await lockSync();rethrow;}
 }
 String _nativeScope(){
  final scope=identityScope,device=_device;
  if(!signedIn||scope==null||device==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  return jsonEncode({'origin':scope.origin.origin,'issuer':scope.issuer,'subject':scope.subject,'organization':scope.organization,'project':scope.project,'device':device,'session':scope.session});
 }
 Future<void> stageOffline(Map<String,dynamic> layer,Map<String,dynamic> operation)async{
  final scope=identityScope;if(scope==null)throw StateError('OFFLINE_SCOPE_REQUIRED');
  final intent={'session_id':scope.session,'source_id':layer['source_id'],'base_content_revision':layer['content_revision'],'base_schema_revision':layer['schema_revision'],'operation_id':'mobile-${scope.session}-${newDevice()}','allow_deletes':false,'operations':[operation]};
  await managedStageEdit(scopeJson:_nativeScope(),intentJson:jsonEncode(intent));
 }
 Future<Map<String,dynamic>> inspectOffline(String id)async=>jsonDecode(await managedOutboxIntent(scopeJson:_nativeScope(),operationId:id)) as Map<String,dynamic>;
 Future<void> discardOffline(String id)=>managedDiscardEdit(scopeJson:_nativeScope(),operationId:id);
 Future<void> _acceptReceipt(String nativeScope,Map<String,dynamic> receipt)async{
  Uint8List decode(String name,int max){
   final value=receipt[name];if(value is! String||value.length>((max+2)~/3)*4)throw StateError('RECEIPT_LIMIT');
   final raw=base64Decode(value);if(raw.length>max)throw StateError('RECEIPT_LIMIT');return raw;
  }
  await managedAcceptSignedReceipt(scopeJson:nativeScope,payload:decode('payload',65536),signature:decode('signature',64));
 }
 Future<void> sendOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  // The Rust store transitions to sending before handing out immutable bytes.
  // Any timeout or ambiguous failure is recorded as unknown, never retried.
  final raw=await managedBeginSend(scopeJson:nativeScope,operationId:id);
  try{
   final intent=jsonDecode(raw) as Map<String,dynamic>;
   if(intent['operation_id']!=id||epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   final receipt=await client.mobileCommit({'source_id':intent['source_id'],'operation_id':id,'base_content_revision':intent['base_content_revision'],'base_schema_revision':intent['base_schema_revision'],'operations':intent['operations'],'consent':true,'signed_receipt':true}).timeout(const Duration(seconds:30));
   if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
   await _acceptReceipt(nativeScope,receipt);
  }on ProtocolError catch(e){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:e.status==409||e.status==422||e.status==413);}catch(_){}
   rethrow;
  }catch(_){
   try{await managedMarkOutcome(scopeJson:nativeScope,operationId:id,conflict:false);}catch(_){}
   rethrow;
  }
 }
 Future<void> recoverOffline(String id)async{
  final nativeScope=_nativeScope(),epoch=_epoch,client=_catalog;
  if(!catalogReady||client==null)throw StateError('ONLINE_REQUIRED');
  final receipt=await client.mobileSignedReceipt(id).timeout(const Duration(seconds:30));
  if(epoch!=_epoch||!catalogReady)throw StateError('SCOPE_CHANGED');
  await _acceptReceipt(nativeScope,receipt);
 }
 /// Close local state first. Revocation is best effort and never retried
 /// with an uncertain token; return false if server revocation is unknown.
 Future<bool> cancel()async{
  ++_epoch;_pending=false;_busy=false;
  _catalog?.close();_catalog=null;
  final identity=_identity,credentials=_credentials,device=_device;
  _identity=null;_credentials=null;_device=null;_origin=null;_organization=null;_project=null;
  final remembered=_remember;_remember=false;
  var confirmed=true;
  if(remembered){try{await (await SharedPreferences.getInstance()).remove(_resumeKey);}catch(_){confirmed=false;}}
  try{await managedSyncLock();}catch(_){confirmed=false;}
  await links.cancel();
  if(credentials!=null&&device!=null){
   try{await vault.delete(credentials.scope,device);}catch(_){confirmed=false;}
   try{if(identity==null){confirmed=false;}else{await identity.revoke(credentials);}}catch(_){confirmed=false;}
  }
  identity?.close();
  return confirmed;
 }
}
