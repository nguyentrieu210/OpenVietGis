import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';
import 'package:material_ui/material_ui.dart';
import 'package:maplibre_gl/maplibre_gl.dart';
import 'package:path_provider/path_provider.dart';
import 'package:openvietgis_mobile/features/map/offline_region.dart';
import 'package:openvietgis_mobile/features/map/local_tile_server.dart';

class OfflineRegionPage extends StatefulWidget{
 const OfflineRegionPage({super.key});
 @override State<OfflineRegionPage> createState()=>_OfflineRegionPageState();
}
class _OfflineRegionPageState extends State<OfflineRegionPage> with WidgetsBindingObserver{
 final _template=TextEditingController(),_credit=TextEditingController(),_bbox=TextEditingController(),_zoom=TextEditingController(text:'12,14');
 String _format='png';bool _consent=false,_busy=false;
 RegionDownload? _download;
 Directory? _root;List<Directory> _regions=[];
 int _done=0,_total=0;String? _message;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_init());}
 @override void dispose(){WidgetsBinding.instance.removeObserver(this);_download?.cancel();for(final c in [_template,_credit,_bbox,_zoom]){c.dispose();}super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){if(state!=AppLifecycleState.resumed)_download?.cancel();}
 Future<void> _init()async{try{final d=await getApplicationSupportDirectory();_root=await Directory('${d.path}/offline-regions').create(recursive:true);await _reload();}catch(_){if(mounted)setState(()=>_message='Không mở được kho vùng offline.');}}
 Future<void> _reload()async{
  final rows=<Directory>[];
  await for(final f in _root!.list(followLinks:false)){if(f is Directory&&RegExp(r'^[a-f0-9-]{36}$').hasMatch(f.uri.pathSegments.where((x)=>x.isNotEmpty).last)&&await File('${f.path}/manifest.json').exists())rows.add(f);}
  if(mounted)setState(()=>_regions=rows);
 }
 String _uuid(){final r=Random.secure(),b=List.generate(16,(_)=>r.nextInt(256));b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;final s=b.map((v)=>v.toRadixString(16).padLeft(2,'0')).join();return '${s.substring(0,8)}-${s.substring(8,12)}-${s.substring(12,16)}-${s.substring(16,20)}-${s.substring(20)}';}
 Future<void> _start()async{
  if(_busy||!_consent||_root==null)return;
  setState((){_busy=true;_message=null;_done=0;_total=0;});
  Directory? staging;
  try{
   if(_regions.length>=4)throw StateError('REGION_LIMIT');
   final b=_bbox.text.split(',').map((x)=>double.parse(x.trim())).toList(),z=_zoom.text.split(',').map((x)=>int.parse(x.trim())).toList();
   if(b.length!=4||z.length!=2)throw StateError('INVALID_REGION');
   final source=RegionSource(_template.text.trim(),_format,_credit.text.trim()),cells=regionTiles(b[0],b[1],b[2],b[3],z[0],z[1]);
   if(!mounted)return;
   final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text('Tải ${cells.length} tile?'),content:const Text('Chỉ dùng nguồn đã cấp quyền lưu offline; tối đa 128 MiB. Không lưu token hay mật khẩu.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Tải'))]));
   if(yes!=true||!mounted)return;
   final id=_uuid();staging=Directory('${_root!.path}/$id.partial');final dl=RegionDownload();_download=dl;
   await dl.run(staging,source,cells,consent:true,progress:(done,total){if(mounted)setState((){_done=done;_total=total;});});
   await staging.rename('${_root!.path}/$id');staging=null;await _reload();
   if(mounted)setState(()=>_message='Đã tải vùng bản đồ.');
  }catch(_){if(mounted)setState(()=>_message='Tải thất bại, bị hủy, nguồn không hợp lệ hoặc vượt hạn mức.');}
  finally{if(staging!=null&&await staging.exists())await staging.delete(recursive:true);_download=null;if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _open(Directory region)async{
  if(!mounted)return;
  await Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>_RegionViewer(region:region)));
 }
 Future<void> _delete(Directory d)async{
  final yes=await showDialog<bool>(context:context,builder:(c)=>AlertDialog(title:const Text('Xóa vùng đã tải?'),actions:[TextButton(onPressed:()=>Navigator.pop(c,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(c,true),child:const Text('Xóa'))]));
  if(yes==true){await d.delete(recursive:true);await _reload();}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('Tải vùng bản đồ offline')),body:ListView(padding:const EdgeInsets.all(16),children:[
  const Text('Nguồn XYZ raster do bạn có quyền lưu offline. Không sử dụng máy chủ tile OSM công cộng. 1.000 tile/vùng, tối đa 4 vùng.'),
  TextField(controller:_template,enabled:!_busy,decoration:const InputDecoration(labelText:'HTTPS XYZ {z}/{x}/{y}')),
  TextField(controller:_credit,enabled:!_busy,decoration:const InputDecoration(labelText:'Ghi nguồn bản đồ')),
  TextField(controller:_bbox,enabled:!_busy,decoration:const InputDecoration(labelText:'Tây, Nam, Đông, Bắc (WGS84)')),
  TextField(controller:_zoom,enabled:!_busy,decoration:const InputDecoration(labelText:'Zoom nhỏ, zoom lớn')),
  DropdownButton<String>(value:_format,items:const [DropdownMenuItem(value:'png',child:Text('PNG')),DropdownMenuItem(value:'jpeg',child:Text('JPEG'))],onChanged:_busy?null:(v)=>setState(()=>_format=v!)),
  CheckboxListTile(value:_consent,onChanged:_busy?null:(v)=>setState(()=>_consent=v??false),title:const Text('Tôi có quyền tải và lưu offline nguồn này')),
  FilledButton(onPressed:_busy||!_consent||_root==null?null:_start,child:const Text('Tính số tile và tải vùng')),
  if(_busy)...[LinearProgressIndicator(value:_total==0?null:_done/_total),Text('$_done / $_total'),TextButton(onPressed:()=>_download?.cancel(),child:const Text('Hủy tải'))],
  if(_message!=null)Text(_message!),
  for(final d in _regions)ListTile(title:Text(d.uri.pathSegments.where((x)=>x.isNotEmpty).last),leading:const Icon(Icons.map),onTap:_busy?null:()=>_open(d),trailing:IconButton(icon:const Icon(Icons.delete_outline),onPressed:_busy?null:()=>_delete(d))),
 ]));
}
class _RegionViewer extends StatefulWidget{
 final Directory region;const _RegionViewer({required this.region});
 @override State<_RegionViewer> createState()=>_RegionViewerState();
}
class _RegionViewerState extends State<_RegionViewer> with WidgetsBindingObserver{
 LocalTileServer? _server;String? _style,_error;
 int _epoch=0;CameraPosition _camera=const CameraPosition(target:LatLng(0,0),zoom:1);
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_open());}
 @override void dispose(){_epoch++;WidgetsBinding.instance.removeObserver(this);unawaited(_server?.close()??Future.value());super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){if(state==AppLifecycleState.resumed){unawaited(_open());}else{_epoch++;final s=_server;_server=null;if(mounted)setState(()=>_style=null);unawaited(s?.close()??Future.value());}}
 Future<void> _open()async{
  if(_server!=null)return;final epoch=++_epoch;LocalTileServer? next;
  try{
   final f=File('${widget.region.path}/manifest.json');if(await f.length()>100000)throw StateError('MANIFEST_LIMIT');
   final m=jsonDecode(await f.readAsString()) as Map;
   final format=m['format'] as String,credit=m['attribution'] as String,raw=m['tiles'] as List;
   if(m['version']!=1||!['png','jpeg'].contains(format)||raw.isEmpty||raw.length>1000||credit.isEmpty||credit.length>512)throw StateError('INVALID_MANIFEST');
   final cells=<TileCell>{};for(final row in raw){if(row is! List||row.length!=3||row.any((v)=>v is! int))throw StateError('INVALID_TILE');final z=row[0] as int,x=row[1] as int,y=row[2] as int;if(z<0||z>20||x<0||y<0||x>=1<<z||y>=1<<z)throw StateError('INVALID_TILE');cells.add((z:z,x:x,y:y));}
   final id=widget.region.uri.pathSegments.where((x)=>x.isNotEmpty).last;
   next=await LocalTileServer.start({id},(_,z,x,y)async{
    if(!cells.contains((z:z,x:x,y:y)))return Uint8List(0);
    final f=File('${widget.region.path}/$z-$x-$y.$format');if(await FileSystemEntity.type(f.path,followLinks:false)!=FileSystemEntityType.file||await f.length()>4*1024*1024)return Uint8List(0);
    final data=await f.readAsBytes();return validRaster(data,format)?data:Uint8List(0);
   },format:format);
   if(!mounted||epoch!=_epoch)return;
   final c=cells.first,n=(1<<c.z).toDouble(),lon=(c.x+0.5)/n*360-180,t=pi*(1-2*(c.y+0.5)/n),lat=atan((exp(t)-exp(-t))/2)*180/pi;
   _camera=CameraPosition(target:LatLng(lat,lon),zoom:c.z.toDouble());
   final style=jsonEncode({'version':8,'sources':{'region':{'type':'raster','tiles':[next.template(id)],'tileSize':256,'maxzoom':cells.map((x)=>x.z).reduce(max),'attribution':credit}},'layers':[{'id':'region','type':'raster','source':'region'}]});
   _server=next;next=null;setState(()=>_style=style);
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_error='Không mở được vùng offline.');}
  finally{await next?.close();}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('Vùng raster offline')),body:_style==null?Center(child:Text(_error??'Đang mở…')):MapLibreMap(styleString:_style!,initialCameraPosition:_camera));
}
