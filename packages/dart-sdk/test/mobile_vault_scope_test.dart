import 'package:test/test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

const id='12345678-1234-1234-1234-123456789abc';
const other='22345678-1234-1234-1234-123456789abc';
Scope make({String origin='https://gis.example.invalid',String issuer='issuer',String subject=id,String organization=id,String project=id,String session=id})=>Scope(origin:origin,issuer:issuer,subject:subject,organization:organization,project:project,session:session);
void main(){
 test('vault key is stable, opaque and scoped to every authority component',(){
  final key=mobileVaultScope(make(),id);
  expect(key, matches(RegExp(r'^[a-f0-9]{64}$')));
  expect(mobileVaultScope(make(),id),key);
  for(final scope in [make(origin:'https://other.example.invalid'),make(issuer:'different'),make(subject:other),make(organization:other),make(project:other),make(session:other)]){
   expect(mobileVaultScope(scope,id),isNot(key));
  }
  expect(mobileVaultScope(make(),other),isNot(key));
  expect(()=>mobileVaultScope(make(),'invalid'),throwsArgumentError);
 });
}
