import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/cloud/conflict_review.dart';
void main(){
 test('retains remote-only edits and requires explicit decisions',(){
  final base={'a':1,'b':2,'c':3},local={'a':4,'b':2,'c':5},remote={'a':6,'b':7,'c':3};
  final fields=changedFields(base,local,remote);
  expect(fields.map((f)=>f.key),['a','c']);expect(fields.first.concurrent,true);expect(fields.last.concurrent,false);
  expect(()=>reviewedProperties(remote,fields,{'a':true}),throwsStateError);
  expect(reviewedProperties(remote,fields,{'a':false,'c':true}),{'a':6,'b':7,'c':5});
 });
 test('rejects changed schema and compares nested geometry structurally',(){
  expect(()=>changedFields({'a':1},{'a':2},{'b':1}),throwsStateError);
  expect(sameJson({'type':'Point','coordinates':[1,2]},{'coordinates':[1,2],'type':'Point'}),true);
 });
}
