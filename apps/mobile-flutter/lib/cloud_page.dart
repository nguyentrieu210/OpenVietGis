import 'dart:async';
import 'package:material_ui/material_ui.dart';
import 'cloud_session.dart';
import 'mobile_signin.dart';

class CloudPage extends StatefulWidget{
  final CloudSession session;
  final bool vi;
  const CloudPage({super.key,required this.session,required this.vi});
  @override State<CloudPage> createState()=>_CloudPageState();
}
class _CloudPageState extends State<CloudPage> with WidgetsBindingObserver{
  final _origin=TextEditingController(text:'https://openvietgis.cloud');
  final _organization=TextEditingController(),_project=TextEditingController();
  final _signin=MobileSignIn();
  static const _candidate=bool.fromEnvironment('OVG_MOBILE_IDENTITY_CANDIDATE');
  bool _available=false,_working=false;
  String? _message;
  Timer? _expiry;
  String t(String vi,String en)=>widget.vi?vi:en;
  @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);}
  @override void dispose(){
    WidgetsBinding.instance.removeObserver(this);_expiry?.cancel();
    unawaited(_signin.cancel());_origin.dispose();_organization.dispose();_project.dispose();super.dispose();
  }
  @override void didChangeAppLifecycleState(AppLifecycleState state){
    if(state==AppLifecycleState.resumed&&_signin.pending&&!_working)unawaited(_complete());
  }
  Future<void> _run(Future<void> Function() action)async{
    if(_working)return;
    setState((){_working=true;_message=null;});
    try{await action();}catch(_){if(mounted)setState(()=>_message=t('Không thể hoàn thành xác thực. Kiểm tra cấu hình và thử lại.','Authentication could not complete. Check configuration and retry.'));}
    finally{if(mounted)setState(()=>_working=false);}
  }
  Future<void> _check()=>_run(()async{
    await _signin.cancel();_expiry?.cancel();_available=false;
    await widget.session.check(_origin.text);
    final h=widget.session.health;
    if(_candidate&&h!=null&&h.databaseReady){_available=await _signin.available(h.origin);}
  });
  Future<void> _begin()=>_run(()async{
    final h=widget.session.health;
    if(!_candidate||!_available||h==null||!h.databaseReady)return;
    await _signin.begin(h.origin,organization:_organization.text.trim(),project:_project.text.trim());
    if(!mounted){await _signin.cancel();return;}
    _expiry?.cancel();
    _expiry=Timer(const Duration(minutes:5),(){if(mounted&&_signin.pending)unawaited(_cancel());});
    _message=t('Hoàn tất cấp quyền trong trình duyệt và quay lại ứng dụng.','Complete consent in the browser and return to the app.');
  });
  Future<void> _complete()=>_run(()async{
    final h=widget.session.health;
    if(h==null||!_available)return;
    final ok=await _signin.complete(h.origin);
    if(ok){
      _expiry?.cancel();
      _message=t('Đã xác minh danh tính. Quyền dự án và đồng bộ chưa được mở.','Identity verified. Project access and sync remain disabled.');
      _expiry=Timer.periodic(const Duration(seconds:5),(timer){if(!_signin.signedIn){timer.cancel();if(mounted)unawaited(_cancel());}});
    }else{_message=t('Chưa nhận callback hợp lệ. Quay lại trình duyệt hoặc hủy.','No valid callback received. Return to the browser or cancel.');}
  });
  Future<void> _cancel()=>_run(()async{
    _expiry?.cancel();
    final confirmed=await _signin.cancel();
    _message=confirmed?t('Đã kết thúc phiên cục bộ.','Local session ended.'):t('Đã đóng phiên cục bộ; chưa xác nhận thu hồi trên máy chủ.','Local session closed; server revocation unconfirmed.');
  });
  @override Widget build(BuildContext context)=>ListenableBuilder(
    listenable:widget.session,builder:(context,_){
      final s=widget.session,h=s.health,scope=_signin.identityScope;
      final locked=_working||s.busy||_signin.pending||scope!=null;
      return Scaffold(appBar:AppBar(title:Text(t('Kết nối OpenVietGIS','Connect OpenVietGIS'))),
        body:ListView(padding:const EdgeInsets.all(20),children:[
          Text(t('Máy chủ Cloud hoặc self-host','Cloud or self-hosted server'),style:Theme.of(context).textTheme.titleLarge),
          const SizedBox(height:12),
          TextField(controller:_origin,enabled:!locked,keyboardType:TextInputType.url,
            autocorrect:false,decoration:InputDecoration(labelText:t('Địa chỉ HTTPS','HTTPS origin'),border:const OutlineInputBorder())),
          const SizedBox(height:12),
          FilledButton.icon(onPressed:locked?null:()=>unawaited(_check()),
            icon:const Icon(Icons.cloud_sync),label:Text(t('Kiểm tra kết nối','Check connection'))),
          if(s.busy||_working)const LinearProgressIndicator(),
          if(s.error!=null)Text(t('Không kết nối được máy chủ OpenVietGIS.','Unable to reach an OpenVietGIS server.')),
          if(h!=null)Card(child:ListTile(leading:const Icon(Icons.cloud_done),
            title:Text(h.origin.toString()),subtitle:Text('${h.version} · ${h.databaseReady?t('CSDL sẵn sàng','Database ready'):t('CSDL chưa sẵn sàng','Database unavailable')}'))),
          const SizedBox(height:16),
          Text(t('Đăng nhập Mobile (thử nghiệm)','Mobile sign-in (candidate)'),style:Theme.of(context).textTheme.titleLarge),
          Text(t('Xác minh danh tính không đồng nghĩa có quyền dự án. Đồng bộ và thực thi plugin vẫn bị khóa.','Identity verification does not grant project access. Sync and plugin execution remain locked.')),
          if(!_candidate)Text(t('Bản build chưa bật chế độ xác thực thử nghiệm.','This build does not enable candidate authentication.')),
          if(_candidate&&!_available)Text(t('Cần liên kết HTTPS đã xác minh và máy chủ sẵn sàng.','A verified HTTPS association and ready server are required.')),
          if(_candidate&&_available)...[
            const SizedBox(height:12),
            TextField(controller:_organization,enabled:!locked,autocorrect:false,decoration:const InputDecoration(labelText:'Organization UUID',border:OutlineInputBorder())),
            const SizedBox(height:8),
            TextField(controller:_project,enabled:!locked,autocorrect:false,decoration:const InputDecoration(labelText:'Project UUID',border:OutlineInputBorder())),
            const SizedBox(height:8),
            Text(t('UUID do quản trị viên cung cấp; chưa phải xác nhận quyền.','Administrator-provided UUIDs; not proof of authorization.')),
          ],
          const SizedBox(height:12),
          OutlinedButton(onPressed:!_candidate||!_available||locked?null:()=>unawaited(_begin()),child:Text(t('Đăng nhập an toàn','Secure sign-in'))),
          if(_signin.pending)OutlinedButton(onPressed:_working?null:()=>unawaited(_complete()),child:Text(t('Kiểm tra callback','Check callback'))),
          if(_signin.pending||scope!=null)TextButton(onPressed:_working?null:()=>unawaited(_cancel()),child:Text(t('Hủy / đăng xuất','Cancel / sign out'))),
          if(scope!=null)Card(child:ListTile(leading:const Icon(Icons.verified_user),title:Text(t('Phiên danh tính thử nghiệm','Candidate identity session')),subtitle:Text(scope.subject))),
          if(_message!=null)Text(_message!),
          if(h!=null&&!locked)TextButton(onPressed:(){s.disconnect();setState(()=>_available=false);},child:Text(t('Ngắt kết nối','Disconnect'))),
        ]));
    });
}
