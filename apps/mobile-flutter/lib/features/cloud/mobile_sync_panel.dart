import 'dart:async';
import 'dart:convert';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_status.dart';

/// Native status only: no fabricated retry/overwrite or offline permission.
class MobileSyncPanel extends StatefulWidget{
 final bool vi;
 final Future<SyncQueuePage> Function({String? after}) read;
 final Future<void> Function() lock;
 final Future<Map<String,dynamic>> Function(String)? inspect;
 final Future<void> Function(String)? send,recover,discard;
 const MobileSyncPanel({super.key,required this.vi,required this.read,required this.lock,this.inspect,this.send,this.recover,this.discard});
 @override State<MobileSyncPanel> createState()=>_MobileSyncPanelState();
}
class _MobileSyncPanelState extends State<MobileSyncPanel> with WidgetsBindingObserver{
 SyncQueuePage? _page;
 bool _busy=false,_foreground=true;
 int _epoch=0;
 String? _error;
 String? _notice;
 final _history=<String?>[];
 String? _after;
 String t(String a,String b)=>widget.vi?a:b;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_load(null));}
 @override void dispose(){_epoch++;WidgetsBinding.instance.removeObserver(this);super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){
  _foreground=state==AppLifecycleState.resumed;
  if(!_foreground){_epoch++;if(mounted)setState((){_page=null;_busy=false;_notice=null;_error=null;_history.clear();_after=null;});}
  else{unawaited(_load(null));}
 }
 Future<void> _load(String? after,{String? notice})async{
  if(_busy||!_foreground)return;
  final epoch=++_epoch;setState((){_busy=true;_error=null;_notice=notice;_page=null;});
  try{
   final page=await widget.read(after:after).timeout(const Duration(seconds:15));
   if(!mounted||epoch!=_epoch||!_foreground)return;
   setState((){_page=page;_after=after;if(page.availability!=SyncAvailability.active){_history.clear();_after=null;_notice=null;}});
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_error=t('Không đọc được trạng thái đồng bộ.','Sync status unavailable.'));}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _lock()async{
  if(_busy)return;
  ++_epoch;setState((){_busy=true;_page=null;_notice=null;_error=null;_history.clear();_after=null;});
  try{await widget.lock();if(mounted)setState(()=>_page=const SyncQueuePage(SyncAvailability.locked,null,[]));}
  catch(_){if(mounted)setState(()=>_error=t('Chưa xác nhận đóng kho.','Store lock unconfirmed.'));}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _action(SyncQueueItem item,String action)async{
  if(_busy||!_foreground)return;
  final callback=switch(action){'send'=>widget.send,'recover'=>widget.recover,'discard'=>widget.discard,_=>null};
  if(callback==null)return;
  final epoch=_epoch;
  if(action!='recover'){
   final send=action=='send';
   final title=send?t('Gửi bản chỉnh','Submit edit'):t('Hủy bản chỉnh','Discard edit');
   final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(title),
    content:Text(send?t('Gửi bản chỉnh đã lưu lên máy chủ một lần.','Submit the saved edit to the server once.'):t('Bản chỉnh này sẽ ra khỏi hàng chờ và không thể gửi sau đó.','This edit will leave the queue and can no longer be sent.')),
    actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(t('Quay lại','Go back'))),FilledButton(onPressed:()=>Navigator.pop(d,true),child:Text(title))]));
   if(yes!=true||!mounted||epoch!=_epoch||!_foreground||_busy)return;
  }
  setState((){_busy=true;_notice=null;_error=null;});
  String? notice;
  try{await callback(item.id);}
  catch(_){notice=action=='recover'
   ?t('Chưa lấy được biên nhận. Bản chỉnh vẫn được lưu trên máy. Hãy tra cứu lại khi có mạng.','Receipt unavailable. Your edit is saved on this device. Check again when connected.')
   :t('Chưa xác nhận được kết quả. Kiểm tra trạng thái bản chỉnh bên dưới.','Outcome unconfirmed. Check the edit status below.');}
  if(!mounted||epoch!=_epoch||!_foreground)return;
  setState(()=>_busy=false);
  await _load(_after,notice:notice);
 }
 Future<void> _inspect(SyncQueueItem item)async{
  if(_busy||!_foreground)return;
  final epoch=_epoch;
  try{
   final v=await widget.inspect?.call(item.id);
   if(!mounted||epoch!=_epoch||!_foreground)return;
   final intent=v?['intent'];
   final raw=const JsonEncoder.withIndent('  ').convert({'operation_id':item.id,'source_id':item.source,'cursor':_page?.cursor,'intent':?intent});
   final operations=intent is Map?intent['operations']:null;
   await showDialog<void>(context:context,builder:(d)=>AlertDialog(title:Text(t('Bản chỉnh đã lưu','Saved edit')),content:SizedBox(width:440,child:SingleChildScrollView(child:Column(crossAxisAlignment:CrossAxisAlignment.start,children:[
    Text(label(item.state)),
    if(operations is List)for(final op in operations.whereType<Map>())...[
     const Divider(),SelectableText('${t("Đối tượng","Feature")} · ${op["feature_id"]}'),
     if(op.containsKey('geometry'))Text(t('Thay đổi hình học','Geometry change')),
     if(op['properties'] is Map)for(final field in (op['properties'] as Map).entries)SelectableText('${field.key}: ${jsonEncode(field.value)}'),
    ],
    ExpansionTile(title:Text(t('Chi tiết kỹ thuật','Technical details')),children:[SelectableText(raw)]),
   ]))),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(t('Đóng','Close')))]));
  }catch(_){if(mounted&&epoch==_epoch&&_foreground)setState(()=>_error=t('Không đọc được bản chỉnh mã hóa.','Encrypted intent unavailable.'));}
 }
 String label(SyncQueueState state)=>switch(state){
  SyncQueueState.queued=>t('Chờ gửi','Queued'),
  SyncQueueState.sending=>t('Đang gửi','Sending'),
  SyncQueueState.unknown=>t('Chưa rõ máy chủ đã nhận','Server receipt unconfirmed'),
  SyncQueueState.conflict=>t('Xung đột revision · cần đối soát','Revision conflict · review required'),
  SyncQueueState.acknowledged=>t('Đã nhận biên nhận','Receipt acknowledged'),
  SyncQueueState.discarded=>t('Đã hủy','Discarded'),
  SyncQueueState.superseded=>t('Đã thay bằng thao tác mới','Superseded'),
 };
 @override Widget build(BuildContext context){
  final page=_page;
  return Card(child:Padding(padding:const EdgeInsets.all(12),child:Column(crossAxisAlignment:CrossAxisAlignment.start,children:[
   Text(t('Trung tâm đồng bộ','Sync center'),style:Theme.of(context).textTheme.titleMedium),
   if(_busy)const LinearProgressIndicator(),
   if(_error!=null)Semantics(liveRegion:true,child:Text(_error!)),
   if(_notice!=null)Semantics(liveRegion:true,child:Text(_notice!)),
   if(page!=null)...[
    if(page.availability!=SyncAvailability.active) Text(page.availability==SyncAvailability.unavailable?t('Bản build chưa hỗ trợ kho quản lý offline.','Managed offline store unavailable in this build.'):t('Kho đang khóa hoặc chưa có quyền offline hợp lệ.','Store locked or missing valid offline lease.')),
    if(page.availability==SyncAvailability.active)...[
     if(!page.canEdit)Text(t('Quyền chỉ đọc.','Read-only lease.')),
     if(page.items.isEmpty)Text(_after==null?t('Hàng chờ trống.','Your queue is empty.'):t('Đã đến cuối danh sách.','End of queue.')),
     for(final item in page.items)Card(child:Column(children:[
      ListTile(leading:Icon(item.needsReview?Icons.warning_amber:Icons.sync),title:Text(label(item.state)),subtitle:Text([
       '${t("Mã thao tác","Operation")} · ${item.id.substring(item.id.length>8?item.id.length-8:0)}',
       if(item.state==SyncQueueState.unknown)t('Tra cứu biên nhận để biết kết quả. Bản chỉnh sẽ không được gửi lần nữa.','Check the receipt to find out what happened. Checking does not resend your edit.')
      ].join('\n'))),
      Wrap(children:[
       TextButton(onPressed:_busy?null:()=>unawaited(_inspect(item)),child:Text(widget.inspect==null?t('Chi tiết','Details'):t('Xem bản chỉnh','Inspect intent'))),
       if(page.canEdit&&item.state==SyncQueueState.queued&&widget.send!=null)TextButton(onPressed:_busy?null:()=>unawaited(_action(item,'send')),child:Text(t('Gửi','Send'))),
       if((item.state==SyncQueueState.unknown||item.state==SyncQueueState.sending)&&widget.recover!=null)FilledButton(onPressed:_busy?null:()=>unawaited(_action(item,'recover')),child:Text(t('Tra cứu biên nhận','Check receipt'))),
       if(page.canEdit&&(item.state==SyncQueueState.conflict||item.state==SyncQueueState.queued)&&widget.discard!=null)TextButton(onPressed:_busy?null:()=>unawaited(_action(item,'discard')),child:Text(t('Hủy bản chỉnh','Discard'))),
      ]),
     ])),
     Wrap(spacing:8,children:[
      if(_history.isNotEmpty)TextButton(onPressed:_busy?null:(){final previous=_history.removeLast();unawaited(_load(previous));},child:Text(t('Trang trước','Previous'))),
      if(page.items.length==25)TextButton(onPressed:_busy?null:(){_history.add(_after);unawaited(_load(page.items.last.id));},child:Text(t('Trang sau','Next'))),
      TextButton(onPressed:_busy?null:()=>unawaited(_lock()),child:Text(t('Khóa kho','Lock store'))),
     ]),
    ],
   ],
   OutlinedButton.icon(onPressed:_busy?null:(){_history.clear();unawaited(_load(null));},icon:const Icon(Icons.refresh),label:Text(t('Kiểm tra trạng thái','Refresh status'))),
  ])));
 }
}
