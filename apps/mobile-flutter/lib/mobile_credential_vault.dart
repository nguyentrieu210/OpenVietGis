import 'package:flutter/services.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

/// Candidate host-only vault. Never stores access tokens, PKCE verifiers,
/// browser cookies, or plaintext credentials in Flutter preferences.
final class MobileCredentialVault {
 final MethodChannel _channel;
 MobileCredentialVault({MethodChannel? channel}):_channel=channel??const MethodChannel('org.openvietgis/mobile_identity_vault');
 final Set<String> _pending={};
 Future<T> _guard<T>(Scope scope,String device,Future<T> Function(String) action)async{
  final key=mobileVaultScope(scope,device);
  if(!_pending.add(key))throw StateError('VAULT_BUSY');
  try{return await action(key);}finally{_pending.remove(key);}
 }
 Future<void> save(MobileCredentials credentials,String device)=>_guard(credentials.scope,device,(key)async{
  await _channel.invokeMethod<void>('save',{'scope':key,'refresh':credentials.refresh});
 });
 /// Native destructive read. A caller must rotate once and persist only the
 /// replacement token; if the outcome is uncertain, require new sign-in.
 Future<String?> take(Scope scope,String device)=>_guard(scope,device,(key)async{
  final value=await _channel.invokeMethod<String>('take',{'scope':key});
  if(value!=null&&!RegExp(r'^ovg_mr_[A-Za-z0-9_-]{43}$').hasMatch(value))throw StateError('INVALID_VAULT_VALUE');
  return value;
 });
 Future<void> delete(Scope scope,String device)=>_guard(scope,device,(key)async{
  await _channel.invokeMethod<void>('delete',{'scope':key});
 });
}
