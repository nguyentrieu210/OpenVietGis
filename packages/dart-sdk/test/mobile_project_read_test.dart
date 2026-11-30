import 'dart:convert';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:test/test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

const id='12345678-1234-1234-1234-123456789abc';
const other='22345678-1234-1234-1234-123456789abc';
void main(){
 test('dedicated native read routes enforce tenant, project and GET',()async{
  final s=Scope(origin:'https://gis.example.invalid',issuer:'https://gis.example.invalid',subject:id,organization:id,project:other,session:id);
  final c=MobileCredentials(scope:s,access:'ovg_ma_${List.filled(43,'a').join()}',refresh:'ovg_mr_${List.filled(43,'b').join()}',lifetime:const Duration(minutes:10));
  final sent=<Uri>[];
  final t=ScopedMobileTransport(scope:s,credentials:c,rotate:(_)async=>throw StateError('unexpected'),client:MockClient((request)async{
   expect(request.method,'GET');expect(request.headers['authorization'],'Bearer ${c.access}');
   sent.add(request.url);
   return http.Response(jsonEncode({'items':[]}),200,headers:{'content-type':'application/json'});
  }));
  final client=ManagedClient(s,t);
  await client.mobileProjectLayers(afterId:id,limit:25);
  await client.mobileProjectPlugins();
  final base='/api/v1/mobile/organizations/$id/projects/$other';
  expect(sent[0].path,'$base/layers');
  expect(sent[0].queryParameters,{'limit':'25','after_id':id});
  expect(sent[1].path,'$base/plugins');
  await expectLater(t.send(http.Request('POST',s.origin.replace(path:'$base/plugins'))),throwsStateError);
  await expectLater(t.send(http.Request('GET',s.origin.replace(path:'/api/v1/mobile/organizations/$other/projects/$other/layers'))),throwsStateError);
  await expectLater(t.send(http.Request('GET',s.origin.replace(path:'/api/v1/mobile/organizations/$id/projects/$id/layers'))),throwsStateError);
  expect(sent.length,2);client.close();
 });
}
