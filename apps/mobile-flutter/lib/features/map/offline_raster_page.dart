import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';
import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'package:maplibre_gl/maplibre_gl.dart';
import 'package:path_provider/path_provider.dart';
import 'package:openvietgis_mobile/features/map/local_tile_server.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

const _quota=512*1024*1024;
final _archiveName=RegExp(r'^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.pmtiles$');
String _newId(){
 final random=Random.secure();
 final b=List<int>.generate(16,(_)=>random.nextInt(256));
 b[6]=(b[6]&15)|64;b[8]=(b[8]&63)|128;
 final s=b.map((v)=>v.toRadixString(16).padLeft(2,'0')).join();
 return '${s.substring(0,8)}-${s.substring(8,12)}-${s.substring(12,16)}-${s.substring(16,20)}-${s.substring(20)}';
}

class OfflineRasterPage extends StatefulWidget{
 const OfflineRasterPage({super.key});
 @override State<OfflineRasterPage> createState()=>_OfflineRasterPageState();
}
class _OfflineRasterPageState extends State<OfflineRasterPage>{
 Directory? _root;
 List<File> _files=[];
 bool _busy=true;
 String? _error;
 int _bytes=0;
 @override void initState(){super.initState();unawaited(_init());}
 Future<void> _init()async{
  try{
   final dir=await getApplicationSupportDirectory();
   _root=await Directory('${dir.path}/offline-raster').create(recursive:true);
   await _reload();
  }catch(_){if(mounted)setState(()=>_error='Không mở được kho bản đồ offline.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _reload()async{
  final list=<File>[];var bytes=0;
  await for(final entry in _root!.list(followLinks:false)){
   if(entry is! File||!_archiveName.hasMatch(entry.uri.pathSegments.last))continue;
   bytes+=await entry.length();list.add(entry);
  }
  list.sort((a,b)=>a.path.compareTo(b.path));
  if(mounted)setState((){_files=list;_bytes=bytes;});
 }
 Future<void> _import()async{
  if(_busy||_root==null)return;
  setState((){_busy=true;_error=null;});
  File? target;bool keep=false,created=false;
  try{
   final pick=await FilePicker.platform.pickFiles(type:FileType.custom,allowedExtensions:['pmtiles'],withData:false);
   if(pick==null||!mounted)return;
   final path=pick.files.single.path;
   if(path==null)throw StateError('FILE_UNAVAILABLE');
   final src=File(path),size=await File(path).length();
   if(size<=0||size>_quota-_bytes||_files.length>=8)throw StateError('ARCHIVE_QUOTA');
   final id=_newId();
   target=File('${_root!.path}/$id.pmtiles');
   await target.create(exclusive:true);created=true;
   var written=0;
   final sink=target.openWrite();
   try{
    await for(final chunk in src.openRead()){
     written+=chunk.length;
     if(written>size||written>_quota-_bytes)throw StateError('SOURCE_CHANGED');
     sink.add(chunk);await sink.flush();
    }
   }finally{await sink.close();}
   if(written!=size)throw StateError('SOURCE_CHANGED');
   final archive=await openRasterArchive(rootPath:_root!.path,archiveId:id);
   try{await archive.metadata();}finally{await archive.close();}
   keep=true;await _reload();
  }catch(_){if(mounted)setState(()=>_error='Không nhập được PMTiles raster PNG/JPEG, hoặc vượt hạn mức 512 MiB.');}
  finally{
   if(created&&!keep&&target!=null){try{await target.delete();}catch(_){}}
   if(mounted)setState(()=>_busy=false);
  }
 }
 Future<void> _open(File file)async{
  if(_busy)return;
  final id=file.uri.pathSegments.last.split('.').first;
  await Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>_OfflineRasterMap(root:_root!.path,id:id)));
 }
 Future<void> _delete(File file)async{
  if(_busy)return;
  final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(
   title:const Text('Xóa bản sao offline?'),content:const Text('Không xóa file nguồn ban đầu.'),
   actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Xóa'))]));
  if(yes!=true||!mounted)return;
  setState(()=>_busy=true);
  try{await file.delete();await _reload();}
  catch(_){if(mounted)setState(()=>_error='Không xóa được bản sao.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context)=>PopScope(canPop:!_busy,child:Scaffold(
  appBar:AppBar(title:const Text('Kho bản đồ offline')),
  body:ListView(padding:const EdgeInsets.all(16),children:[
   const Text('PMTiles v3 raster PNG/JPEG không nén ngoài. Nhập bản sao vào bộ nhớ riêng, không tải mạng. Tổng tối đa 512 MiB / 8 gói.'),
   Text('${(_bytes/1048576).toStringAsFixed(1)} / 512 MiB'),
   FilledButton.icon(onPressed:_busy||_root==null?null:_import,icon:const Icon(Icons.file_open),label:const Text('Nhập PMTiles')),
   if(_busy)const LinearProgressIndicator(),
   if(_error!=null)Text(_error!),
   for(final f in _files)ListTile(leading:const Icon(Icons.map),title:Text(f.uri.pathSegments.last),onTap:_busy?null:()=>_open(f),trailing:IconButton(tooltip:'Xóa bản sao',onPressed:_busy?null:()=>_delete(f),icon:const Icon(Icons.delete_outline))),
  ]),
 ));
}
class _OfflineRasterMap extends StatefulWidget{
 final String root,id;
 const _OfflineRasterMap({required this.root,required this.id});
 @override State<_OfflineRasterMap> createState()=>_OfflineRasterMapState();
}
class _OfflineRasterMapState extends State<_OfflineRasterMap> with WidgetsBindingObserver{
 NativeRasterArchive? _archive;
 LocalTileServer? _server;
 String? _style,_attribution,_error;
 bool _busy=true,_closing=false,_allowPop=false,_foreground=true;
 int _epoch=0;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_open());}
 Future<void> _open()async{
  if(!_foreground||_closing)return;
  final epoch=++_epoch;
  NativeRasterArchive? archive;LocalTileServer? server;
  try{
   archive=await openRasterArchive(rootPath:widget.root,archiveId:widget.id);
   final a=archive;
   final meta=jsonDecode(await a.metadata()) as Map;
   server=await LocalTileServer.start({widget.id},(_,z,x,y)=>a.rasterTile(z:z,x:x,y:y),format:meta['format'] as String);
   if(!mounted||!_foreground||_closing||epoch!=_epoch)return;
   final style=jsonEncode({'version':8,'sources':{'raster':{'type':'raster','tiles':[server.template(widget.id)],'tileSize':256,'minzoom':meta['min_zoom'],'maxzoom':meta['max_zoom'],'attribution':meta['attribution']}},'layers':[{'id':'raster','type':'raster','source':'raster'}]});
   _archive=archive;_server=server;archive=null;server=null;
   setState((){_style=style;_attribution=meta['attribution'].toString();_error=null;});
  }catch(_){if(mounted)setState(()=>_error='Không mở được archive hoặc tile bridge.');}
  finally{
   try{await server?.close();}finally{await archive?.close();}
   if(mounted)setState(()=>_busy=false);
  }
 }
 Future<void> _stop()async{
  _epoch++;final s=_server,a=_archive;_server=null;_archive=null;
  if(mounted)setState(()=>_style=null);
  try{await s?.close();}finally{await a?.close();}
 }
 @override void didChangeAppLifecycleState(AppLifecycleState state){
  _foreground=state==AppLifecycleState.resumed;
  if(!_foreground&&!_closing){_closing=true;unawaited(_stop().whenComplete((){if(mounted)setState(()=>_closing=false);}));}
 }
 Future<void> _leave()async{
  if(_busy||_closing)return;
  _closing=true;await _stop();
  if(mounted){setState(()=>_allowPop=true);WidgetsBinding.instance.addPostFrameCallback((_){if(mounted)Navigator.of(context).pop();});}
 }
 @override void dispose(){
  WidgetsBinding.instance.removeObserver(this);_closing=true;_epoch++;
  final s=_server,a=_archive;
  unawaited((()async{try{await s?.close();}finally{await a?.close();}})());
  super.dispose();
 }
 @override Widget build(BuildContext context)=>PopScope(canPop:_allowPop,onPopInvokedWithResult:(didPop,result){if(!didPop)unawaited(_leave());},child:Scaffold(
  appBar:AppBar(title:const Text('Raster offline · chỉ xem'),leading:IconButton(icon:const Icon(Icons.arrow_back),onPressed:_busy||_closing?null:()=>unawaited(_leave()))),
  body:Stack(children:[
   if(_style!=null)Positioned.fill(child:MapLibreMap(styleString:_style!,initialCameraPosition:const CameraPosition(target:LatLng(11,106.7),zoom:8))),
   if(_style==null)Center(child:_busy?const CircularProgressIndicator():FilledButton(onPressed:_foreground&&!_closing?(){setState(()=>_busy=true);unawaited(_open());}:null,child:const Text('Mở lại archive'))),
   if(_attribution!=null||_error!=null)Positioned(left:8,right:8,bottom:8,child:Card(child:Padding(padding:const EdgeInsets.all(8),child:Text(_error??_attribution!)))),
  ]),
 ));
}
