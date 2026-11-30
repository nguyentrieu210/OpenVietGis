import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_project_catalog.dart';

const a='12345678-1234-1234-1234-123456789abc';
const b='22345678-1234-1234-1234-123456789abc';
final scope=Scope(origin:'https://gis.example.invalid',issuer:'https://gis.example.invalid',subject:a,organization:a,project:b,session:a);
Map<String,dynamic> layer(String id)=>{'id':id,'organization_id':a,'project_id':b,'name':'Survey','lifecycle':'active','layer_revision':1,'source':{'geometry_family':'point','stored_crs':4326}};
Map<String,dynamic> page(List<Object> rows,{String? next})=>{'organization_id':a,'project_id':b,'items':rows,'next_after_id':next};
void main(){
 test('layer metadata is scoped, sorted and cursor-bound',(){
  final p=MobileCatalogPage.parse(page([layer(a),layer(b)],next:b),scope,plugins:false);
  expect(p.rows.length,2);expect(p.next,b);
  expect(()=>MobileCatalogPage.parse(page([layer(b),layer(a)]),scope,plugins:false),throwsStateError);
  expect(()=>MobileCatalogPage.parse(page([layer(a)],next:b),scope,plugins:false),throwsStateError);
  expect(()=>MobileCatalogPage.parse(page([layer(a)]),scope,plugins:false,after:a),throwsStateError);
  expect(()=>MobileCatalogPage.parse({...page([layer(a)]),'project_id':a},scope,plugins:false),throwsStateError);
 });
 test('plugins cannot claim runtime availability',(){
  final row={'id':a,'extension_key':'test','manifest_version':'1.0.0','status':'active','revision':1,'mobile_runtime_available':false};
  final response={...page([row]),'profile':'mobile_read_only'};
  expect(MobileCatalogPage.parse(response,scope,plugins:true).rows.single['name'],'test');
  expect(()=>MobileCatalogPage.parse({...response,'items':[{...row,'mobile_runtime_available':true}]},scope,plugins:true),throwsStateError);
 });
}
