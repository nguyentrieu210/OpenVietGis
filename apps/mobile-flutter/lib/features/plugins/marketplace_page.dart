import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:http/http.dart' as http;
import 'package:material_ui/material_ui.dart';
import 'package:go_router/go_router.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_session.dart';
import 'package:openvietgis_mobile/features/plugins/plugin_inventory.dart';

/// Public metadata only; a compatible release does not grant install or runtime authority.
Future<Map<String,dynamic>> fetchPluginPage(http.Client client,Uri origin,{required String host,required String query,int offset=0,String? snapshot})async{
 if(!['android','ios'].contains(host)||query.runes.length>200||offset<0||offset>1000)throw ArgumentError('INVALID_SEARCH');
 final uri=cloudOrigin(origin.toString()).replace(path:'/api/v1/marketplace/v2/search',queryParameters:{
  'host':host,'api':'1.0.0','q':query,'offset':'$offset','limit':'25','snapshot':?snapshot,
 });
 final request=http.Request('GET',uri)..followRedirects=false..headers['accept']='application/json';
 final res=await client.send(request).timeout(const Duration(seconds:10));
 if(res.statusCode!=200||!(res.headers['content-type']??'').toLowerCase().startsWith('application/json')){
  await res.stream.listen((_){}).cancel();
  throw StateError(res.statusCode==409?'CATALOG_CHANGED':'CATALOG_UNAVAILABLE');
 }
 final bytes=<int>[];
 await for(final chunk in res.stream.timeout(const Duration(seconds:10))){
  if(bytes.length+chunk.length>1024*1024)throw StateError('CATALOG_LIMIT');
  bytes.addAll(chunk);
 }
 final data=jsonDecode(utf8.decode(bytes)) as Map<String,dynamic>;
 final rows=data['items'],total=data['total'],next=data['next_offset'],id=data['snapshot'];
 if(rows is! List||rows.length>25||total is! int||total<0||total>1000||id is! String||id.length>128||id.isEmpty||(snapshot!=null&&snapshot!=id)||next!=null&&(next is! int||next<=offset||next>total))throw StateError('INVALID_CATALOG');
 for(final row in rows){
  if(row is! Map||row['envelope'] is! Map)throw StateError('INVALID_RELEASE');
  final e=row['envelope'] as Map;
  if(e['extension_key'] is! String||e['version'] is! String||e['publisher_id'] is! String||e['platforms'] is! List||!(e['platforms'] as List).contains(host)||e['permissions'] is! List)throw StateError('INVALID_RELEASE');
 }
 return data;
}

