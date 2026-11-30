import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/map/layer_tree_state.dart';

void main(){
 test('show group is atomic and respects visibility cap',(){
  final visible={'a','b'};
  expect(showLayerGroup(visible,['b','c'],limit:3),{'a','b','c'});
  expect(showLayerGroup(visible,['c','d'],limit:3),isNull);
  expect(visible,{'a','b'});
 });
 test('hide group retains active layer',(){
  expect(hideLayerGroup({'a','b','c'},['a','b'],'a'),{'a','c'});
 });
 test('reorder uses the final index from onReorderItem and preserves membership',(){
  final order=['a','b','c','d'];
  reorderLayer(order,0,3);
  expect(order,['b','c','d','a']);
  reorderLayer(order,3,1);
  expect(order,['b','a','c','d']);
  expect(()=>reorderLayer(order,-1,2),throwsRangeError);
 });
}
