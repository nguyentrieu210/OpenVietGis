import 'dart:convert';
import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/cloud/tile_mesh.dart';
Uint8List fixture(){
 final doc=jsonEncode({'asset':{'version':'2.0'},'buffers':[{'byteLength':36}],'bufferViews':[{'buffer':0,'byteLength':36}],'accessors':[{'bufferView':0,'componentType':5126,'type':'VEC3','count':3}],'meshes':[{'primitives':[{'attributes':{'POSITION':0}}]}]});
 final json=Uint8List.fromList(utf8.encode(doc.padRight((doc.length+3)~/4*4)));
 final b=Uint8List(28+json.length+36),d=ByteData.sublistView(b);
 void u(int i,int v)=>d.setUint32(i,v,Endian.little);
 u(0,0x46546c67);u(4,2);u(8,b.length);u(12,json.length);u(16,0x4e4f534a);b.setRange(20,20+json.length,json);u(20+json.length,36);u(24+json.length,0x004e4942);
 final coords=[0.0,0.0,0.0,1.0,0.0,0.0,0.0,1.0,0.0];for(var i=0;i<coords.length;i++) {
   d.setFloat32(28+json.length+i*4,coords[i],Endian.little);
 }
 return b;
}
void main(){
 test('direct mesh only; rejects malformed GLB',(){
  final b=fixture();final mesh=TileMesh.parse(b);expect(mesh.vertices.length,3);expect(mesh.triangles,[0,1,2]);b[0]=0;expect(()=>TileMesh.parse(b),throwsStateError);
 });
 test('only relative GLB manifest content',(){
  expect(tileUris({'root':{'content':{'uri':'a.glb'},'children':[{'content':{'uri':'https://elsewhere/a.glb'}},{'content':{'uri':'../secret.glb'}},{'content':{'uri':'tiles/b.glb'}}]}}),['a.glb','tiles/b.glb']);
 });
}
