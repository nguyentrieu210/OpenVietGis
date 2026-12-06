import 'dart:convert';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:test/test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

const uid='12345678-1234-1234-1234-123456789abc';
const other='22345678-1234-1234-1234-123456789abc';
final origin=Uri.parse('https://gis.example.invalid');
String token(String prefix,String suffix)=>prefix+List.filled(43,suffix).join();
Map<String,dynamic> reply({String device=uid,String subject=uid,String issuer='https://gis.example.invalid',String suffix='a'})=>{'iss':issuer,'sub':subject,'session_id':uid,'device_id':device,'access_token':token('ovg_ma_',suffix),'refresh_token':token('ovg_mr_',suffix),'token_type':'Bearer','expires_in':600};
http.Response json(Map<String,dynamic> value,{int status=200})=>http.Response(jsonEncode(value),status,headers:{'content-type':'application/json'});
Future<MobileCredentials> exchange(NativeIdentityClient c)=>c.exchangeReviewedGrant(code:'reviewed-code',verifier:List.filled(43,'a').join(),device:uid,organization:uid,project:uid);
void main(){
 test('exchange, session check, rotate and revoke on same HTTPS origin',()async{
  final calls=<String>[];
  final c=NativeIdentityClient(origin,MockClient((r)async{
   calls.add(r.url.path);
   expect(r.url.origin,origin.origin);expect(r.followRedirects,false);expect(r.headers.containsKey('cookie'),false);
   if(r.url.path.endsWith('/exchange')){
    final b=jsonDecode(r.body) as Map;
    expect(b['redirect_uri'],'${origin.origin}/mobile/callback');expect(r.headers.containsKey('authorization'),false);
    return json(reply());
   }
   if(r.url.path.endsWith('/session')){expect(r.headers['authorization'],'Bearer '+token('ovg_ma_','a'));return json(reply());}
   if(r.url.path.endsWith('/refresh')){expect((jsonDecode(r.body) as Map)['refresh_token'],token('ovg_mr_','a'));return json(reply(suffix:'b'));}
   expect(r.url.path.endsWith('/revoke'),true);expect(r.headers.containsKey('authorization'),false);
   expect(jsonDecode(r.body),{'client_id':'openvietgis-mobile','refresh_token':token('ovg_mr_','b')});return json({'revoked':true});
  }));
  final a=await exchange(c);await c.verifySession(a,device:uid);
  final b=await c.rotate(a,device:uid);expect(b.scope.same(a.scope),true);expect(b.refresh,isNot(a.refresh));
  await c.revoke(b);await expectLater(exchange(c),throwsStateError);expect(calls.length,4);
 });
 test('revoke after access expiry uses the refresh token, never the expired bearer',()async{
  final c=NativeIdentityClient(origin,MockClient((r)async{
   if(r.url.path.endsWith('/exchange'))return json({...reply(),'expires_in':1});
   expect(r.url.path.endsWith('/revoke'),true);expect(r.headers.containsKey('authorization'),false);
   expect(jsonDecode(r.body),{'client_id':'openvietgis-mobile','refresh_token':token('ovg_mr_','a')});
   return json({'revoked':true});
  }));
  final a=await exchange(c);expect(a.expiring,true);await c.revoke(a);
 });
 test('wrong device or issuer fails closed',()async{
  for(final bad in [reply(device:other),reply(issuer:'https://other.example.invalid')]){
   var calls=0;final c=NativeIdentityClient(origin,MockClient((_)async{calls++;return json(bad);}));
   await expectLater(exchange(c),throwsStateError);await expectLater(exchange(c),throwsStateError);expect(calls,1);
  }
 });
 test('rotation changing user or reusing tokens fails closed without retry',()async{
  for(final bad in [reply(subject:other,suffix:'b'),reply()]){
   var calls=0;final c=NativeIdentityClient(origin,MockClient((_)async=>json(calls++==0?reply():bad)));
   final a=await exchange(c);await expectLater(c.rotate(a,device:uid),throwsStateError);
   await expectLater(c.rotate(a,device:uid),throwsStateError);expect(calls,2);
  }
 });
 test('redirect not followed and malformed token rejected',()async{
  final c=NativeIdentityClient(origin,MockClient((_)async=>http.Response('',302,headers:{'location':'https://other.example.invalid'})));
  await expectLater(exchange(c),throwsStateError);
  final d=NativeIdentityClient(origin,MockClient((_)async=>json({...reply(),'access_token':'service-secret'})));
  await expectLater(exchange(d),throwsStateError);
 });
 test('restore rotates exactly once and verifies the original identity',()async{
  final scope=Scope(origin:origin.origin,issuer:origin.origin,subject:uid,organization:uid,project:uid,session:uid);
  final calls=<String>[];
  final c=NativeIdentityClient(origin,MockClient((r)async{
   calls.add(r.url.path);
   if(r.url.path.endsWith('/refresh')){
    expect((jsonDecode(r.body) as Map)['refresh_token'],token('ovg_mr_','a'));
    expect(r.headers.containsKey('authorization'),false);
    return json(reply(suffix:'b'));
   }
   expect(r.url.path.endsWith('/session'),true);
   expect(r.headers['authorization'],'Bearer '+token('ovg_ma_','b'));
   return json(reply(suffix:'b'));
  }));
  final restored=await c.restoreReviewedSession(scope,token('ovg_mr_','a'),device:uid);
  expect(restored.scope.same(scope),true);
  expect(restored.refresh,token('ovg_mr_','b'));
  expect(calls,['/api/v1/mobile/auth/refresh','/api/v1/mobile/auth/session']);
 });
 test('restore rejects changed session, device or reused refresh token',()async{
  final scope=Scope(origin:origin.origin,issuer:origin.origin,subject:uid,organization:uid,project:uid,session:uid);
  for(final bad in [reply(device:other,suffix:'b'),{...reply(suffix:'b'),'session_id':other},reply()]){
   var calls=0;final c=NativeIdentityClient(origin,MockClient((_)async{calls++;return json(bad);}));
   await expectLater(c.restoreReviewedSession(scope,token('ovg_mr_','a'),device:uid),throwsStateError);
   await expectLater(c.restoreReviewedSession(scope,token('ovg_mr_','a'),device:uid),throwsStateError);
   expect(calls,1);
  }
 });
}
