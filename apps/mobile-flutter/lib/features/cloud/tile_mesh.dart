import 'dart:convert';
import 'dart:typed_data';

/// Bounded GLB 2.0 mesh-space preview. Not a georeferenced globe renderer.
/// External buffers, compressed/sparse accessors and unsupported modes are denied.
final class TileMesh{
 final List<List<double>> vertices;
 final List<int> triangles;
 const TileMesh(this.vertices,this.triangles);
 static TileMesh parse(Uint8List bytes){
  Never deny()=>throw StateError('GLB_PROFILE_UNSUPPORTED');
  if(bytes.length<28||bytes.length>10*1024*1024)deny();
  final data=ByteData.sublistView(bytes);
  int u32(int i)=>data.getUint32(i,Endian.little);
  if(u32(0)!=0x46546c67||u32(4)!=2||u32(8)!=bytes.length)deny();
  final length=u32(12),end=20+length;
  if(length>512*1024||end+8>bytes.length||u32(16)!=0x4e4f534a||u32(end+4)!=0x004e4942||end+8+u32(end)!=bytes.length)deny();
  final doc=jsonDecode(utf8.decode(bytes.sublist(20,end)).trim());
  if(doc is! Map||doc['asset'] is! Map||doc['asset']['version']!='2.0'||doc['extensionsRequired'] is List&&(doc['extensionsRequired'] as List).isNotEmpty)deny();
  final buffers=doc['buffers'],views=doc['bufferViews'],accessors=doc['accessors'],meshes=doc['meshes'];
  if(buffers is! List||buffers.length!=1||buffers.single is! Map||buffers.single['uri']!=null||buffers.single['byteLength'] is! int||buffers.single['byteLength']<0||buffers.single['byteLength']>u32(end)||views is! List||accessors is! List||meshes is! List||meshes.isEmpty||meshes.length>100)deny();
  Map at(List list,dynamic i){if(i is! int||i<0||i>=list.length||list[i] is! Map)deny();return list[i] as Map;}
  ({int start,int count,int stride,int component}) accessor(dynamic id,String type,Set<int> components,int width,int max){
   final a=at(accessors,id),v=at(views,a['bufferView']);
   final c=a['componentType'],count=a['count'],off=a['byteOffset']??0,voff=v['byteOffset']??0,vlen=v['byteLength'];
   if(a['type']!=type||a['sparse']!=null||a['normalized']==true||c is! int||!components.contains(c)||count is! int||count<1||count>max||off is! int||voff is! int||vlen is! int||off<0||voff<0||vlen<0||v['buffer']!=0)deny();
   final componentSize=c==5121?1:c==5123?2:4,element=componentSize*width;
   final stride=v['byteStride']??element;
   if(stride is! int||stride<element||stride>252||stride%componentSize!=0||off%componentSize!=0||voff%componentSize!=0||voff+vlen>buffers.single['byteLength']||off+(count-1)*stride+element>vlen)deny();
   return (start:end+8+voff+off,count:count,stride:stride,component:c);
  }
  final first=at(meshes,0),primitives=first['primitives'];
  if(primitives is! List||primitives.isEmpty||primitives.first is! Map)deny();
  final primitive=primitives.first as Map;
  if((primitive['mode']??4)!=4||primitive['extensions']!=null||primitive['attributes'] is! Map)deny();
  final pos=accessor(primitive['attributes']['POSITION'],'VEC3',{5126},3,100000);
  final vertices=<List<double>>[];
  for(var i=0;i<pos.count;i++){
   final start=pos.start+i*pos.stride;
   final xyz=List.generate(3,(j)=>data.getFloat32(start+j*4,Endian.little));
   if(xyz.any((v)=>!v.isFinite||v.abs()>1e12))deny();
   vertices.add(xyz);
  }
  final indices=<int>[];
  if(primitive['indices']!=null){
   final index=accessor(primitive['indices'],'SCALAR',{5121,5123,5125},1,300000);
   for(var i=0;i<index.count;i++){
    final at=index.start+i*index.stride;
    final v=switch(index.component){5121=>data.getUint8(at),5123=>data.getUint16(at,Endian.little),_=>data.getUint32(at,Endian.little)};
    if(v>=vertices.length)deny();indices.add(v);
   }
  }else{indices.addAll(List.generate(vertices.length,(i)=>i));}
  if(indices.isEmpty||indices.length%3!=0)deny();
  final triangles=<int>[],step=((indices.length~/3+4999)~/5000)*3;
  for(var i=0;i<indices.length;i+=step){triangles.addAll(indices.sublist(i,i+3));}
  return TileMesh(List.unmodifiable(vertices),List.unmodifiable(triangles));
 }
}
/// Inspect only relative GLB resources in the signed-in project's manifest.
/// Never follow external URLs, nested remote tilesets, or implicit subtree URLs.
List<String> tileUris(Map<String,dynamic> manifest){
 final out=<String>{};var visited=0;
 void visit(dynamic node,int depth){
  if(node is! Map||depth>32||++visited>10000)throw StateError('TILESET_LIMIT');
  void content(dynamic v){
   if(v is! Map)return;final uri=v['uri']??v['url'];
   if(uri is String&&uri.length<=256&&uri.endsWith('.glb')&&uri.split('/').every((s)=>RegExp(r'^[A-Za-z0-9_.-]+$').hasMatch(s)&&s!='.'&&s!='..'))out.add(uri);
   if(out.length>1000)throw StateError('TILESET_LIMIT');
  }
  content(node['content']);final contents=node['contents'];if(contents is List){for(final v in contents) {
    content(v);
  }}
  final children=node['children'];if(children is List){for(final c in children) {
    visit(c,depth+1);
  }}
 }
 visit(manifest['root'],0);return out.toList();
}
