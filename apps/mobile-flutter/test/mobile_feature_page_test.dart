import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_project_catalog.dart';

const id='12345678-1234-1234-1234-123456789abc';
const other='22345678-1234-1234-1234-123456789abc';
final scope=Scope(origin:'https://gis.example.invalid',issuer:'https://gis.example.invalid',subject:id,organization:id,project:other,session:id);
final layer=<String,dynamic>{'id':id,'source_id':other,'ready':true,'content_revision':List.filled(64,'a').join(),'schema_revision':List.filled(64,'b').join()};
Map<String,dynamic> response({String project=other,String? content,num lon=106,String? cursor='f1'})=>{'context':{'organization_id':id,'project_id':project,'layer_id':id,'source_id':other,'content_revision':content??layer['content_revision'],'schema_revision':layer['schema_revision'],'geometry_included':true,'response_crs':{'code':4326}},'items':[{'feature_id':'f1','attributes':{'name':'Survey'},'geometry':{'type':'Point','coordinates':[lon,11],'coordinate_reference':{'code':4326}}}],'next_after_feature_id':cursor};
void main(){
 test('accepts scoped pinned WGS84 page and removes transport-only geometry metadata',(){
  final page=MobileFeaturePage.parse(response(),scope,layer);
  expect(page.next,'f1');expect(page.rows.single['geometry'],{'type':'Point','coordinates':[106,11]});
 });
 test('rejects cross-project, stale revisions, invalid coordinates and cursor replay',(){
  for(final bad in [response(project:id),response(content:List.filled(64,'c').join()),response(lon:181),response(cursor:'other')]){
   expect(()=>MobileFeaturePage.parse(bad,scope,layer),throwsStateError);
  }
  expect(()=>MobileFeaturePage.parse(response(),scope,layer,after:'f1'),throwsStateError);
 });
}
