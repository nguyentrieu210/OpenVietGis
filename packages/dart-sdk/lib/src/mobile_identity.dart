import 'dart:async';
import 'dart:convert';
import 'package:http/http.dart' as http;
import 'scope.dart';
import 'mobile_transport.dart';

/// `IdentityProviderSummary` of auth-session-api.yaml, for any configured OIDC
/// provider. Display only: it never selects an endpoint or grants authority.
final class IdentityProvider {
 final String id,displayName;
 final bool existingAccountsOnly;
 const IdentityProvider._(this.id,this.displayName,this.existingAccountsOnly);
 static IdentityProvider _parse(Object? row){
  if(row is! Map)throw StateError('IDENTITY_RESPONSE');
  final id=row['id'],name=row['display_name'],linked=row['existing_accounts_only']??false;
  if(id is! String||id.isEmpty||name is! String||linked is! bool)throw StateError('IDENTITY_RESPONSE');
  return IdentityProvider._(id,name,linked);
 }
}

/// Candidate native identity exchange. Only a reviewed browser callback may
/// supply a grant; this client never opens a browser or reads cookies.
final class NativeIdentityClient {
 final Uri origin;
 final http.Client _client;
 bool _closed=false;
 NativeIdentityClient(this.origin,this._client){
  if(origin.scheme!='https'||origin.host.isEmpty||origin.userInfo.isNotEmpty||origin.hasQuery||origin.hasFragment||origin.port!=443||origin.path.isNotEmpty&&origin.path!='/')throw ArgumentError('INVALID_ORIGIN');
 }
 void close(){_closed=true;_client.close();}
 /// Public provider list. Sends no credential.
 Future<List<IdentityProvider>> providers()async{
  final value=await _send('GET','auth/providers');
  if(value is! List)throw StateError('IDENTITY_RESPONSE');
  return value.map(IdentityProvider._parse).toList(growable:false);
 }
 Future<Map<String,dynamic>> _request(String operation,{Map<String,dynamic>? payload,String? access})async{
  final value=await _send(payload!=null||operation=='revoke'?'POST':'GET','mobile/auth/$operation',payload:payload,access:access);
  if(value is! Map<String,dynamic>)throw StateError('IDENTITY_RESPONSE');
  return value;
 }
 Future<Object?> _send(String method,String path,{Map<String,dynamic>? payload,String? access})async{
  if(_closed)throw StateError('IDENTITY_CLOSED');
  final req=http.Request(method,origin.replace(path:'/api/v1/$path'))
   ..followRedirects=false..maxRedirects=0..headers['accept']='application/json';
  if(payload!=null){req.headers['content-type']='application/json';req.body=jsonEncode(payload);}
  if(access!=null)req.headers['authorization']='Bearer $access';
  final res=await _client.send(req).timeout(const Duration(seconds:15));
  if(_closed||res.statusCode!=200||!(res.headers['content-type']??'').toLowerCase().startsWith('application/json')){
   await res.stream.listen((_){}).cancel();
   throw StateError('IDENTITY_REJECTED');
  }
  final bytes=<int>[];
  await for(final part in res.stream.timeout(const Duration(seconds:15))){
   if(_closed||bytes.length+part.length>8192)throw StateError('IDENTITY_LIMIT');
   bytes.addAll(part);
  }
  if(_closed)throw StateError('IDENTITY_CLOSED');
  return jsonDecode(utf8.decode(bytes));
 }
 MobileCredentials _credentials(Map<String,dynamic> data,{required String device,required String organization,required String project,Scope? expected}){
  final sub=data['sub'],session=data['session_id'],access=data['access_token'],refresh=data['refresh_token'],expires=data['expires_in'];
  if(data['iss']!=origin.origin||data['device_id']!=device||data['token_type']!='Bearer'||sub is! String||session is! String||access is! String||refresh is! String||expires is! int||expires<=0||expires>600)throw StateError('IDENTITY_RESPONSE');
  final scope=Scope(origin:origin.origin,issuer:origin.origin,subject:sub,organization:organization,project:project,session:session);
  if(expected!=null&&!scope.same(expected))throw StateError('IDENTITY_SCOPE_CHANGED');
  return MobileCredentials(scope:scope,access:access,refresh:refresh,lifetime:Duration(seconds:expires));
 }
 /// Organization/project come from trusted host selection; the server still
 /// evaluates actual membership on every scoped request.
 Future<MobileCredentials> exchangeReviewedGrant({required String code,required String verifier,required String device,required String organization,required String project})async{
  if(code.isEmpty||code.length>4096||!RegExp(r'^[A-Za-z0-9_-]{43}$').hasMatch(verifier)||![device,organization,project].every(Scope.isUuid))throw ArgumentError('INVALID_GRANT');
  try{
   final data=await _request('exchange',payload:{'client_id':'openvietgis-mobile','code':code,'code_verifier':verifier,'redirect_uri':'${origin.origin}/mobile/callback'});
   return _credentials(data,device:device,organization:organization,project:project);
  }catch(_){close();throw StateError('REAUTHENTICATE');}
 }
 /// Recover an existing session using a one-time vault token. Never infer
 /// project access from the response, or accept a different identity/device.
 Future<MobileCredentials> restoreReviewedSession(Scope expected,String refresh,{required String device})async{
  if(expected.origin.origin!=origin.origin||expected.issuer!=origin.origin||!Scope.isUuid(device)||!RegExp(r'^ovg_mr_[A-Za-z0-9_-]{43}$').hasMatch(refresh))throw ArgumentError('INVALID_RESTORE_SCOPE');
  try{
   final data=await _request('refresh',payload:{'client_id':'openvietgis-mobile','refresh_token':refresh});
   final next=_credentials(data,device:device,organization:expected.organization,project:expected.project,expected:expected);
   if(next.refresh==refresh)throw StateError('INVALID_ROTATION');
   await verifySession(next,device:device);
   return next;
  }catch(_){close();throw StateError('REAUTHENTICATE');}
 }
 Future<MobileCredentials> rotate(MobileCredentials old,{required String device})async{
  if(old.scope.origin.origin!=origin.origin||old.scope.issuer!=origin.origin||!Scope.isUuid(device))throw ArgumentError('INVALID_SCOPE');
  try{
   final data=await _request('refresh',payload:{'client_id':'openvietgis-mobile','refresh_token':old.refresh});
   final next=_credentials(data,device:device,organization:old.scope.organization,project:old.scope.project,expected:old.scope);
   if(next.access==old.access||next.refresh==old.refresh)throw StateError('INVALID_ROTATION');
   return next;
  }catch(_){close();throw StateError('REAUTHENTICATE');}
 }
 Future<void> verifySession(MobileCredentials credentials,{required String device})async{
  if(credentials.scope.origin.origin!=origin.origin||credentials.scope.issuer!=origin.origin||!Scope.isUuid(device))throw ArgumentError('INVALID_SCOPE');
  try{
   final data=await _request('session',access:credentials.access);
   if(data['iss']!=origin.origin||data['device_id']!=device||data['sub']!=credentials.scope.subject||data['session_id']!=credentials.scope.session)throw StateError('IDENTITY_SCOPE_CHANGED');
  }catch(_){close();throw StateError('REAUTHENTICATE');}
 }
 Future<void> revoke(MobileCredentials credentials)async{
  if(credentials.scope.origin.origin!=origin.origin||credentials.scope.issuer!=origin.origin)throw ArgumentError('INVALID_SCOPE');
  // The refresh token alone ends the session, also after the access token expired or a stolen copy of the
  // refresh token rotated it away (that bearer would answer 401 and leave the thief's session alive).
  try{final data=await _request('revoke',payload:{'client_id':'openvietgis-mobile','refresh_token':credentials.refresh});if(data['revoked']!=true)throw StateError('REVOCATION_UNCONFIRMED');}
  finally{close();}
 }
}
