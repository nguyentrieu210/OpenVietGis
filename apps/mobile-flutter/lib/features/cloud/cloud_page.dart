import 'dart:async';
import 'dart:convert';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_session.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_signin.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_project_catalog.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_feature_map.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_panel.dart';
import 'package:openvietgis_mobile/features/cloud/conflict_review.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_plugin_page.dart';
import 'package:openvietgis_mobile/features/ai/cloud_ai_page.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_tileset_page.dart';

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
  bool _available=false,_working=false,_remember=false;
  ({Scope scope,String device})? _saved;
  List<IdentityProvider> _providers=const[];
  String? _message;
  Timer? _expiry,_offlineExpiry;
  String? _uncertainOperation;
  ({Scope scope,Map<String,dynamic> layer,Map<String,dynamic> base,Map<String,dynamic> operation})? _conflict;
  bool _checkingOffline=false;
  final List<Map<String,dynamic>> _layers=[],_plugins=[];
  String? _nextLayer,_nextFeature,_selectedFeature;
  int _mapRevision=0;
  bool _showMap=false,_offlineView=false,_offlineEditable=false;
  int _syncRefresh=0;
  String? _offlineLayer;
  Map<String,dynamic>? _featureLayer;
  final List<Map<String,dynamic>> _features=[];
  bool _loadedLayers=false,_loadedPlugins=false;
  int _catalogEpoch=0;
  void _clearFeatures(){_mapRevision++;_showMap=false;_offlineView=false;_selectedFeature=null;_features.clear();_featureLayer=null;_nextFeature=null;}
  void _clearCatalog(){_offlineEditable=false;_conflict=null;_offlineExpiry?.cancel();_offlineLayer=null;_catalogEpoch++;_layers.clear();_plugins.clear();_nextLayer=null;_loadedLayers=false;_loadedPlugins=false;_clearFeatures();}
  String t(String vi,String en)=>widget.vi?vi:en;
  @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_loadSaved());}
  @override void dispose(){
    WidgetsBinding.instance.removeObserver(this);_expiry?.cancel();_offlineExpiry?.cancel();
    unawaited(_signin.suspend().catchError((Object _){}));_origin.dispose();_organization.dispose();_project.dispose();super.dispose();
  }
  @override void didChangeAppLifecycleState(AppLifecycleState state){
    if(state==AppLifecycleState.resumed&&_signin.pending&&!_working)unawaited(_complete());
    if(state==AppLifecycleState.paused||state==AppLifecycleState.hidden){if(mounted)setState(_clearCatalog);unawaited(_signin.lockSync().catchError((Object _){}));}
  }
  Future<void> _run(Future<void> Function() action)async{
    if(_working)return;
    setState((){_working=true;_message=null;});
    try{await action();}catch(_){if(mounted)setState(()=>_message=t('Không thể hoàn thành xác thực. Kiểm tra cấu hình và thử lại.','Authentication could not complete. Check configuration and retry.'));}
    finally{if(mounted)setState(()=>_working=false);}
  }
  Future<void> _loadSaved()async{
    try{final saved=await _signin.savedSession();if(mounted)setState(()=>_saved=saved);}catch(_){}
  }
  Future<void> _restore()=>_run(()async{
    final h=widget.session.health,saved=_saved;
    if(!_candidate||!_available||h==null||saved==null||saved.scope.origin.origin!=h.origin.origin)return;
    try{await _signin.restore(h.origin);}finally{await _loadSaved();}
    if(!mounted){await _signin.suspend();return;}
    _organization.text=saved.scope.organization;_project.text=saved.scope.project;
    _startExpiry();
    _message=t('Phiên đã khôi phục. Xin lại gói offline của lớp để mở Outbox.','Session restored. Request a fresh offline package to reopen its outbox.');
  });
  void _startExpiry(){
    _expiry?.cancel();
    _expiry=Timer.periodic(const Duration(seconds:5),(timer){
      if(!_signin.signedIn&&!_working){timer.cancel();if(mounted) {
        unawaited(_run(()async{
        _clearCatalog();await _signin.suspend();await _loadSaved();
        _message=t('Phiên đã khóa. Khôi phục online hoặc đăng nhập lại.','Session locked. Restore online or sign in again.');
      }));
      }}
    });
  }
  Future<void> _check()=>_run(()async{
    _clearCatalog();await _signin.cancel();_expiry?.cancel();_available=false;_providers=const[];
    await widget.session.check(_origin.text);
    final h=widget.session.health;
    if(_candidate&&h!=null&&h.databaseReady){_available=await _signin.available(h.origin);}
    // The list only informs the user; a failed read must not block the browser handoff.
    if(h!=null&&_available){try{_providers=await _signin.providers(h.origin);}catch(_){}}
  });
  Future<void> _begin()=>_run(()async{
    final h=widget.session.health;
    if(!_candidate||!_available||h==null||!h.databaseReady)return;
    await _signin.begin(h.origin,organization:_organization.text.trim(),project:_project.text.trim(),remember:_remember);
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
      _message=t('Đã xác minh danh tính. Có thể yêu cầu máy chủ kiểm tra quyền đọc dự án.','Identity verified. Request server-authorized project metadata.');
      _startExpiry();await _loadSaved();
    }else{_message=t('Chưa nhận callback hợp lệ. Quay lại trình duyệt hoặc hủy.','No valid callback received. Return to the browser or cancel.');}
  });
  Future<void> _loadCatalog({required bool plugins,bool more=false})=>_run(()async{
    final scope=_signin.identityScope,epoch=_catalogEpoch;
    if(scope==null||!_signin.catalogReady||more&&_nextLayer==null)return;
    final after=more?_nextLayer:null;
    try{
      final result=plugins?await _signin.readPlugins():await _signin.readLayers(afterId:after);
      final page=MobileCatalogPage.parse(result,scope,plugins:plugins,after:after);
      if(!mounted||epoch!=_catalogEpoch||!_signin.catalogReady)return;
      if(plugins){_plugins..clear()..addAll(page.rows);_loadedPlugins=true;}
      else{if(!more){_layers.clear();_clearFeatures();}if(_layers.length+page.rows.length>500)throw StateError('DISPLAY_LIMIT');_layers.addAll(page.rows);_nextLayer=page.next;_loadedLayers=true;}
    }catch(_){_clearCatalog();_message=t('Không đọc được danh mục theo quyền hiện tại. Dữ liệu cũ đã được xóa.','Project metadata unavailable. Previous results cleared.');}
  });
  Future<void> _loadFeatures(Map<String,dynamic> layer,{bool more=false})=>_run(()async{
    final scope=_signin.identityScope,epoch=_catalogEpoch;
    if(scope==null||!_signin.catalogReady||!MobileFeaturePage.canRead(layer)||more&&(_nextFeature==null||!identical(layer,_featureLayer)))return;
    final after=more?_nextFeature:null;
    if(!more)_clearFeatures();
    try{
      final response=await _signin.readFeatures(layer['id'] as String,contentRevision:layer['content_revision'] as String,schemaRevision:layer['schema_revision'] as String,after:after);
      final page=MobileFeaturePage.parse(response,scope,layer,after:after);
      if(!mounted||epoch!=_catalogEpoch||!_signin.catalogReady)return;
      if(_features.length+page.rows.length>200)throw StateError('FEATURE_DISPLAY_LIMIT');
      _featureLayer=layer;_features.addAll(page.rows);_nextFeature=page.next;_mapRevision++;_selectedFeature=null;
    }catch(_){if(!_signin.catalogReady){_clearCatalog();}else{_clearFeatures();}_message=t('Không đọc được đối tượng hoặc revision đã thay đổi. Tải lại danh sách lớp để xác minh quyền và phiên bản.','Feature read failed or revision changed. Reload the layer catalog to verify access and pins.');}
  });
  Future<void> _enroll(Map<String,dynamic> layer,{bool edit=false})async{
    final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(t('Cấp quyền offline','Enroll offline')),content:Text(edit?t('Xin quyền ghi offline giới hạn trong phiên hiện tại. Bản chỉnh lưu vào Outbox mã hóa, chỉ gửi khi được xác nhận.','Request a session-bound offline edit lease. Encrypted edits are queued until explicitly submitted.'):t('Lưu bản sao mã hóa chỉ đọc; quyền có thời hạn và phải được máy chủ cấp.','Store an encrypted read-only copy under a short server-authorized lease.')),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(t('Hủy','Cancel'))),FilledButton(onPressed:()=>Navigator.pop(d,true),child:Text(t('Đồng ý','Consent')))]));
    if(yes!=true||!mounted)return;
    await _run(()async{
      final epoch=_catalogEpoch;
      _offlineLayer=null;_offlineEditable=false;_clearFeatures();_offlineExpiry?.cancel();
      try{await _signin.enrollOffline([layer['id'] as String],requestEdit:edit);if(!mounted||epoch!=_catalogEpoch){await _signin.lockSync();return;}_offlineLayer=layer['id'] as String;_offlineEditable=(await _signin.readSyncStatus()).canEdit;_syncRefresh++;_watchOffline();_message=_offlineEditable?t('Đã cấp quyền ghi offline thử nghiệm trong phiên này.','Session-bound candidate offline edit lease installed.'):t('Đã cài gói offline mã hóa; chỉ đọc.','Encrypted read-only package installed.');}
      catch(_){_offlineLayer=null;_message=t('Không được cấp gói offline hoặc bản build chưa có khóa tin cậy.','Offline package denied or build trust is not configured.');}
    });
  }
  Future<void> _readOffline(Map<String,dynamic> layer)=>_run(()async{
    final epoch=_catalogEpoch;
    try{
      final page=await _signin.offlineFeatures(layer['id'] as String);
      if(!mounted||epoch!=_catalogEpoch||!_signin.signedIn)return;
      if(page.pins['source_id']!=layer['source_id'])throw StateError('OFFLINE_SOURCE_CHANGED');
      _features.clear();_features.addAll(page.rows);
      _featureLayer=Map<String,dynamic>.unmodifiable({...layer,...page.pins,'crs':{'code':4326}});
      _offlineView=true;_nextFeature=null;_mapRevision++;_selectedFeature=null;_showMap=true;
    }catch(_){_clearFeatures();_message=t('Kho offline đã khóa hoặc không có lớp này.','Offline store locked or layer unavailable.');}
  });
  void _watchOffline(){
    _offlineExpiry?.cancel();
    _offlineExpiry=Timer.periodic(const Duration(seconds:2),(_)async{
      if(_checkingOffline||!mounted||_offlineLayer==null)return;
      final epoch=_catalogEpoch;_checkingOffline=true;
      try{
        final page=await _signin.readSyncStatus();
        if(!mounted||epoch!=_catalogEpoch)return;
        if(page.availability.name!='active')throw StateError('LEASE_EXPIRED');
        if(_offlineEditable!=page.canEdit)setState(()=>_offlineEditable=page.canEdit);
      }catch(_){if(mounted&&epoch==_catalogEpoch)setState((){_offlineLayer=null;_offlineEditable=false;_clearFeatures();_message=t('Quyền offline đã hết hạn hoặc bị khóa.','Offline lease expired or locked.');});_offlineExpiry?.cancel();}
      finally{_checkingOffline=false;}
    });
  }
  Future<void> _editOnline(Map<String,dynamic> item)async{
    final layer=_featureLayer,scope=_signin.identityScope;
    if(layer==null||scope==null||(_offlineView&&!_offlineEditable)||_working||_uncertainOperation!=null||!_signin.catalogReady)return;
    final attrs=item['attributes'] as Map<String,dynamic>;
    // Field IDs are canonical; no guessed types, additions or deletions.
    final editable=attrs.entries.where((e)=>e.value is String||e.value is num||e.value is bool).take(64).toList();
    if(editable.isEmpty)return;
    final controllers={for(final e in editable)e.key:TextEditingController(text:e.value.toString())};
    Map<String,dynamic>? properties;
    try{
      properties=await showDialog<Map<String,dynamic>>(context:context,builder:(d)=>AlertDialog(title:Text(t('Sửa thuộc tính Cloud','Edit cloud attributes')),content:SizedBox(width:420,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
        Text(_offlineView?t('Lưu vào Outbox mã hóa, chưa gửi máy chủ.','Stage in the encrypted outbox, not yet sent to the server.'):t('Ghi trực tiếp vào máy chủ theo revision hiện tại. Không tự gửi lại khi mất kết nối.','Write to server against current revision. No automatic retry.')),
        for(final e in editable)TextField(controller:controllers[e.key],decoration:InputDecoration(labelText:e.key)),
      ]))),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(t('Hủy','Cancel'))),FilledButton(onPressed:(){
        final next=Map<String,dynamic>.of(attrs);
        for(final e in editable){final raw=controllers[e.key]!.text;final old=e.value;
          if(old is String){next[e.key]=raw;}else if(old is bool){if(raw!='true'&&raw!='false')return;next[e.key]=raw=='true';}else if(old is int){final value=int.tryParse(raw);if(value==null)return;next[e.key]=value;}else if(old is num){final value=double.tryParse(raw);if(value==null||!value.isFinite)return;next[e.key]=value;}
        }
        Navigator.pop(d,next);
      },child:Text(t('Xác nhận ghi','Confirm write')))]));
    }finally{for(final c in controllers.values) {
      c.dispose();
    }}
    if(properties==null||!mounted||!identical(layer,_featureLayer)||!_signin.catalogReady||!scope.same(_signin.identityScope!))return;
    await _commitOperation(layer,scope,{'op_type':'update','feature_id':item['feature_id'],'properties':properties});
  }
  Future<void> _editGeometry(Map<String,dynamic> item)async{
    final layer=_featureLayer,scope=_signin.identityScope;
    if(layer==null||scope==null||(_offlineView&&!_offlineEditable)||_working||_uncertainOperation!=null||!_signin.catalogReady||!_nativeWgs84(layer))return;
    final geometry=item['geometry'] as Map;
    final kind=geometry['type'];
    if(!['Point','LineString','Polygon'].contains(kind))return;
    // Preserve all polygon holes. Each ring is edited separately, and
    // submitted as a single revision-checked geometry operation.
    final coords=geometry['coordinates'] as List;
    final parts=kind=='Point'?[ [coords] ]:kind=='LineString'?[coords]:coords;
    if(parts.length>32)return;
    final controllers=<TextEditingController>[];
    Map<String,dynamic>? result;
    try{
      for(final part in parts){controllers.add(TextEditingController(text:(part as List).map((p)=>(p as List).join(', ')).join('\n')));}
      String? error;
      result=await showDialog<Map<String,dynamic>>(context:context,builder:(d)=>StatefulBuilder(builder:(d,refresh)=>AlertDialog(title:Text(t('Chỉnh tọa độ WGS84','Edit WGS84 coordinates')),content:SizedBox(width:480,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
        Text(t('Mỗi dòng: kinh độ, vĩ độ. Giữ nguyên số vòng polygon; vòng phải khép kín. Máy chủ kiểm tra topology trước khi ghi.','One longitude, latitude pair per line. Preserve polygon rings; each ring must close. Server validates topology before commit.')),
        if(_offlineView)Text(t('Chỉ lưu bản chỉnh trong Outbox, chưa cập nhật hình học chính thức.','Stage intent only; canonical geometry remains unchanged.')),
        for(var i=0;i<controllers.length;i++)TextField(controller:controllers[i],minLines:1,maxLines:8,decoration:InputDecoration(labelText:kind=='Polygon'?'Ring ${i+1}':kind.toString())),
        if(error!=null)Text(error!),
      ]))),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(t('Hủy','Cancel'))),FilledButton(onPressed:(){
        try{
          var count=0;
          final parsed=controllers.map((c)=>c.text.trim().split('\n').map((line){
            final xy=line.split(',').map((v)=>double.parse(v.trim())).toList();
            if(++count>4096||xy.length!=2||xy.any((v)=>!v.isFinite)||xy[0].abs()>180||xy[1].abs()>90)throw StateError('COORDINATES');
            return xy;
          }).toList()).toList();
          if(kind=='Point'&&parsed.single.length!=1||kind=='LineString'&&parsed.single.length<2||kind=='Polygon'&&parsed.any((r)=>r.length<4||r.first[0]!=r.last[0]||r.first[1]!=r.last[1]))throw StateError('GEOMETRY');
          Navigator.pop(d,<String,dynamic>{'type':kind,'coordinates':kind=='Point'?parsed.single.single:kind=='LineString'?parsed.single:parsed});
        }catch(_){refresh(()=>error=t('Tọa độ không hợp lệ hoặc vòng chưa khép kín.','Invalid coordinates or unclosed ring.'));}
      },child:Text(t('Xác nhận ghi','Confirm write')))])));
    }finally{for(final c in controllers) {
      c.dispose();
    }}
    if(!mounted||result==null||!identical(layer,_featureLayer)||!_signin.catalogReady||!scope.same(_signin.identityScope!))return;
    await _commitOperation(layer,scope,{'op_type':'update','feature_id':item['feature_id'],'geometry':result});
  }
  bool _nativeWgs84(Map<String,dynamic> layer)=>layer['crs'] is Map&&layer['crs']['code']==4326;
  Future<void> _commitOperation(Map<String,dynamic> layer,Scope scope,Map<String,dynamic> operation)async{
    if(_working||(_offlineView&&!_offlineEditable)||_uncertainOperation!=null||!identical(layer,_featureLayer)||!_signin.catalogReady||!scope.same(_signin.identityScope!))return;
    if(_offlineView){
      await _run(()async{
        try{await _signin.stageOffline(layer,operation);_syncRefresh++;_message=t('Đã lưu bản chỉnh trong Outbox mã hóa; chưa ghi máy chủ.','Edit staged in encrypted outbox; not yet committed to server.');}
        catch(_){_message=t('Không lưu được bản chỉnh: kiểm tra lease và revision.','Cannot stage edit: check lease and revision.');}
      });
      return;
    }
    final id='mobile-${scope.session}-${MobileSignIn.newDevice()}';
    final body=<String,dynamic>{'source_id':layer['source_id'],'operation_id':id,'base_content_revision':layer['content_revision'],'base_schema_revision':layer['schema_revision'],'consent':true,'operations':[operation]};
    if(utf8.encode(jsonEncode(body)).length>8192){setState(()=>_message=t('Yêu cầu vượt giới hạn 8 KiB.','Request exceeds 8 KiB.'));return;}
    final original=_features.where((row)=>row['feature_id']==operation['feature_id']).firstOrNull;
    if(original==null)return;
    await _run(()async{
      _uncertainOperation=id;
      try{
        final result=await _signin.commitOnline(body);
        if(result['status']!='accepted'||result['operation_id']!=id||result['source_id']!=layer['source_id'])throw StateError('RECEIPT_MISMATCH');
        _uncertainOperation=null;_clearCatalog();_message=t('Đã ghi thành công. Tải lại lớp để lấy revision mới.','Committed. Reload layer to get new revision.');
      }on ProtocolError catch(e){
        if(e.status==409){_uncertainOperation=null;_clearCatalog();_conflict=(scope:scope,layer:layer,base:original,operation:operation);_message=t('Revision đã đổi. So sánh ba phiên bản trước khi ghi lại.','Revision changed. Review all three versions before committing again.');}
        else if([422,413].contains(e.status)){_uncertainOperation=null;_clearCatalog();_message=t('Máy chủ từ chối chỉnh sửa hoặc revision đã đổi.','Server rejected edit or revision changed.');}
        else{_clearCatalog();_message=t('Chưa xác nhận kết quả. Kiểm tra biên nhận, không gửi lại.','Outcome unconfirmed. Check receipt, do not replay.');}
      }catch(_){_clearCatalog();_message=t('Chưa xác nhận kết quả. Kiểm tra biên nhận, không gửi lại.','Outcome unconfirmed. Check receipt, do not replay.');}
    });
  }
  Future<void> _reviewConflict()async{
    final c=_conflict,scope=_signin.identityScope;
    if(c==null||scope==null||_working||!scope.same(c.scope)||!_signin.catalogReady)return;
    final epoch=_catalogEpoch;
    Map<String,dynamic>? currentLayer,current;
    await _run(()async{
      final response=await _signin.readCurrentFeature(c.layer['id'] as String,c.operation['feature_id'] as String);
      if(!mounted||epoch!=_catalogEpoch||!_signin.catalogReady)return;
      final layers=MobileCatalogPage.parse({'organization_id':scope.organization,'project_id':scope.project,'items':[response['layer']],'next_after_id':null},scope,plugins:false);
      final layer=layers.rows.single;
      if(layer['source_id']!=c.layer['source_id']||layer['schema_revision']!=c.layer['schema_revision'])throw StateError('SOURCE_OR_SCHEMA_CHANGED');
      final detail=response['detail'] as Map;
      final page=MobileFeaturePage.parse({'context':detail['context'],'items':[detail['feature']],'next_after_feature_id':null},scope,layer);
      currentLayer=layer;current=page.rows.single;
    });
    if(!mounted||current==null||currentLayer==null||epoch!=_catalogEpoch||!_signin.catalogReady)return;
    final remote=current!,layer=currentLayer!;
    final geometry=c.operation.containsKey('geometry');
    final fields=geometry?[ConflictField('geometry',c.base['geometry'],c.operation['geometry'],remote['geometry'],!sameJson(c.base['geometry'],remote['geometry']))]:changedFields(Map<String,dynamic>.from(c.base['attributes'] as Map),Map<String,dynamic>.from(c.operation['properties'] as Map),Map<String,dynamic>.from(remote['attributes'] as Map));
    final choices=<String,bool>{};
    final yes=await showDialog<bool>(context:context,builder:(d)=>StatefulBuilder(builder:(d,refresh)=>AlertDialog(title:Text(t('So sánh và xử lý xung đột','Review conflict')),content:SizedBox(width:520,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
      Text(t('Mỗi thay đổi cần lựa chọn rõ ràng. Không tự ghi đè dữ liệu máy chủ.','Choose each change explicitly. No automatic overwrite.')),
      for(final f in fields)Card(child:Padding(padding:const EdgeInsets.all(8),child:Column(crossAxisAlignment:CrossAxisAlignment.start,children:[
        Text(f.key+(f.concurrent?' · ${t('Xung đột','Conflict')}':'')),
        Text(t('Bản gốc: ','Base: ')+displayValue(f.base)),
        Text(t('Máy chủ: ','Server: ')+displayValue(f.remote)),
        Text(t('Bản chỉnh: ','Local: ')+displayValue(f.local)),
        Wrap(children:[ChoiceChip(label:Text(t('Giữ máy chủ','Keep server')),selected:choices[f.key]==false,onSelected:(_)=>refresh(()=>choices[f.key]=false)),ChoiceChip(label:Text(t('Dùng bản chỉnh','Use local')),selected:choices[f.key]==true,onSelected:(_)=>refresh(()=>choices[f.key]=true))]),
      ]))),
    ]))),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(t('Đóng','Close'))),FilledButton(onPressed:choices.length==fields.length?()=>Navigator.pop(d,true):null,child:Text(t('Xác nhận bản hợp nhất','Confirm reviewed version')))])));
    if(yes!=true||!mounted||epoch!=_catalogEpoch||!_signin.catalogReady||!scope.same(_signin.identityScope!))return;
    setState((){_conflict=null;_features..clear()..add(remote);_featureLayer=layer;_offlineView=false;_mapRevision++;});
    if(!choices.values.contains(true))return;
    final op=<String,dynamic>{'op_type':'update','feature_id':remote['feature_id']};
    if(geometry){if(!_nativeWgs84(layer))return;op['geometry']=c.operation['geometry'];}
    else{op['properties']=reviewedProperties(Map<String,dynamic>.from(remote['attributes'] as Map),fields,choices);}
    await _commitOperation(layer,scope,op);
  }
  Future<void> _recoverReceipt()async{
    final input=TextEditingController(text:_uncertainOperation??'');
    String? id;
    try{id=await showDialog<String>(context:context,builder:(d)=>AlertDialog(title:Text(t('Tra cứu biên nhận','Recover receipt')),content:TextField(controller:input,decoration:const InputDecoration(labelText:'Operation ID')),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(t('Hủy','Cancel'))),FilledButton(onPressed:()=>Navigator.pop(d,input.text.trim()),child:Text(t('Tra cứu','Check')))]));}finally{input.dispose();}
    if(id==null||!mounted)return;
    final operation=id;
    await _run(()async{
      try{final value=await _signin.readOnlineReceipt(operation);if(value['status']!='accepted'||value['operation_id']!=operation)throw StateError('RECEIPT_MISMATCH');
       if(_uncertainOperation==operation)_uncertainOperation=null;_clearCatalog();_message=t('Đã xác nhận giao dịch trên máy chủ.','Server receipt confirmed.');
      }catch(_){_message=t('Chưa tìm thấy biên nhận hợp lệ; không coi là giao dịch thất bại.','No valid receipt found; outcome is not proven failed.');}
    });
  }
  Future<void> _cancel()=>_run(()async{
    _clearCatalog();
    _expiry?.cancel();
    final confirmed=await _signin.cancel();await _loadSaved();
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
            for(final p in _providers)Text('${t('Đăng nhập trên trình duyệt: ','Browser sign-in: ')}${p.displayName}${p.existingAccountsOnly?t(' (chỉ tài khoản đã liên kết)',' (linked accounts only)'):''}'),
            const SizedBox(height:12),
            TextField(controller:_organization,enabled:!locked,autocorrect:false,decoration:const InputDecoration(labelText:'Organization UUID',border:OutlineInputBorder())),
            const SizedBox(height:8),
            TextField(controller:_project,enabled:!locked,autocorrect:false,decoration:const InputDecoration(labelText:'Project UUID',border:OutlineInputBorder())),
            const SizedBox(height:8),
            Text(t('UUID do quản trị viên cung cấp; chưa phải xác nhận quyền.','Administrator-provided UUIDs; not proof of authorization.')),
          ],
          const SizedBox(height:12),
          if(MobileSignIn.restoreEnabled&&_candidate&&_available&&_saved==null)CheckboxListTile(value:_remember,onChanged:locked?null:(v)=>setState(()=>_remember=v??false),title:Text(t('Cho phép khôi phục phiên bằng kho bảo mật thiết bị','Allow session restoration using device vault'))),
          if(_saved!=null&&!locked)...[
            Text(t('Phiên đã lưu: ','Saved session: ')+_saved!.scope.origin.origin),
            OutlinedButton(onPressed:!_candidate||!_available||h?.origin.origin!=_saved!.scope.origin.origin?null:()=>unawaited(_restore()),child:Text(t('Khôi phục phiên đã lưu','Restore saved session'))),
            TextButton(onPressed:()=>unawaited(_run(()async{await _signin.forgetSaved();await _loadSaved();})),child:Text(t('Xóa thông tin khôi phục trên thiết bị','Forget local restore information'))),
          ],
          OutlinedButton(onPressed:!_candidate||!_available||locked||_saved!=null?null:()=>unawaited(_begin()),child:Text(t('Đăng nhập an toàn','Secure sign-in'))),
          if(_signin.pending)OutlinedButton(onPressed:_working?null:()=>unawaited(_complete()),child:Text(t('Kiểm tra callback','Check callback'))),
          if(_signin.pending||scope!=null)TextButton(onPressed:_working?null:()=>unawaited(_cancel()),child:Text(t('Hủy / đăng xuất','Cancel / sign out'))),
          if(scope!=null)Card(child:ListTile(leading:const Icon(Icons.verified_user),title:Text(t('Phiên danh tính thử nghiệm','Candidate identity session')),subtitle:Text(scope.subject))),
          if(scope!=null&&_signin.catalogReady)...[
            const Divider(),
            MobileSyncPanel(key:ValueKey('${scope.session}:$_syncRefresh'),vi:widget.vi,read:_signin.readSyncStatus,inspect:_signin.inspectOffline,send:_signin.sendOffline,recover:_signin.recoverOffline,discard:_signin.discardOffline,lock:()async{await _signin.lockSync();if(mounted)setState((){_offlineLayer=null;_offlineEditable=false;_clearFeatures();});}),
            if(_signin.deviceId!=null)SelectableText('Device ID: ${_signin.deviceId}'),
            if(_conflict!=null)Wrap(children:[FilledButton(onPressed:_working?null:()=>unawaited(_reviewConflict()),child:Text(t('Đối soát xung đột','Review conflict'))),TextButton(onPressed:_working?null:()=>setState(()=>_conflict=null),child:Text(t('Bỏ bản chỉnh','Discard draft')))]),
            if(_uncertainOperation!=null)SelectableText('Operation ID: $_uncertainOperation'),
            OutlinedButton(onPressed:_working?null:()=>unawaited(_recoverReceipt()),child:Text(t('Tra cứu biên nhận','Recover receipt'))),
            OutlinedButton.icon(onPressed:_working?null:()=>Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>CloudAiPage(identity:_signin))),icon:const Icon(Icons.auto_awesome),label:Text(t('AI Agent Mobile','Mobile AI Agent'))),
            OutlinedButton.icon(onPressed:_working?null:()=>Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>CloudTilesetPage(identity:_signin))),icon:const Icon(Icons.view_in_ar),label:Text(t('3D Tiles Cloud','Cloud 3D Tiles'))),
            Text(t('Danh mục dự án · Chỉ đọc','Project catalog · Read only'),style:Theme.of(context).textTheme.titleMedium),
            Text(t('Đọc đối tượng online hoặc xin cấp gói offline ký số.','Read online features or request a signed offline package.')),
            OutlinedButton.icon(onPressed:_working||!_signin.catalogReady?null:()=>unawaited(_loadCatalog(plugins:false)),icon:const Icon(Icons.layers),label:Text(t('Đọc lớp bản đồ','Read layers'))),
            if(_loadedLayers)Text('${_layers.length} ${t('lớp đã tải','layers loaded')}'),
            for(final row in _layers)ListTile(dense:true,leading:const Icon(Icons.layers_outlined),title:Text(row['name'].toString()),subtitle:Text('${row['geometry']??'—'} · rev ${row['revision']}'),trailing:Wrap(spacing:0,children:[IconButton(tooltip:t('Đọc đối tượng','Read features'),icon:const Icon(Icons.table_chart),onPressed:_working||!_signin.catalogReady||!MobileFeaturePage.canRead(row)?null:()=>unawaited(_loadFeatures(row))),IconButton(tooltip:_offlineLayer==row['id']?t('Làm mới bản sao offline','Refresh offline copy'):t('Cấp quyền offline','Enroll offline'),icon:const Icon(Icons.download),onPressed:_working||!_signin.catalogReady||!MobileFeaturePage.canRead(row)?null:()=>unawaited(_enroll(row))),IconButton(tooltip:t('Xin quyền ghi offline thử nghiệm','Request candidate offline edit lease'),icon:const Icon(Icons.edit_calendar),onPressed:_working||!_signin.catalogReady||!MobileFeaturePage.canRead(row)?null:()=>unawaited(_enroll(row,edit:true))),if(_offlineLayer==row['id'])IconButton(tooltip:t('Đọc bản sao mã hóa','Read encrypted copy'),icon:const Icon(Icons.offline_pin),onPressed:_working?null:()=>unawaited(_readOffline(row)))])),
            if(_featureLayer!=null)...[
              const Divider(),
              Text('${_featureLayer!['name']} · ${_features.length} ${t('đối tượng','features')}'),
              Text(_offlineView?t('Bản sao mã hóa WGS84 · tối đa 50 đối tượng.','Encrypted WGS84 copy · up to 50 features.'):t('Dữ liệu online WGS84, không lưu offline.','Online WGS84 data, not cached offline.')),
              if(_features.isNotEmpty)OutlinedButton.icon(onPressed:_working?null:()=>setState((){_showMap=!_showMap;_selectedFeature=null;_mapRevision++;}),icon:const Icon(Icons.map_outlined),label:Text(_showMap?t('Ẩn bản đồ Cloud','Hide cloud map'):t('Xem bản đồ Cloud','View cloud map'))),
              if(_showMap&&_features.isNotEmpty&&!_working)CloudFeatureMap(key:ValueKey(_mapRevision),rows:List.unmodifiable(_features),vi:widget.vi,partial:_offlineView||_nextFeature!=null,onSelected:(id){if(mounted&&_signin.catalogReady)setState(()=>_selectedFeature=id);}),
              if(_selectedFeature!=null)for(final selected in _features.where((r)=>r['feature_id']==_selectedFeature))Card(child:Column(children:[
                ListTile(leading:const Icon(Icons.info_outline),title:Text(selected['feature_id'].toString()),trailing:IconButton(icon:const Icon(Icons.close),onPressed:()=>setState((){_selectedFeature=null;_mapRevision++;}))),
                for(final entry in (selected['attributes'] as Map<String,dynamic>).entries.take(100))ListTile(dense:true,title:Text(entry.key),subtitle:Text(entry.value.toString(),maxLines:3,overflow:TextOverflow.ellipsis)),
              ])),
              for(final item in _features)ExpansionTile(title:Text(item['feature_id'].toString()),subtitle:Text((item['geometry'] as Map)['type'].toString()),children:[
                if(!_offlineView||_offlineEditable)OutlinedButton(onPressed:_working||_uncertainOperation!=null?null:()=>unawaited(_editOnline(item)),child:Text(_offlineView?t('Lưu chỉnh sửa offline','Stage offline edit'):t('Sửa thuộc tính online','Edit attributes online'))),
                if((!_offlineView||_offlineEditable)&&_featureLayer!=null&&_nativeWgs84(_featureLayer!)&&['Point','LineString','Polygon'].contains((item['geometry'] as Map)['type']))OutlinedButton(onPressed:_working||_uncertainOperation!=null?null:()=>unawaited(_editGeometry(item)),child:Text(_offlineView?t('Lưu tọa độ offline','Stage coordinates offline'):t('Sửa tọa độ online','Edit coordinates online'))),
                for(final entry in (item['attributes'] as Map<String,dynamic>).entries.take(100))ListTile(dense:true,title:Text(entry.key),subtitle:Text(entry.value.toString(),maxLines:3,overflow:TextOverflow.ellipsis)),
              ]),
              if(_nextFeature!=null&&_features.length<200)TextButton(onPressed:_working||!_signin.catalogReady?null:()=>unawaited(_loadFeatures(_featureLayer!,more:true)),child:Text(t('Tải thêm đối tượng','Load more features'))),
              if(_nextFeature!=null&&_features.length>=200)Text(t('Đã đạt giới hạn 200 đối tượng hiển thị.','200-feature display limit reached.')),
            ],
            if(_nextLayer!=null&&_layers.length<500)TextButton(onPressed:_working||!_signin.catalogReady?null:()=>unawaited(_loadCatalog(plugins:false,more:true)),child:Text(t('Tải thêm lớp','Load more layers'))),
            if(_nextLayer!=null&&_layers.length>=500)Text(t('Đã đạt giới hạn 500 lớp hiển thị.','500-layer display limit reached.')),
            OutlinedButton.icon(onPressed:_working||!_signin.catalogReady?null:()=>unawaited(_loadCatalog(plugins:true)),icon:const Icon(Icons.extension),label:Text(t('Đọc plugin dự án','Read project plugins'))),
            if(_loadedPlugins)Text('${_plugins.length} ${t('plugin trong dự án','project plugins')}'),
            for(final row in _plugins)ListTile(dense:true,leading:const Icon(Icons.extension_outlined),title:Text(row['name'].toString()),subtitle:Text('v${row['version']} · ${row['status']} · rev ${row['revision']}'),onTap:_working||row['manifest_id'] is! String||!Scope.isUuid(row['manifest_id'] as String)?null:()=>Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>CloudPluginPage(identity:_signin,manifest:row['manifest_id'] as String)))),
          ],
          if(_message!=null)Text(_message!),
          if(h!=null&&!locked)TextButton(onPressed:(){s.disconnect();setState((){_available=false;_providers=const[];});},child:Text(t('Ngắt kết nối','Disconnect'))),
        ]));
    });
}
