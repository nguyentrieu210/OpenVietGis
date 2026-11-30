import 'dart:async';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_signin.dart';

class CloudAiPage extends StatefulWidget{
 final MobileSignIn identity;
 const CloudAiPage({super.key,required this.identity});
 @override State<CloudAiPage> createState()=>_CloudAiPageState();
}
class _CloudAiPageState extends State<CloudAiPage> with WidgetsBindingObserver{
 final _task=TextEditingController();
 List<Map<String,dynamic>> _providers=[];
 String? _provider,_run,_answer,_status;
 bool _busy=false,_foreground=true;
 int _epoch=0;
 Timer? _timer;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_discover());}
 @override void dispose(){_epoch++;_timer?.cancel();WidgetsBinding.instance.removeObserver(this);_task.dispose();super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){
  _foreground=state==AppLifecycleState.resumed;
  if(!_foreground){_epoch++;_timer?.cancel();if(mounted)setState((){_busy=false;_answer=null;_status='Phiên xem đã khóa; kiểm tra lại khi online.';});}
 }
 bool _valid(int epoch)=>mounted&&_foreground&&epoch==_epoch&&widget.identity.catalogReady;
 Future<void> _discover()async{
  if(_busy||!_foreground)return;
  final epoch=++_epoch;setState(()=>_busy=true);
  try{
   final v=await widget.identity.aiRequest('providers',{});
   if(!_valid(epoch))return;
   if(v['profile']!='mobile_metadata_only'||v['providers'] is! List||(v['providers'] as List).length>20)throw StateError('AI_PROFILE');
   final providers=(v['providers'] as List).map((v)=>Map<String,dynamic>.from(v as Map)).toList();
   if(providers.any((p)=>p['id'] is! String||p['model'] is! String||p['id'].toString().length>64||p['model'].toString().length>256)||providers.map((p)=>p['id']).toSet().length!=providers.length)throw StateError('AI_PROVIDER');
   setState((){_providers=providers;_provider=providers.firstOrNull?['id'] as String?;_status=providers.isEmpty?'Chưa có provider được cấu hình.':null;});
  }catch(_){if(_valid(epoch))setState(()=>_status='AI chưa được cấp quyền hoặc chưa cấu hình.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _start()async{
  if(_busy||_run!=null||_provider==null||!_foreground)return;
  final task=_task.text.trim(),provider=_providers.firstWhere((p)=>p['id']==_provider);
  if(task.isEmpty||task.length>4096)return;
  final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text('Gửi đến ${provider['model']}?'),content:const Text('Gửi yêu cầu và metadata tên lớp, ID, loại hình học, revision cho nhà cung cấp AI. Không gửi đối tượng, tọa độ, ảnh hoặc cho phép ghi GIS.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Đồng ý'))]));
  if(yes!=true||!mounted||!_foreground||_run!=null||_busy)return;
  final epoch=++_epoch;setState((){_busy=true;_answer=null;_status='Đang gửi yêu cầu';});
  try{
   final v=await widget.identity.aiRequest('run',{'provider':provider['id'],'expected_model':provider['model'],'user':task,'consent':true});
   if(!_valid(epoch))return;
   if(v['state']!='running'||v['run_id'] is! String||!Scope.isUuid(v['run_id'] as String))throw StateError('AI_RUN');
   setState((){_run=v['run_id'] as String;_status='Agent đang chạy';});
   _timer=Timer.periodic(const Duration(seconds:3),(_)=>unawaited(_poll()));
  }catch(_){if(_valid(epoch))setState(()=>_status='Không xác nhận được yêu cầu. Không tự gửi lại.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _poll()async{
  final run=_run;if(run==null||_busy||!_foreground)return;
  final epoch=_epoch;setState(()=>_busy=true);
  try{
   final v=await widget.identity.aiRequest('status',{'run_id':run});
   if(!_valid(epoch)||run!=_run)return;
   if(v['state']=='done'){
    final report=v['report'];if(report is! Map)throw StateError('AI_REPORT');
    _timer?.cancel();setState((){_run=null;_status='Kết thúc: ${report['stop']} · ${report['calls']??0} lệnh';_answer=report['answer']?.toString()??'Không có câu trả lời.';});
   }else if(v['state']!='running'){throw StateError('AI_STATUS');}
  }catch(_){_timer?.cancel();if(_valid(epoch))setState(()=>_status='Chưa xác nhận được kết quả. Kiểm tra lại, không gửi lại.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _cancel()async{
  final run=_run;if(run==null||_busy)return;
  final epoch=_epoch;setState(()=>_busy=true);
  try{final v=await widget.identity.aiRequest('cancel',{'run_id':run});if(_valid(epoch)&&v['state']=='cancel_requested')setState(()=>_status='Đã yêu cầu hủy; chờ trạng thái kết thúc.');}
  catch(_){if(_valid(epoch))setState(()=>_status='Chưa xác nhận yêu cầu hủy.');}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('AI Agent · Mobile')),body:ListView(padding:const EdgeInsets.all(16),children:[
  const Text('AI Agent thử nghiệm · chỉ đọc metadata dự án đã cấp quyền.'),
  DropdownButton<String>(isExpanded:true,value:_provider,items:[for(final p in _providers)DropdownMenuItem(value:p['id'] as String,child:Text('${p['id']} · ${p['model']}',overflow:TextOverflow.ellipsis))],onChanged:_busy||_run!=null?null:(v)=>setState(()=>_provider=v)),
  TextField(controller:_task,maxLength:4096,minLines:3,maxLines:8,enabled:!_busy&&_run==null,decoration:const InputDecoration(labelText:'Yêu cầu AI')),
  FilledButton(onPressed:_busy||_run!=null||_provider==null?null:_start,child:const Text('Chạy Agent')),
  if(_run!=null)...[SelectableText('Run ID: $_run'),Wrap(children:[TextButton(onPressed:_busy?null:_poll,child:const Text('Kiểm tra kết quả')),TextButton(onPressed:_busy?null:_cancel,child:const Text('Yêu cầu hủy'))])],
  if(_run==null)TextButton(onPressed:_busy?null:_discover,child:const Text('Tải lại provider')),
  if(_busy)const LinearProgressIndicator(),if(_status!=null)Text(_status!),if(_answer!=null)SelectableText(_answer!),
 ]));
}
