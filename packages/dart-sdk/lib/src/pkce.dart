/// Protocol primitives only. No invented server exchange or embedded login.
import 'dart:convert';
import 'dart:math';
import 'package:crypto/crypto.dart';

String _random(){final rng=Random.secure();return base64UrlEncode(List<int>.generate(32,(_)=>rng.nextInt(256))).replaceAll('=','');}
String s256(String verifier)=>base64UrlEncode(sha256.convert(ascii.encode(verifier)).bytes).replaceAll('=','');
bool _equal(String a,String b){if(a.length!=b.length)return false;var d=0;for(var i=0;i<a.length;i++){d|=a.codeUnitAt(i)^b.codeUnitAt(i);}return d==0;}

final class PkceAttempt {
  final Uri issuer,authorizeEndpoint,redirect;
  final String clientId,verifier,state,nonce;
  final Stopwatch _age=Stopwatch()..start();
  bool _used=false;
  PkceAttempt({required this.issuer,required this.authorizeEndpoint,required this.redirect,required this.clientId}):
      verifier=_random(),state=_random(),nonce=_random(){
    if(issuer.scheme!='https'||issuer.host.isEmpty||issuer.userInfo.isNotEmpty||issuer.hasQuery||issuer.hasFragment||
      authorizeEndpoint.scheme!='https'||authorizeEndpoint.origin!=issuer.origin||authorizeEndpoint.userInfo.isNotEmpty||
      authorizeEndpoint.hasFragment||authorizeEndpoint.hasQuery||
      redirect.scheme!='https'||redirect.host.isEmpty||redirect.userInfo.isNotEmpty||redirect.hasQuery||redirect.hasFragment||
      clientId.isEmpty){throw ArgumentError('Invalid reviewed OAuth configuration');}
  }
  Uri authorizationUri()=>authorizeEndpoint.replace(queryParameters:{
    'response_type':'code','client_id':clientId,'redirect_uri':redirect.toString(),
    'code_challenge':s256(verifier),'code_challenge_method':'S256','state':state,'nonce':nonce,'scope':'openid'
  });
  /// Exact redirect, unique parameters, issuer and state; consumed on any callback.
  String consume(Uri callback){
    if(_used)throw StateError('ATTEMPT_USED');_used=true;
    if(_age.elapsed>const Duration(minutes:5)||callback.scheme!=redirect.scheme||callback.authority!=redirect.authority||
      callback.path!=redirect.path||callback.hasFragment||callback.userInfo.isNotEmpty||
      callback.queryParametersAll.values.any((v)=>v.length!=1)||callback.queryParameters.containsKey('error')||
      !_equal(callback.queryParameters['state']??'',state)||callback.queryParameters['iss']!=issuer.toString()){
      throw StateError('INVALID_CALLBACK');
    }
    final code=callback.queryParameters['code'];
    if(code==null||code.isEmpty||code.length>4096)throw StateError('INVALID_CODE');
    return code;
  }
}
/// Refresh outcome unknown => reauthenticate; never replay an old refresh token.
final class RefreshGate<T>{
  Future<T>? _pending;
  bool _locked=false;
  Future<T> run(Future<T> Function() rotate){
    if(_locked)return Future.error(StateError('REAUTHENTICATE'));
    return _pending??=_execute(rotate);
  }
  Future<T> _execute(Future<T> Function() rotate)async{
    try{return await rotate();}catch(_){_locked=true;rethrow;}finally{_pending=null;}
  }
  void revoke(){_locked=true;}
}

/// Dedicated OpenVietGIS browser grant flow (distinct from provider OIDC).
/// A verified OS app-link host must deliver the exact callback to consume().
final class MobileGrantAttempt {
 final Uri origin;
 final String device,verifier=_random(),state=_random();
 final Stopwatch _age=Stopwatch()..start();
 bool _used=false;
 MobileGrantAttempt({required this.origin,required this.device}){
  if(origin.scheme!='https'||origin.host.isEmpty||origin.userInfo.isNotEmpty||origin.hasQuery||origin.hasFragment||origin.port!=443||origin.path.isNotEmpty&&origin.path!='/'||!RegExp(r'^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$').hasMatch(device)||device=='00000000-0000-0000-0000-000000000000')throw ArgumentError('INVALID_MOBILE_ATTEMPT');
 }
 Uri authorizationUri(){
  if(_used||_age.elapsed>const Duration(minutes:5))throw StateError('ATTEMPT_EXPIRED');
  return origin.replace(path:'/mobile/authorize',queryParameters:{'client_id':'openvietgis-mobile','code_challenge':s256(verifier),'code_challenge_method':'S256','state':state,'device_id':device});
 }
 void cancel(){_used=true;}
 String consume(Uri callback){
  if(_used)throw StateError('ATTEMPT_USED');
  _used=true;
  if(_age.elapsed>const Duration(minutes:5)||callback.origin!=origin.origin||callback.path!='/mobile/callback'||callback.userInfo.isNotEmpty||callback.hasQuery||!callback.hasFragment)throw StateError('INVALID_CALLBACK');
  final p=Uri(query:callback.fragment).queryParametersAll;
  if(p.length!=3||!['code','state','iss'].every((k)=>p[k]?.length==1)||!_equal(p['state']!.single,state)||p['iss']!.single!=origin.origin)throw StateError('INVALID_CALLBACK');
  final code=p['code']!.single;
  if(code.isEmpty||code.length>4096)throw StateError('INVALID_CODE');
  return code;
 }
}
