import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_feature_map.dart';

Map<String,dynamic> row(String id,String type,Object coordinates)=>{'feature_id':id,'geometry':{'type':type,'coordinates':coordinates},'attributes':{'private':'must not reach map renderer'}};
void main(){
 test('map renderer receives geometry and opaque ID only, preserving polygon holes',(){
  final ring=[[106,11],[107,11],[107,12],[106,11]];
  final hole=[[106.2,11.1],[106.3,11.1],[106.3,11.2],[106.2,11.1]];
  final collection=cloudMapCollection([row('f1','Polygon',[ring,hole]),row('f2','Point',[105,10])]);
  final features=collection['features'] as List;
  expect(features.length,2);
  expect(features.first['properties'],{'fid':'f1'});
  expect(features.first['geometry']['coordinates'],[ring,hole]);
  expect(collection.toString(),isNot(contains('private')));
  final bounds=cloudMapBounds(collection)!;
  expect(bounds.west,105);expect(bounds.south,10);expect(bounds.east,107);expect(bounds.north,12);
 });
 test('rejects malformed, unsupported and duplicate features',(){
  for(final invalid in [
    row('f','Point',[106,86]),row('f','Point',[181,11]),
    row('f','LineString',[[106,11]]),
    row('f','LineString',[[179,11],[-179,11]]),
    row('f','Polygon',[[[106,11],[107,11],[107,12],[106,12]]]),
    row('f','MultiPolygon',[]),
  ]){expect(()=>cloudMapCollection([invalid]),throwsStateError);}
  expect(()=>cloudMapCollection([row('f','Point',[106,11]),row('f','Point',[107,11])]),throwsStateError);
  expect(()=>cloudMapCollection(List.generate(201,(i)=>row('f$i','Point',[106,11]))),throwsStateError);
  expect(cloudMapBounds(cloudMapCollection([])),isNull);
 });
}
