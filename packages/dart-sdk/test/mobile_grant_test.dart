import 'package:test/test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

const device='12345678-1234-1234-1234-123456789abc';
final origin=Uri.parse('https://gis.example.invalid');
MobileGrantAttempt attempt()=>MobileGrantAttempt(origin:origin,device:device);
Uri callback(MobileGrantAttempt a,{String? state,String? issuer,String code='one-time-code'})=>Uri.parse('${origin.origin}/mobile/callback#'+Uri(queryParameters:{'code':code,'state':state??a.state,'iss':issuer??origin.origin}).query);
void main(){
 test('native authorization uses PKCE, never exposes verifier',(){
  final a=attempt(),url=a.authorizationUri();
  expect(url.path,'/mobile/authorize');
  expect(url.queryParameters['code_challenge'],s256(a.verifier));
  expect(url.queryParameters['device_id'],device);
  expect(url.toString().contains(a.verifier),false);
  expect(a.consume(callback(a)),'one-time-code');
  expect(()=>a.consume(callback(a)),throwsStateError);
 });
 test('wrong state, issuer, host or path consumes attempt and fails closed',(){
  for(final transform in <Uri Function(MobileGrantAttempt)>[
   (a)=>callback(a,state:'wrong'),(a)=>callback(a,issuer:'https://other.invalid'),
   (a)=>callback(a).replace(host:'other.invalid'),(a)=>callback(a).replace(path:'/other'),
   (a)=>callback(a).replace(query:'extra=1'),
   (a)=>callback(a).replace(fragment:'${callback(a).fragment}&state=duplicate'),
  ]){
   final a=attempt();
   expect(()=>a.consume(transform(a)),throwsStateError);
   expect(()=>a.consume(callback(a)),throwsStateError);
  }
 });
 test('cancelled attempt cannot be resumed',(){final a=attempt();a.cancel();expect(a.authorizationUri,throwsStateError);expect(()=>a.consume(callback(a)),throwsStateError);});
}
