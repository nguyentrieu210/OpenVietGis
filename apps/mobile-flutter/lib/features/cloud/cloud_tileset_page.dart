import 'dart:convert';
import 'dart:math' as math;
import 'package:crypto/crypto.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_signin.dart';
import 'package:openvietgis_mobile/features/cloud/tile_mesh.dart';

class CloudTilesetPage extends StatefulWidget{
 final MobileSignIn identity;
 const CloudTilesetPage({super.key,required this.identity});
 @override State<CloudTilesetPage> createState()=>_CloudTilesetPageState();
}
class _CloudTilesetPageState extends State<CloudTilesetPage> with WidgetsBindingObserver{
 List<Map<String,dynamic>> _sets=[];List<String> _tiles=[];
 String? _set,_tile,_error;TileMesh? _mesh;
 bool _busy=false,_foreground=true;int _epoch=0;
 double _yaw=0.8,_pitch=0.6,_zoom=1;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);_load();}
 @override void dispose(){_epoch++;WidgetsBinding.instance.removeObserver(this);super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){_foreground=state==AppLifecycleState.resumed;if(!_foreground){_epoch++;if(mounted)setState((){_sets=[];_tiles=[];_set=null;_tile=null;_mesh=null;_busy=false;});}}
 bool _valid(int e)=>mounted&&_foreground&&e==_epoch&&widget.identity.catalogReady;
 Future<void> _load()async{
  if(_busy||!_foreground)return;
  final epoch=++_epoch,scope=widget.identity.identityScope;
  if(scope==null)return;
  setState((){_busy=true;_error=null;_mesh=null;_sets=[];_tiles=[];_set=null;_tile=null;});
  try{
   final v=await widget.identity.readTilesets();
   if(!_valid(epoch))return;
   if(v['organization_id']!=scope.organization||v['project_id']!=scope.project||v['items'] is! List||(v['items'] as List).length>500)throw StateError('TILESET_SCOPE');
   final rows=(v['items'] as List).map((x)=>Map<String,dynamic>.from(x as Map)).toList();
   if(rows.any((r)=>r['id'] is! String||!Scope.isUuid(r['id'] as String)||r['name'] is! String)||rows.map((r)=>r['id']).toSet().length!=rows.length)throw StateError('TILESET_ROWS');
   setState(()=>_sets=rows);
  }catch(_){if(_valid(epoch))setState(()=>_error='Không đọc được danh mục 3D.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _open(String id)async{
  if(_busy||!_foreground)return;
  final epoch=++_epoch,scope=widget.identity.identityScope;if(scope==null)return;
  setState((){_busy=true;_set=id;_tile=null;_mesh=null;_tiles=[];_error=null;});
  try{
   final v=await widget.identity.readTilesetManifest(id);
   if(!_valid(epoch))return;
   if(v['tileset_id']!=id||v['organization_id']!=scope.organization||v['project_id']!=scope.project)throw StateError('TILESET_SCOPE');
   final tiles=tileUris(v['manifest'] as Map<String,dynamic>);
   setState((){_tiles=tiles;if(tiles.isEmpty)_error='Không có tile GLB trực tiếp thuộc profile xem trước.';});
  }catch(_){if(_valid(epoch))setState(()=>_error='Không đọc được manifest 3D.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _preview(String uri)async{
  final id=_set;if(id==null||_busy||!_foreground||!_tiles.contains(uri))return;
  final epoch=++_epoch;setState((){_busy=true;_mesh=null;_tile=uri;_error=null;});
  try{
   final v=await widget.identity.readTile(id,uri);
   if(!_valid(epoch))return;
   if(v['tileset_id']!=id||v['uri']!=uri||v['glb'] is! String||(v['glb'] as String).length>13981016)throw StateError('TILE_SCOPE');
   final b=base64Decode(v['glb'] as String);
   if(sha256.convert(b).toString()!=v['sha256'])throw StateError('TILE_DIGEST');
   final mesh=TileMesh.parse(b);
   if(_valid(epoch))setState(()=>_mesh=mesh);
  }catch(_){if(_valid(epoch))setState(()=>_error='GLB không hợp lệ hoặc không thuộc profile mesh preview.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('Cloud 3D Tiles'),actions:[IconButton(onPressed:_busy?null:_load,icon:const Icon(Icons.refresh))]),body:Column(children:[
  const Padding(padding:EdgeInsets.all(8),child:Text('Xem trước wireframe primitive GLB đầu tiên trong tọa độ mesh gốc. Chưa áp dụng transform tileset, vật liệu hoặc globe Cesium.')),
  DropdownButton<String>(isExpanded:true,value:_set,hint:const Text('Chọn tileset'),items:[for(final r in _sets)DropdownMenuItem(value:r['id'] as String,child:Text(r['name'] as String,overflow:TextOverflow.ellipsis))],onChanged:_busy?null:(v){if(v!=null)_open(v);}),
  DropdownButton<String>(isExpanded:true,value:_tile,hint:const Text('Chọn tile GLB'),items:[for(final uri in _tiles)DropdownMenuItem(value:uri,child:Text(uri,overflow:TextOverflow.ellipsis))],onChanged:_busy?null:(v){if(v!=null)_preview(v);}),
  if(_busy)const LinearProgressIndicator(),if(_error!=null)Text(_error!),
  if(_mesh!=null)...[
   Expanded(child:CustomPaint(size:Size.infinite,painter:_MeshPainter(_mesh!,_yaw,_pitch,_zoom))),
   Text('${_mesh!.vertices.length} vertex · ${_mesh!.triangles.length~/3} tam giác hiển thị'),
   Row(children:[const Text('Xoay'),Expanded(child:Slider(min:-math.pi,max:math.pi,value:_yaw,onChanged:(v)=>setState(()=>_yaw=v)))]),
   Row(children:[const Text('Nghiêng'),Expanded(child:Slider(min:-math.pi/2,max:math.pi/2,value:_pitch,onChanged:(v)=>setState(()=>_pitch=v)))]),
   Row(children:[const Text('Zoom'),Expanded(child:Slider(min:0.25,max:8,value:_zoom,onChanged:(v)=>setState(()=>_zoom=v)))]),
  ]else const Expanded(child:Center(child:Text('Chọn tile để xem.'))),
 ]));
}
class _MeshPainter extends CustomPainter{
 final TileMesh mesh;final double yaw,pitch,zoom;
 _MeshPainter(this.mesh,this.yaw,this.pitch,this.zoom);
 @override void paint(Canvas canvas,Size size){
  canvas.drawRect(Offset.zero&size,Paint()..color=const Color(0xff17252a));
  final min=List<double>.of(mesh.vertices.first),max=List<double>.of(min);
  for(final v in mesh.vertices){for(var i=0;i<3;i++){min[i]=math.min(min[i],v[i]);max[i]=math.max(max[i],v[i]);}}
  final center=List.generate(3,(i)=>(min[i]+max[i])/2),scale=math.min(size.width,size.height)*0.8/math.max(List.generate(3,(i)=>max[i]-min[i]).reduce(math.max),1e-9)*zoom;
  final c=math.cos(yaw),s=math.sin(yaw),cp=math.cos(pitch),sp=math.sin(pitch);
  Offset point(int i){final v=mesh.vertices[i],x=v[0]-center[0],y=v[1]-center[1],z=v[2]-center[2];final rx=x*c-y*s,ry=x*s+y*c;return Offset(size.width/2+rx*scale,size.height/2-(ry*cp-z*sp)*scale);}
  final path=Path();
  for(var i=0;i<mesh.triangles.length;i+=3){final a=point(mesh.triangles[i]),b=point(mesh.triangles[i+1]),c=point(mesh.triangles[i+2]);path.moveTo(a.dx,a.dy);path.lineTo(b.dx,b.dy);path.lineTo(c.dx,c.dy);path.close();}
  canvas.drawPath(path,Paint()..color=const Color(0xff80cbc4)..strokeWidth=0.6..style=PaintingStyle.stroke);
 }
 @override bool shouldRepaint(covariant _MeshPainter old)=>old.mesh!=mesh||old.yaw!=yaw||old.pitch!=pitch||old.zoom!=zoom;
}