class MarketplacePage extends StatefulWidget{
 final CloudSession session;
 const MarketplacePage({super.key,required this.session});
 @override State<MarketplacePage> createState()=>_MarketplacePageState();
}
class _MarketplacePageState extends State<MarketplacePage>{
 final _query=TextEditingController();
 http.Client? _client;
 List<Map<String,dynamic>> _rows=[];
 String? _snapshot,_error,_origin;
 int? _next;
 int _total=0,_epoch=0;
 bool _busy=false,_searched=false,_inventoryBusy=false;
 PluginInventory? _inventory;
 String? _inventoryError;
 int _inventoryEpoch=0;
 String get _host=>Platform.isIOS?'ios':'android';
 bool get _supported=>Platform.isAndroid||Platform.isIOS;
 @override void initState(){super.initState();widget.session.addListener(_sessionChanged);}
 @override void dispose(){_epoch++;_inventoryEpoch++;_client?.close();widget.session.removeListener(_sessionChanged);_query.dispose();super.dispose();}
 void _sessionChanged(){
  if(!mounted)return;
  _inventoryEpoch++;
  setState((){_inventory=null;_inventoryBusy=false;_inventoryError=null;});
  if(_origin!=widget.session.health?.origin.toString()){
   _epoch++;_client?.close();_client=null;
   setState((){_rows=[];_snapshot=null;_next=null;_total=0;_searched=false;_busy=false;_error=null;_origin=null;});
  }
 }
 Future<void> _loadInventory()async{
  if(!widget.session.authenticated||_inventoryBusy)return;
  final client=widget.session.managed,epoch=++_inventoryEpoch;
  setState((){_inventoryBusy=true;_inventory=null;_inventoryError=null;});
  try{
   final inventory=await PluginInventory.load(client);
   if(!mounted||epoch!=_inventoryEpoch||!widget.session.authenticated||!identical(client,widget.session.managed))return;
   setState(()=>_inventory=inventory);
  }catch(_){if(mounted&&epoch==_inventoryEpoch)setState(()=>_inventoryError='Không đọc được danh sách plugin theo quyền hiện tại.');}
  finally{if(mounted&&epoch==_inventoryEpoch)setState(()=>_inventoryBusy=false);}
 }
 Widget _inventoryPanel(){
  final inventory=_inventory;
  return ExpansionTile(title:const Text('Plugin của tổ chức và dự án'),children:[
   if(!widget.session.authenticated)const ListTile(title:Text('Chưa xác thực Mobile'),subtitle:Text('Danh sách đăng ký và kích hoạt chỉ đọc qua phiên người dùng đã được cấp quyền.')),
   OutlinedButton(onPressed:!widget.session.authenticated||_inventoryBusy?null:()=>unawaited(_loadInventory()),child:const Text('Đọc trạng thái từ máy chủ')),
   if(_inventoryBusy)const LinearProgressIndicator(),
   if(_inventoryError!=null)Text(_inventoryError!),
   if(inventory!=null)...[
    Text('${inventory.manifests.length} manifest đăng ký · ${inventory.activations.length} kích hoạt dự án'),
    for(final a in inventory.activations)ListTile(
     title:Text(a['extension_key'].toString()),
     subtitle:Text('v${a['manifest_version']??'—'} · ${a['status']} · revision ${a['revision']}'),
     trailing:const Icon(Icons.lock_outline),
    ),
    const Text('Trạng thái kích hoạt trên máy chủ không cấp quyền thực thi plugin trên Mobile.'),
   ],
  ]);
 }
 Future<void> _search({bool more=false})async{
  final origin=widget.session.health?.origin;
  if(origin==null||_busy||!_supported||more&&_next==null)return;
  final epoch=++_epoch,client=http.Client();_client=client;
  final q=_query.text.trim(),offset=more?_next!:0,snapshot=more?_snapshot:null;
  setState((){_busy=true;_error=null;_origin=origin.toString();if(!more){_rows=[];_next=null;_snapshot=null;_total=0;_searched=false;}});
  try{
   final data=await fetchPluginPage(client,origin,host:_host,query:q,offset:offset,snapshot:snapshot).timeout(const Duration(seconds:20));
   if(!mounted||epoch!=_epoch||widget.session.health?.origin!=origin)return;
   setState((){_rows.addAll((data['items'] as List).cast<Map<String,dynamic>>());_snapshot=data['snapshot'] as String;_next=data['next_offset'] as int?;_total=data['total'] as int;_searched=true;});
  }catch(e){if(mounted&&epoch==_epoch)setState(()=>_error=e.toString().contains('CATALOG_CHANGED')?'Danh mục đã thay đổi. Tìm kiếm lại từ đầu.':'Không tải được danh mục plugin từ máy chủ.');}
  finally{client.close();if(mounted&&epoch==_epoch)setState((){_client=null;_busy=false;});}
 }
 @override Widget build(BuildContext context){
  final origin=widget.session.health?.origin;
  return Scaffold(appBar:AppBar(title:const Text('Chợ ứng dụng')),body:ListView(padding:const EdgeInsets.all(16),children:[
   if(origin==null)ListTile(leading:const Icon(Icons.cloud_outlined),title:const Text('Kết nối để xem danh mục'),subtitle:const Text('Chọn máy chủ OpenVietGIS của tổ chức.'),trailing:const Icon(Icons.chevron_right),onTap:()=>context.push('/cloud')),
   ListTile(leading:const Icon(Icons.extension_outlined),title:const Text('Mở plugin cục bộ'),subtitle:const Text('Dùng gói ký số đã được phê duyệt trong dự án trên máy.'),trailing:const Icon(Icons.chevron_right),onTap:()=>context.push('/local-plugin')),
   if(origin!=null)Text('Máy chủ: $origin · $_host'),
   _inventoryPanel(),
   TextField(controller:_query,enabled:!_busy,maxLength:200,textInputAction:TextInputAction.search,
    decoration:const InputDecoration(labelText:'Tìm plugin',hintText:'Tên plugin, nhà phát hành, phiên bản'),
    onSubmitted:(_)=>unawaited(_search()),onChanged:(_){setState((){_next=null;_rows=[];_searched=false;_error=null;});}),
   FilledButton.icon(onPressed:origin==null||_busy||!_supported?null:()=>unawaited(_search()),icon:const Icon(Icons.search),label:const Text('Tìm bản phát hành tương thích')),
   if(_busy)const LinearProgressIndicator(),
   if(_error!=null)Text(_error!),
   if(_searched)Text('Đã tải ${_rows.length}/$_total bản phát hành'),
   if(_searched&&_rows.isEmpty)const Text('Không có bản phát hành phù hợp trong danh mục máy chủ.'),
   for(final row in _rows)Card(child:ExpansionTile(
    title:Text((row['display_name']??(row['envelope'] as Map)['extension_key']).toString(),maxLines:2,overflow:TextOverflow.ellipsis),
    subtitle:Text('${row['publisher_name']??(row['envelope'] as Map)['publisher_id']} · v${(row['envelope'] as Map)['version']}'),
    children:[
     ListTile(title:const Text('Nền tảng tương thích'),subtitle:Text(((row['envelope'] as Map)['platforms'] as List).join(' · '))),
     ListTile(title:const Text('Quyền yêu cầu'),subtitle:Text(((row['envelope'] as Map)['permissions'] as List).isEmpty?'Không khai báo quyền':((row['envelope'] as Map)['permissions'] as List).join('\n'))),
     ListTile(title:const Text('Giấy phép'),subtitle:Text(row['license_required']==true?'Yêu cầu quyền sử dụng':'Không báo yêu cầu giấy phép')),
     ListTile(title:const Text('Digest bản phát hành'),subtitle:SelectableText(row['release_digest'].toString())),
     if(_inventory!=null)ListTile(title:const Text('Trạng thái trong dự án'),subtitle:Text(_inventory!.forRelease((row['envelope'] as Map)['extension_key'] as String,(row['envelope'] as Map)['version'] as String).map((a)=>a['status'].toString()).join(', ').isEmpty?'Không có kích hoạt phiên bản này':_inventory!.forRelease((row['envelope'] as Map)['extension_key'] as String,(row['envelope'] as Map)['version'] as String).map((a)=>a['status'].toString()).join(', '))),
     const ListTile(title:Text('Cài đặt / kích hoạt'),subtitle:Text('Chưa mở: cần xác thực Mobile, trust roots và runtime được nghiệm thu.')),
    ],
   )),
   if(_next!=null)OutlinedButton(onPressed:_busy?null:()=>unawaited(_search(more:true)),child:const Text('Tải thêm')),
  ]));
 }
}
