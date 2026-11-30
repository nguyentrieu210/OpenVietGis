import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_plugin_sdk/src/universal_runtime.dart';
import 'package:openvietgis_plugin_sdk/src/universal_session.dart';
import 'package:openvietgis_plugin_renderer/universal_panel.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_signin.dart';

class CloudPluginPage extends StatefulWidget{
 final MobileSignIn identity;final String manifest;
 const CloudPluginPage({super.key,required this.identity,required this.manifest});
 @override State<CloudPluginPage> createState()=>_CloudPluginPageState();
}
class _CloudPluginPageState extends State<CloudPluginPage> with WidgetsBindingObserver{
 UniversalSession? _session;String? _message;
 bool _foreground=true,_busy=false;int _epoch=0;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);_load();}
 @override void dispose(){_epoch++;_session?.close();WidgetsBinding.instance.removeObserver(this);super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){
  _foreground=state==AppLifecycleState.resumed;
  if(!_foreground){_epoch++;_session?.close();if(mounted)setState((){_session=null;_busy=false;});}
 }
 Future<void> _load()async{
  if(_busy||!_foreground)return;
  final identity=widget.identity,scope=identity.identityScope,epoch=++_epoch;
  if(scope==null||!identity.catalogReady)return;
  _session?.close();setState((){_busy=true;_session=null;_message=null;});
  try{
   if(!Platform.isAndroid&&!Platform.isIOS)throw StateError('HOST_DENIED');
   final host=Platform.isAndroid?'android':'ios';
   final runtime=UniversalRuntime.parse(await identity.readPluginRuntime(widget.manifest,host),expectedManifest:widget.manifest,mobileCandidate:true);
   if(!mounted||epoch!=_epoch||!_foreground)return;
   if(!runtime.granted){setState(()=>_message='Quản trị viên chưa phê duyệt dependency lock hiện tại.');return;}
   if(runtime.document.actions.values.any((a)=>!['host_context','host_notice','gis_layers','gis_layer'].contains(a.command)))throw StateError('COMMAND_DENIED');
   UniversalScope current()=>UniversalScope(issuer:scope.issuer,organization:scope.organization,project:scope.project,subject:scope.subject,session:scope.session,manifest:runtime.manifest,release:runtime.release,lock:runtime.lock,activationRevision:runtime.activationRevision,catalogEpoch:runtime.catalogEpoch,grantRevision:runtime.grantRevision,qualified:mounted&&epoch==_epoch&&_foreground&&identity.catalogReady&&identity.identityScope!=null&&scope.same(identity.identityScope!),online:identity.catalogReady,granted:runtime.granted);
   final session=UniversalSession.fromRuntime(runtime:runtime,current:current,newRequestId:MobileSignIn.newDevice,send:(_,input)=>identity.invokePlugin(widget.manifest,host,input));
   setState(()=>_session=session);
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_message='Plugin không được cấp quyền, không tương thích hoặc bản build chưa bật runtime.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('Cloud Plugin · Read only')),body:_session!=null?UniversalPanel(session:_session!):Center(child:Column(mainAxisSize:MainAxisSize.min,children:[if(_busy)const CircularProgressIndicator(),if(_message!=null)Text(_message!),OutlinedButton(onPressed:_busy?null:_load,child:const Text('Kiểm tra quyền và mở lại'))])));
}
