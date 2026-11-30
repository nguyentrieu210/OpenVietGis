import 'dart:async';
import 'dart:io';
import 'dart:typed_data';
import 'package:file_picker/file_picker.dart';
import 'package:share_plus/share_plus.dart';
import 'package:path_provider/path_provider.dart';
import 'package:openvietgis_mobile/features/map/native_map.dart';
import 'package:openvietgis_mobile/features/map/offline_raster_page.dart';
import 'package:openvietgis_mobile/features/map/offline_region_page.dart';
import 'package:openvietgis_mobile/features/survey/survey_assets_page.dart';
import 'package:openvietgis_mobile/features/workspace/export_cache.dart';
import 'package:openvietgis_mobile/features/survey/survey_page.dart';
import 'package:openvietgis_mobile/features/survey/vn2000_page.dart';
import 'package:openvietgis_mobile/features/attributes/attribute_page.dart';
import 'package:openvietgis_mobile/features/processing/processing_page.dart';
import 'package:openvietgis_mobile/features/search/search_page.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_ui/openvietgis_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/features/workspace/unified_page.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_session.dart';
import 'package:openvietgis_mobile/features/cloud/cloud_page.dart';
import 'package:openvietgis_mobile/features/plugins/marketplace_page.dart';
import 'package:openvietgis_mobile/features/plugins/local_plugin_page.dart';
import 'package:openvietgis_mobile/features/ai/ai_page.dart';

const offlineStyle = <String,Object>{
  'version':8, 'sources': <String,Object>{},
  'layers':[
    {'id':'background','type':'background','paint':{'background-color':'#e9efed'}}
  ]
};
String tr(bool vi,String vn,String en)=>vi?vn:en;
final controllerProvider=ChangeNotifierProvider<WorkspaceController>((ref){
  final c=WorkspaceController();
  unawaited(c.boot());
  return c;
});
final cloudProvider=ChangeNotifierProvider<CloudSession>((ref)=>CloudSession());
final router=GoRouter(routes:[
  GoRoute(path:'/ai',builder:(context,state)=>const AiPage()),
  GoRoute(path:'/local-plugin',builder:(context,state)=>Consumer(builder:(context,ref,_)=>LocalPluginPage(controller:ref.watch(controllerProvider)))),
  GoRoute(path:'/marketplace',builder:(context,state)=>const MarketplaceRoute()),
  GoRoute(path:'/cloud',builder:(context,state)=>const CloudRoute()),
  GoRoute(path:'/',builder:(context,state)=>const MapPage()),
  GoRoute(path:'/survey-assets',builder:(context,state)=>const SurveyAssetsPage()),
  GoRoute(path:'/offline-region',builder:(context,state)=>const OfflineRegionPage()),
  GoRoute(path:'/offline-raster',builder:(context,state)=>const OfflineRasterPage()),
  GoRoute(path:'/unified',builder:(context,state)=>const UnifiedPage()),
  GoRoute(path:'/workspaces',builder:(context,state)=>const WorkspacePage()),
  GoRoute(path:'/vn2000',builder:(context,state)=>const Vn2000Page()),
  GoRoute(path:'/survey',builder:(context,state)=>const SurveyRoute()),
  GoRoute(path:'/attributes',builder:(context,state)=>const AttributesRoute()),
  GoRoute(path:'/processing',builder:(context,state)=>const ProcessingRoute()),
  GoRoute(path:'/search',builder:(context,state)=>const SearchRoute())
]);
void main(){
  WidgetsFlutterBinding.ensureInitialized();
  unawaited(cleanOldExports());
  runApp(const ProviderScope(child:OpenVietGis()));
}
Future<void> cleanOldExports() async {
  try {
    await pruneExportCache(await getTemporaryDirectory());
  } catch (_) {
    // Cache cleanup must not prevent local workspace startup.
  }
}
class OpenVietGis extends ConsumerWidget {
  const OpenVietGis({super.key});
  @override
  Widget build(BuildContext context,WidgetRef ref){
    final c=ref.watch(controllerProvider);
    final mode=switch(c.themeMode){'light'=>ThemeMode.light,'dark'=>ThemeMode.dark,_=>ThemeMode.system};
    final density=switch(c.density){'compact'=>OvgDensity.compact,'comfortable'=>OvgDensity.comfortable,_=>OvgDensity.touch};
    return MaterialApp.router(title:'OpenVietGIS',theme:ovgNativeTheme(Brightness.light,density:density),darkTheme:ovgNativeTheme(Brightness.dark,density:density),themeMode:mode,routerConfig:router);
  }
}
class MapPage extends ConsumerStatefulWidget {
  const MapPage({super.key});
  @override
  ConsumerState<MapPage> createState()=>_MapPageState();
}
class _MapPageState extends ConsumerState<MapPage> {
  bool _draft=false;
  var _mapKey=GlobalKey<NativeLocalMapState>();
  String? _mapScope;

