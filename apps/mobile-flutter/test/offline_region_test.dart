import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/map/offline_region.dart';
void main(){
 test('small region produces bounded unique XYZ cells',(){
  final c=regionTiles(106,11,106.001,11.001,10,12);
  expect(c.isNotEmpty,true);expect(c.toSet().length,c.length);
  expect(()=>regionTiles(-180,-80,180,80,10,20),throwsStateError);
  expect(()=>regionTiles(179,0,-179,1,1,2),throwsArgumentError);
 });
 test('reject OSM public tiles, missing placeholders and credentials',(){
  expect(()=>RegionSource('https://tile.openstreetmap.org/{z}/{x}/{y}.png','png','OSM'),throwsArgumentError);
  expect(()=>RegionSource('https://example.invalid/{z}/{x}/{y}.png?key=secret','png','Test'),throwsArgumentError);
  expect(()=>RegionSource('https://example.invalid/{z}/{x}.png','png','Test'),throwsArgumentError);
  expect(RegionSource('https://example.invalid/{z}/{x}/{y}.png','png','Test').uri((z:1,x:0,y:1)).path,'/1/0/1.png');
 });
}
