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
 final _history=<String?>[];
 String? _after;
 String t(String a,String b)=>widget.vi?a:b;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_load(null));}
 @override void dispose(){_epoch++;WidgetsBinding.instance.removeObserver(this);super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){
  _foreground=state==AppLifecycleState.resumed;
  if(!_foreground){_epoch++;if(mounted)setState((){_page=null;_busy=false;_history.clear();_after=null;});}
  else{unawaited(_load(null));}
 }
 Future<void> _load(String? after)async{
  if(_busy||!_foreground)return;
  final epoch=++_epoch;setState((){_busy=true;_error=null;_page=null;});
  try{
   final page=await widget.read(after:after).timeout(const Duration(seconds:15));
   if(!mounted||epoch!=_epoch||!_foreground)return;
   setState((){_page=page;_after=after;if(page.availability!=SyncAvailability.active){_history.clear();_after=null;}});
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_error=t('Không đọc được trạng thái đồng bộ.','Sync status unavailable.'));}
  finally{if(mounted&&epoch==_epoch)setState(()=>_busy=false);}
 }
 Future<void> _lock()async{
  if(_busy)return;
  ++_epoch;setState((){_busy=true;_page=null;_history.clear();_after=null;});
  try{await widget.lock();if(mounted)setState(()=>_page=const SyncQueuePage(SyncAvailability.locked,null,[]));}
  catch(_){if(mounted)setState(()=>_error=t('Chưa xác nhận đóng kho.','Store lock unconfirmed.'));}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _action(SyncQueueItem item,String action)async{
  if(_busy||!_foreground)return;
  final callback=switch(action){'send'=>widget.send,'recover'=>widget.recover,'discard'=>widget.discard,_=>null};
  if(callback==null)return;
  final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(action=='send'?t('Gửi bản chỉnh','Submit edit'):action=='recover'?t('Tra cứu biên nhận','Recover receipt'):t('Hủy bản chỉnh','Discard edit')),content:Text(action=='send'?t('Gửi đúng một thao tác đã lưu. Không tự gửi lại.','Submit the saved intent once, without automatic retry.'):action=='recover'?t('Chỉ tra cứu kết quả đã được máy chủ ký.','Read the server-signed receipt only.'):t('Bản chỉnh chưa gửi hoặc xung đột sẽ được đánh dấu hủy.','Mark a queued or conflicting intent discarded.')),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(t('Hủy','Cancel'))),FilledButton(onPressed:()=>Navigator.pop(d,true),child:Text(t('Xác nhận','Confirm')))]));
  if(yes!=true||!mounted||!_foreground)return;
  setState(()=>_busy=true);
  try{await callback(item.id);}
  catch(_){if(mounted)setState(()=>_error=t('Chưa hoàn tất thao tác; kiểm tra lại trạng thái.','Action incomplete; check its status.'));}
  finally{if(mounted){setState(()=>_busy=false);await _load(null);}}
 }
 Future<void> _inspect(SyncQueueItem item)async{
  if(_busy||widget.inspect==null||!_foreground)return;
  final epoch=_epoch;
  try{
   final v=await widget.inspect!(item.id);
   if(!mounted||epoch!=_epoch||!_foreground)return;
   final raw=const JsonEncoder.withIndent('  ').convert(v['intent']);
   await showDialog<void>(context:context,builder:(d)=>AlertDialog(title:Text(label(item.state)),content:SizedBox(width:440,child:SingleChildScrollView(child:SelectableText(raw))),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(t('Đóng','Close')))]));
  }catch(_){if(mounted)setState(()=>_error=t('Không đọc được bản chỉnh mã hóa.','Encrypted intent unavailable.'));}
 }
 String label(SyncQueueState state)=>switch(state){
  SyncQueueState.queued=>t('Chờ gửi','Queued'),
  SyncQueueState.sending=>t('Đang gửi','Sending'),
  SyncQueueState.unknown=>t('Chưa rõ kết quả · không gửi lại','Unknown outcome · do not retry'),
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
   if(_error!=null)Text(_error!),
   if(page!=null)...[
    Text(switch(page.availability){SyncAvailability.unavailable=>t('Bản build chưa hỗ trợ kho quản lý offline.','Managed offline store unavailable in this build.'),SyncAvailability.locked=>t('Kho đang khóa hoặc chưa có quyền offline hợp lệ.','Store locked or missing valid offline lease.'),SyncAvailability.active=>'Cursor: ${page.cursor}'}),
    if(page.availability==SyncAvailability.active)...[
     Text(page.canEdit?t('Quyền ghi offline được cấp; gửi từng thao tác khi online. Không tự gửi lại giao dịch chưa rõ.','Offline edit lease granted. Submit individual intents online; never replay unknown outcomes.'):t('Quyền chỉ đọc.','Read-only lease.')),
     Text('${page.items.where((e)=>e.needsReview).length} ${t('thao tác cần đối soát trên trang này','items to review on this page')}'),
     for(final item in page.items)Card(child:Column(children:[
      ListTile(dense:true,leading:Icon(item.needsReview?Icons.warning_amber:Icons.sync),title:Text(label(item.state)),subtitle:Text('${item.id}\n${item.source}',maxLines:3,overflow:TextOverflow.ellipsis)),
      Wrap(children:[
       if(widget.inspect!=null)TextButton(onPressed:_busy?null:()=>unawaited(_inspect(item)),child:Text(t('Xem bản chỉnh','Inspect intent'))),
       if(page.canEdit&&item.state==SyncQueueState.queued&&widget.send!=null)TextButton(onPressed:_busy?null:()=>unawaited(_action(item,'send')),child:Text(t('Gửi','Send'))),
       if((item.state==SyncQueueState.unknown||item.state==SyncQueueState.sending)&&widget.recover!=null)TextButton(onPressed:_busy?null:()=>unawaited(_action(item,'recover')),child:Text(t('Tra cứu','Recover'))),
       if(page.canEdit&&(item.state==SyncQueueState.conflict||item.state==SyncQueueState.queued)&&widget.discard!=null)TextButton(onPressed:_busy?null:()=>unawaited(_action(item,'discard')),child:Text(t('Hủy bản chỉnh','Discard'))),
      ]),
     ])),
     Wrap(spacing:8,children:[
      TextButton(onPressed:_busy||_history.isEmpty?null:(){final previous=_history.removeLast();unawaited(_load(previous));},child:Text(t('Trang trước','Previous'))),
      TextButton(onPressed:_busy||page.items.length<25?null:(){_history.add(_after);unawaited(_load(page.items.last.id));},child:Text(t('Trang sau','Next'))),
      TextButton(onPressed:_busy?null:()=>unawaited(_lock()),child:Text(t('Khóa kho','Lock store'))),
     ]),
    ],
   ],
   OutlinedButton.icon(onPressed:_busy?null:(){_history.clear();unawaited(_load(null));},icon:const Icon(Icons.refresh),label:Text(t('Kiểm tra trạng thái','Refresh status'))),
  ])));
 }
}