  @override
  Widget build(BuildContext context) {
    final c=ref.watch(controllerProvider);
    final vi=c.vi;
    // New workspace gets a fresh platform view; never retain a prior scope's map frame.
    if(_mapScope!=c.selected){_mapScope=c.selected;_mapKey=GlobalKey<NativeLocalMapState>();_draft=false;}
    final ready=c.ready&&!c.busy&&!_draft;
    final commands=OvgCommandRegistry(platform:'mobile',documentType:'gis',handlers:{
      'search.open':()=>context.push('/search'),
      'project.open':()=>context.push('/workspaces'),
      'layer.import_geojson':()=>importFile(context,c),
      'layer.export_geojson':()=>exportFile(context,c),
      'view.attributes':()=>context.push('/attributes'),
      'view.layers':()async{await _mapKey.currentState?.showLayers();},
      'survey.gps':()=>context.push('/survey'),
      'workspace.processing':()=>context.push('/processing'),
      'cloud.connect':()=>context.push('/cloud'),
      'workspace.plugins':()=>context.push('/marketplace'),
    });
    String label(String id)=>ovgCommandSpec(id).label(vi);
    VoidCallback? dispatch(String id,bool available)=>commands.enabled(id,state:available)?(){
      unawaited(()async{try{await commands.execute(id,state:available&&!_draft);}catch(_){if(context.mounted){final reason=commands.reasonLabel(id,vi,state:available&&!_draft);ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(reason.isEmpty?tr(vi,'Không thực hiện được lệnh','Command failed'):reason)));}}}());
    }:null;

    Widget action(IconData icon,String label,VoidCallback? run)=>IconButton(
      tooltip:label,onPressed:run,icon:Icon(icon),visualDensity:VisualDensity.compact,
    );
    Widget entry(IconData icon,String title,VoidCallback? run,{String? subtitle})=>ListTile(
      leading:Icon(icon),title:Text(title),subtitle:subtitle==null?null:Text(subtitle),
      enabled:run!=null,onTap:run==null?null:(){Navigator.of(context).pop();run();},
    );
    return PopScope(
      canPop:!_draft,
      child:Scaffold(
        drawerEnableOpenDragGesture:false,
        drawer:Drawer(child:SafeArea(child:ListView(padding:EdgeInsets.zero,children:[
          ListTile(title:const Text('OpenVietGIS'),subtitle:Text(tr(vi,'Khảo sát hiện trường','Field survey'))),
          const Divider(),
          entry(Icons.folder_open,label('project.open'),dispatch('project.open',!_draft)),
          entry(Icons.map_outlined,tr(vi,'Kho bản đồ ngoại tuyến','Offline map library'),ready?()=>context.push('/offline-raster'):null),
          entry(Icons.download,tr(vi,'Tải vùng bản đồ offline','Download offline map region'),ready?()=>context.push('/offline-region'):null),
          entry(Icons.storage,tr(vi,'Kho dữ liệu Unified','Unified Store'),ready?()=>context.push('/unified'):null,subtitle:tr(vi,'Thử nghiệm','Experimental')),
          entry(Icons.file_open,label('layer.import_geojson'),dispatch('layer.import_geojson',ready)),
          entry(Icons.table_rows,tr(vi,'Nhập CSV tọa độ','Import CSV coordinates'),ready?()=>unawaited(importCsvFile(context,c)):null),
          entry(Icons.share,label('layer.export_geojson'),dispatch('layer.export_geojson',ready)),
          entry(Icons.table_chart,label('view.attributes'),dispatch('view.attributes',ready)),
          entry(Icons.gps_fixed,label('survey.gps'),dispatch('survey.gps',ready)),
          entry(Icons.public,tr(vi,'VN-2000 / chuyển múi chiếu','VN-2000 projection'),ready?()=>context.push('/vn2000'):null),
          entry(Icons.view_in_ar,tr(vi,'CAD / Point Cloud 3D','CAD / Point Cloud 3D'),_draft?null:()=>context.push('/survey-assets')),
          entry(Icons.account_tree,label('workspace.processing'),dispatch('workspace.processing',ready)),
          entry(Icons.cloud,label('cloud.connect'),dispatch('cloud.connect',!_draft)),
          entry(Icons.extension,label('workspace.plugins'),dispatch('workspace.plugins',!_draft),subtitle:tr(vi,'Danh mục tương thích · chỉ đọc','Compatible catalog · read only')),
          entry(Icons.extension_outlined,tr(vi,'Plugin local ký số','Signed local plugins'),ready?()=>context.push('/local-plugin'):null),
          entry(Icons.auto_awesome,tr(vi,'AI Cloud','AI Cloud'),_draft?null:()=>context.push('/ai')),
          const Divider(),
          entry(Icons.language,tr(vi,'Đổi ngôn ngữ','Change language'),_draft?null:()=>unawaited(c.toggleLanguage())),
          ListTile(leading:const Icon(Icons.contrast),title:Text(tr(vi,'Giao diện','Appearance')),trailing:DropdownButton<String>(value:c.themeMode,onChanged:_draft?null:(v){if(v!=null)unawaited(c.setThemeMode(v));},items:[DropdownMenuItem(value:'system',child:Text(tr(vi,'Hệ thống','System'))),DropdownMenuItem(value:'light',child:Text(tr(vi,'Sáng','Light'))),DropdownMenuItem(value:'dark',child:Text(tr(vi,'Tối','Dark')))])),
          ListTile(leading:const Icon(Icons.density_medium),title:Text(tr(vi,'Mật độ','Density')),trailing:DropdownButton<String>(value:c.density,onChanged:_draft?null:(v){if(v!=null)unawaited(c.setDensity(v));},items:[DropdownMenuItem(value:'compact',child:Text(tr(vi,'Gọn','Compact'))),DropdownMenuItem(value:'comfortable',child:Text(tr(vi,'Thoáng','Comfortable'))),DropdownMenuItem(value:'touch',child:Text(tr(vi,'Cảm ứng','Touch')))])),
        ]))),
        body:Stack(children:[
          Positioned.fill(child:NativeLocalMap(
            key:_mapKey,controller:c,
            onSurvey:dispatch('survey.gps',ready),
            onDraftChanged:(value){if(mounted)setState(()=>_draft=value);},
          )),
          Positioned(top:8,left:8,right:8,child:SafeArea(bottom:false,child:Builder(builder:(shell)=>Align(
            alignment:Alignment.topCenter,
            child:Card(margin:EdgeInsets.zero,child:Row(mainAxisSize:MainAxisSize.min,children:[
              action(Icons.menu,tr(vi,'Menu chính','Main menu'),_draft?null:()=>Scaffold.of(shell).openDrawer()),
              action(Icons.camera_alt_outlined,tr(vi,'Ảnh khảo sát trong Unified','Survey photos in Unified'),ready?()async{
                final ok=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(
                  title:Text(tr(vi,'Ảnh khảo sát','Survey photos')),
                  content:Text(tr(vi,'Camera mã hóa hiện hỗ trợ dự án Unified. Mở dự án, chọn lớp và đối tượng trên bản đồ để chụp ảnh. Dữ liệu GeoPackage hiện tại không tự chuyển đổi.','Encrypted camera currently supports Unified projects. Open a project, layer and feature on the map to capture a photo. Current GeoPackage data is not automatically converted.')),
                  actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(tr(vi,'Hủy','Cancel'))),FilledButton(onPressed:()=>Navigator.pop(d,true),child:Text(tr(vi,'Mở Unified','Open Unified')))],
                ));
                if(ok==true&&context.mounted)context.push('/unified');
              }:null),
              action(Icons.search,label('search.open'),dispatch('search.open',ready)),
              action(Icons.layers_outlined,label('view.layers'),dispatch('view.layers',!_draft)),
              action(Icons.more_vert,tr(vi,'Tùy chọn','Options'),_draft?null:()=>Scaffold.of(shell).openDrawer()),
            ])),
          )))),
          if(c.busy)const Positioned(top:0,left:0,right:0,child:SafeArea(bottom:false,child:LinearProgressIndicator())),
        ]),
      ),
    );
  }
}
class WorkspacePage extends ConsumerWidget{
  const WorkspacePage({super.key});
  @override
  Widget build(BuildContext context,WidgetRef ref){
    final c=ref.watch(controllerProvider);final vi=c.vi;
    return Scaffold(
      appBar:AppBar(title:Text(tr(vi,'Không gian local','Local workspaces'))),
      body:Column(children:[
        if(c.busy)const LinearProgressIndicator(),
        if(c.error!=null) Padding(padding:const EdgeInsets.all(16),child:Text(tr(vi,'Kho local không sẵn sàng. Dữ liệu hiện hữu không bị xóa.','Local storage unavailable. Existing data is not deleted.'))),
        Expanded(child:ListView.builder(itemCount:c.ids.length,itemBuilder:(context,index){
          final id=c.ids[index];
          return ListTile(leading:Icon(c.selected==id?Icons.check_circle:Icons.folder_open),title:Text(id),subtitle:const Text('GeoPackage • Local'),enabled:!c.busy,onTap:()=>c.select(id));
        })),
      ]),
      floatingActionButton:FloatingActionButton.extended(onPressed:c.busy||!c.ready?null:c.create,icon:const Icon(Icons.add),label:Text(tr(vi,'Tạo kho local','Create workspace'))),
    );
  }
}

