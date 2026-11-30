import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart' hide Action;
import 'package:file_picker/file_picker.dart';
import 'package:openvietgis_plugin_sdk/openvietgis_plugin_sdk.dart';
import 'package:openvietgis_plugin_renderer/plugin_renderer.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';

/// Build-approved free local packages only; not Cloud activation or licensing.
class LocalPluginPage extends StatefulWidget{
 final WorkspaceController controller;
 const LocalPluginPage({super.key,required this.controller});
 @override State<LocalPluginPage> createState()=>_LocalPluginPageState();
}
class _LocalPluginPageState extends State<LocalPluginPage> with WidgetsBindingObserver{
 static const _key=String.fromEnvironment('OVG_LOCAL_PLUGIN_OPERATOR_KEY');
 static const _issuer=String.fromEnvironment('OVG_LOCAL_PLUGIN_ISSUER');
 static const _digests=String.fromEnvironment('OVG_LOCAL_FREE_PLUGIN_DIGESTS');
 static const _floor=int.fromEnvironment('OVG_LOCAL_PLUGIN_EPOCH_FLOOR',defaultValue:1);
 Runtime? _runtime;Broker? _broker;String? _error;bool _busy=false,_foreground=true;int _generation=0;
 bool get _configured=>_key.isNotEmpty&&_issuer.isNotEmpty&&_digests.isNotEmpty&&(Platform.isAndroid||Platform.isIOS);
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);widget.controller.addListener(_changed);}
 @override void dispose(){_generation++;_broker?.close();widget.controller.removeListener(_changed);WidgetsBinding.instance.removeObserver(this);super.dispose();}
 void _changed(){if(_runtime!=null&&mounted)_close();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){_foreground=state==AppLifecycleState.resumed;if(!_foreground&&mounted&&_runtime!=null)_close();}
 void _close(){_generation++;_broker?.close();setState((){_runtime=null;_broker=null;_busy=false;});}
 Future<void> _open()async{
  if(!_configured||_busy||!widget.controller.ready||widget.controller.busy||!_foreground)return;
  final project=widget.controller.selected;if(project==null)return;
  final generation=++_generation;
  setState((){_busy=true;_error=null;});
  try{
   final chosen=await FilePicker.platform.pickFiles(type:FileType.custom,allowedExtensions:['json'],withData:false);
   if(chosen==null||!mounted||generation!=_generation)return;
   final item=chosen.files.single;if(item.path==null||item.size>256*1024)throw StateError('PACKAGE_LIMIT');
   final file=File(item.path!);if(await file.length()>256*1024)throw StateError('PACKAGE_LIMIT');
   final package=jsonDecode(await file.readAsString()) as Json;
   exact(package,{'envelope','manifest','contribution'});
   final envelope=package['envelope'] as Json,manifest=package['manifest'] as Json,contribution=package['contribution'] as Json;
   final id=(envelope['release'] as Json)['manifest_id'] as String;
   final anchor=DateTime.now().millisecondsSinceEpoch~/1000,clock=Stopwatch()..start();
   final release=await verifyRelease(envelope:envelope,manifest:manifest,manifestId:id,contribution:contribution,assets:const{},trust:Trust(issuer:_issuer,operatorKey:_key,platform:Platform.isAndroid?'android':'ios',epochFloor:_floor,now:anchor,hostApi:2));
   if(!_digests.split(',').contains(release.releaseDigest))throw StateError('LOCAL_APPROVAL_REQUIRED');
   final runtime=Runtime.parse(release);
   if(runtime.actions.isEmpty||runtime.actions.values.any((a)=>a.command!='local.search.count'||a.capability!='data.read'||a.permission!='local.search.read'||a.mode!='offline'||a.consent!='explicit'||a.input.length!=1||a.input['query']!='text'||a.output.length!=1||a.output['count']!='integer'))throw StateError('LOCAL_COMMAND_DENIED');
   if(!mounted||generation!=_generation||widget.controller.selected!=project||!_foreground)return;
   final approved=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(release.extensionKey),content:const Text('Chỉ cho phép đếm kết quả tìm kiếm local, tối đa 100. Không ghi dữ liệu hoặc kết nối mạng.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Mở phiên local'))]));
   if(approved!=true||!mounted||generation!=_generation||widget.controller.selected!=project||!_foreground)return;
   Activation current(){
    final wall=DateTime.now().millisecondsSinceEpoch~/1000,expected=anchor+clock.elapsed.inSeconds;
    return Activation(issuer:_issuer,organization:'local',project:project,subject:'local-operator',session:'local-$generation',manifestId:release.manifestId,releaseDigest:release.releaseDigest,permissions:const{'local.search.read'},capabilities:const{'data.read'},active:mounted&&_foreground&&generation==_generation&&widget.controller.selected==project&&widget.controller.ready,entitled:true,online:false,leaseValid:wall>=expected-2,now:wall>expected?wall:expected,epoch:release.epoch);
   }
   final broker=Broker(runtime:runtime,current:current,consent:(_,__)async{
    if(!mounted)return false;
    return await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:const Text('Cho phép đếm kết quả local?'),content:const Text('Plugin chỉ nhận số kết quả, không nhận đối tượng hay thuộc tính.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Không')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Cho phép'))]))==true;
   },commands:{'local.search.count':Command(capability:'data.read',permission:'local.search.read',mode:'offline',consent:'explicit',input:{'query':'text'},output:{'count':'integer'},run:(input,scope,cancel)async{
    cancel.check();final query=(input['query'] as String).trim();if(query.isEmpty||query.length>128||widget.controller.busy)throw StateError('QUERY_DENIED');
    final raw=await widget.controller.local.searchFeatures(query:query,after:null,limit:100);
    cancel.check();if(widget.controller.selected!=project)throw StateError('SCOPE_CHANGED');
    final rows=jsonDecode(raw) as List;return {'count':rows.length};
   })});
   setState((){_runtime=runtime;_broker=broker;});
  }catch(_){if(mounted&&generation==_generation)setState(()=>_error='Gói không hợp lệ, chưa được phê duyệt hoặc yêu cầu quyền ngoài hồ sơ local.');}
  finally{if(mounted&&generation==_generation)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('Plugin local đã phê duyệt'),actions:[if(_broker!=null)IconButton(onPressed:_close,icon:const Icon(Icons.close))]),body:_broker!=null?PluginPanel(runtime:_runtime!,broker:_broker!):ListView(padding:const EdgeInsets.all(16),children:[
  const Text('Gói khai báo ký số, giới hạn quyền đọc local. Không thay thế Marketplace hoặc giấy phép Cloud.'),
  if(!_configured)const Text('Bản build chưa có khóa operator và danh sách digest được phê duyệt. Runtime đóng.'),
  FilledButton(onPressed:!_configured||_busy?null:_open,child:const Text('Mở gói JSON ký số')),
  if(_busy)const LinearProgressIndicator(),if(_error!=null)Text(_error!),
 ]));
}