Future<void> importFile(BuildContext context,WorkspaceController c)async{
  final vi=c.vi;final workspace=c.selected;
  try{
    final selected=await FilePicker.platform.pickFiles(type:FileType.custom,allowedExtensions:['geojson','json'],withData:false);
    if(selected==null)return;
    final item=selected.files.single;
    if(item.path==null||item.size>16*1024*1024)throw StateError('INPUT_LIMIT');
    final f=File(item.path!);
    if(await f.length()>16*1024*1024)throw StateError('INPUT_LIMIT');
    if(!context.mounted)return;
    final confirm=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(
      title:Text(tr(vi,'Nhập bản sao vào kho local','Import a local copy')),
      content:Text(tr(vi,'Chỉ hỗ trợ GeoJSON WGS84 XY, thuộc tính JSON và ID UUID (hoặc không ID). CRS khác, Z/M hoặc ID khác sẽ bị từ chối.','Only WGS84 XY, JSON attributes and UUID or absent IDs. Other CRS, Z/M or incompatible IDs are rejected.')),
      actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(tr(vi,'Hủy','Cancel'))),TextButton(onPressed:()=>Navigator.pop(d,true),child:Text(tr(vi,'Nhập','Import')))]));
    if(confirm!=true)return;
    final bytes=await f.openRead().fold<List<int>>([], (all,chunk){
      if(all.length+chunk.length>16*1024*1024)throw StateError('INPUT_LIMIT');
      return all..addAll(chunk);
    });
    if(c.selected!=workspace)throw StateError('WORKSPACE_CHANGED');
    final n=await c.importGeojson(Uint8List.fromList(bytes));
    if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(tr(vi,'Đã nhập $n đối tượng','Imported $n features'))));
  }catch(_){if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(tr(vi,'Không thể nhập. Không ghi một phần dữ liệu.','Import failed. No partial writes.'))));}
}
Future<void> importCsvFile(BuildContext context,WorkspaceController c)async{
  final vi=c.vi,scope=c.selected;
  final x=TextEditingController(text:'longitude'),y=TextEditingController(text:'latitude'),epsg=TextEditingController(text:'4326');
  var delimiter=44;
  final form=GlobalKey<FormState>();
  try{
    final pick=await FilePicker.platform.pickFiles(type:FileType.custom,allowedExtensions:['csv','txt'],withData:false);
    if(pick==null||!context.mounted)return;
    final item=pick.files.single;
    if(item.path==null||item.size>16*1024*1024)throw StateError('INPUT_LIMIT');
    final confirmed=await showDialog<bool>(context:context,builder:(d)=>StatefulBuilder(builder:(context,refresh)=>AlertDialog(
      title:Text(tr(vi,'Nhập bảng tọa độ CSV','Import coordinate CSV')),
      content:Form(key:form,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
        Text(tr(vi,'Chọn đúng tên cột và CRS nguồn. Dữ liệu được nhập vào kho local bằng Rust.','Enter exact column names and source CRS. Native Rust imports into the local store.')),
        TextFormField(controller:x,decoration:const InputDecoration(labelText:'X / longitude'),validator:(v)=>v==null||v.trim().isEmpty?tr(vi,'Bắt buộc','Required'):null),
        TextFormField(controller:y,decoration:const InputDecoration(labelText:'Y / latitude'),validator:(v)=>v==null||v.trim().isEmpty||v.trim()==x.text.trim()?tr(vi,'Cột Y phải khác X','Y must differ from X'):null),
        TextFormField(controller:epsg,keyboardType:TextInputType.number,decoration:const InputDecoration(labelText:'EPSG nguồn / Source EPSG'),validator:(v){final n=int.tryParse(v??'');return n==null||n<1||n>2147483647?tr(vi,'EPSG không hợp lệ','Invalid EPSG'):null;}),
        DropdownButton<int>(value:delimiter,isExpanded:true,items:const [DropdownMenuItem(value:44,child:Text('Comma (,)')),DropdownMenuItem(value:59,child:Text('Semicolon (;)')),DropdownMenuItem(value:9,child:Text('Tab'))],onChanged:(v){if(v!=null)refresh(()=>delimiter=v);}),
      ]))),
      actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(tr(vi,'Hủy','Cancel'))),FilledButton(onPressed:(){if(form.currentState!.validate())Navigator.pop(d,true);},child:Text(tr(vi,'Nhập','Import')))],
    )));
    if(confirmed!=true||!context.mounted)return;
    final bytes=await File(item.path!).openRead().fold<List<int>>([], (all,chunk){
      if(all.length+chunk.length>16*1024*1024)throw StateError('INPUT_LIMIT');
      return all..addAll(chunk);
    });
    if(c.selected!=scope||c.busy)throw StateError('WORKSPACE_CHANGED');
    final n=await c.importCsv(Uint8List.fromList(bytes),x:x.text.trim(),y:y.text.trim(),epsg:int.parse(epsg.text),delimiter:delimiter);
    if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(tr(vi,'Đã nhập $n đối tượng','Imported $n features'))));
  }catch(_){if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(tr(vi,'Nhập CSV thất bại. Kiểm tra cột, CRS và định dạng.','CSV import failed. Check columns, CRS and format.'))));}
  finally{x.dispose();y.dispose();epsg.dispose();}
}
Future<void> exportFile(BuildContext context,WorkspaceController c)async{
  final vi=c.vi;final workspace=c.selected;
  try{
    final confirm=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(
      title:Text(tr(vi,'Chia sẻ dữ liệu local','Share local data')),
      content:Text(tr(vi,'Xuất bản sao GeoJSON WGS84 XY. Không mang theo lịch sử sửa đổi hoặc quy tắc hệ thống.','Export WGS84 XY GeoJSON copy. Edit history and system rules are not exported.')),
      actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(tr(vi,'Hủy','Cancel'))),TextButton(onPressed:()=>Navigator.pop(d,true),child:Text(tr(vi,'Xuất','Export')))]));
    if(confirm!=true)return;
    if(c.selected!=workspace)throw StateError('WORKSPACE_CHANGED');
    final json=await c.exportGeojson();
    final f=await stageGeojsonExport(await getTemporaryDirectory(),json);
    // Share is explicit; platform-specific recipient copies are outside app ownership.
    await Share.shareXFiles([XFile(f.path,mimeType:'application/geo+json')]);
  }catch(_){if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(tr(vi,'Không thể xuất bộ dữ liệu này','Unable to export this dataset'))));}
  // A share target may still be reading. Prune app-owned cache on a later launch.
}

class SurveyRoute extends ConsumerWidget{
 const SurveyRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>SurveyPage(controller:ref.watch(controllerProvider));
}
class AttributesRoute extends ConsumerWidget{
 const AttributesRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>AttributePage(controller:ref.watch(controllerProvider));
}

class ProcessingRoute extends ConsumerWidget{
 const ProcessingRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>ProcessingPage(controller:ref.watch(controllerProvider));
}
class SearchRoute extends ConsumerWidget{
 const SearchRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>SearchPage(controller:ref.watch(controllerProvider));
}

class CloudRoute extends ConsumerWidget{
 const CloudRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>CloudPage(session:ref.watch(cloudProvider),vi:ref.watch(controllerProvider).vi);
}

class MarketplaceRoute extends ConsumerWidget{
 const MarketplaceRoute({super.key});
 @override Widget build(BuildContext context,WidgetRef ref)=>MarketplacePage(session:ref.watch(cloudProvider));
}
