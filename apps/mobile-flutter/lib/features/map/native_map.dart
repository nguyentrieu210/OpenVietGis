import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'package:material_ui/material_ui.dart';
import 'package:maplibre_gl/maplibre_gl.dart';
import 'package:geolocator/geolocator.dart';
import 'package:path_provider/path_provider.dart';
import 'package:openvietgis_mobile/features/map/local_tile_server.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/features/survey/survey_form.dart';
import 'package:openvietgis_mobile/features/survey/save_waypoint.dart';
import 'package:openvietgis_mobile/features/survey/photo_reference_form.dart';
import 'package:openvietgis_mobile/features/map/geometry_draft.dart';
import 'package:openvietgis_mobile/features/map/survey_gps_panel.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

const _source='local';
const _empty=<String,dynamic>{'type':'FeatureCollection','features':[]};
const _style=<String,Object>{
  'version':8,
  'sources':{'local':{'type':'geojson','data':_empty},'draft':{'type':'geojson','data':_empty},'gps':{'type':'geojson','data':_empty}},
  'layers':[
    {'id':'background','type':'background','paint':{'background-color':'#e9efed'}},
    {'id':'local-fill','type':'fill','source':'local','filter':['==',['geometry-type'],'Polygon'],'paint':{'fill-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#278876'],'fill-opacity':0.5}},
    {'id':'local-line','type':'line','source':'local','filter':['in',['geometry-type'],['literal',['LineString','Polygon']]],'paint':{'line-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#00695c'],'line-width':2}},
    {'id':'draft-line','type':'line','source':'draft','filter':['==',['geometry-type'],'LineString'],'paint':{'line-color':'#e65100','line-width':3}},
    {'id':'draft-point','type':'circle','source':'draft','filter':['==',['geometry-type'],'Point'],'paint':{'circle-color':['case',['boolean',['get','chosen'],false],'#1976d2','#e65100'],'circle-radius':['case',['boolean',['get','chosen'],false],8,5]}},
    {'id':'gps-guide','type':'line','source':'gps','filter':['==',['get','kind'],'guide'],'paint':{'line-color':'#1565c0','line-width':2,'line-dasharray':[2,2]}},
    {'id':'gps-fix','type':'circle','source':'gps','filter':['==',['get','kind'],'fix'],'paint':{'circle-color':'#1976d2','circle-radius':8,'circle-stroke-color':'#ffffff','circle-stroke-width':2}},
    {'id':'gps-destination','type':'circle','source':'gps','filter':['==',['get','kind'],'destination'],'paint':{'circle-color':'#d84315','circle-radius':8,'circle-stroke-color':'#ffffff','circle-stroke-width':2}},
    {'id':'local-point','type':'circle','source':'local','filter':['==',['geometry-type'],'Point'],'paint':{'circle-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#00695c'],'circle-radius':6}},
  ]
};
class NativeLocalMap extends StatefulWidget{
  final WorkspaceController controller;
  final ValueChanged<bool>? onDraftChanged;
  final VoidCallback? onSurvey;
  const NativeLocalMap({super.key,required this.controller,this.onDraftChanged,this.onSurvey});
  @override NativeLocalMapState createState()=>NativeLocalMapState();
}
class NativeLocalMapState extends State<NativeLocalMap> with WidgetsBindingObserver{
  MapLibreMapController? _map;
  CameraPosition? _camera;
  String _basemap='offline';
  String _customTiles='',_customAttribution='';
  String? _rasterId;
  NativeRasterArchive? _rasterArchive;
  LocalTileServer? _rasterServer;
  Map<String,dynamic>? _rasterMeta;
  bool _rasterBusy=false;
  int _rasterEpoch=0;
  double _opacity=1,_pointSize=6,_lineWidth=2;
  String _symbolColor='#00695c';
  bool _showPoints=true,_showLines=true,_showPolygons=true;
  String? _filterField,_filterValue,_labelField,_categoryField;
  final List<({double x,double y,String text})> _screenLabels=[];
  int _labelEpoch=0;
  double _labelSize=12;
  static const _palette=['#00695c','#1565c0','#c62828','#ef6c00','#6a1b9a','#455a64'];
  int _styleEpoch=0;
  CameraPosition? _restoreCamera;
  Position? _fix;
  LatLng? _destination;
  bool _locating=false;
  String? _gpsError;
  int _locationEpoch=0;
  bool _loaded=false,_visible=true,_running=false,_pending=false,_truncated=false,_failed=false,_foreground=true;
  int _epoch=0,_seen=-1,_focusSeen=-1;
  String? _scope,_selected,_drawing;
  final List<LatLng> _vertices=[];
  String? _replaceId,_replaceRevision;
  int _vertexIndex=0,_partIndex=0;
  GeometryDraft? _structured;
  void _savePart(){final d=_structured;if(d!=null)d.paths[_partIndex]=_vertices.map((p)=>[p.longitude,p.latitude]).toList();}
  void _changePart(int index){
    final d=_structured;if(d==null||index<0||index>=d.paths.length)return;
    _savePart();setState((){_partIndex=index;_vertexIndex=0;_insertVertex=false;_vertices..clear()..addAll(d.paths[index].map((p)=>LatLng(p[1],p[0])));});
    unawaited(_preview());
  }
  int get _totalVertices=>_structured==null?_vertices.length:_structured!.vertexCount-_structured!.paths[_partIndex].length+_vertices.length;
  bool get _canInsert=>_structured?.type!='Point'&&_totalVertices<4095;
  int get _minimumVertices=>_structured?.minimum??(_drawing=='polygon'?3:_drawing=='line'?2:1);
  bool _insertVertex=false;
  Map<String,dynamic>? _measurement;
  String? _measureError;
  int _measureEpoch=0;
  bool _snapping=true,_editingBusy=false;
  int _draftEpoch=0;
  Timer? _timer,_fixExpiry,_saveTimer;
  String? _preferenceScope;
  @override void initState(){super.initState();_preferenceScope=widget.controller.selected;_restorePreferences();WidgetsBinding.instance.addObserver(this);widget.controller.addListener(_changed);}
  @override void dispose(){_epoch++;_locationEpoch++;_rasterEpoch++;unawaited(_releaseRaster());_timer?.cancel();_fixExpiry?.cancel();_saveTimer?.cancel();_persistPreferences();widget.controller.removeListener(_changed);WidgetsBinding.instance.removeObserver(this);super.dispose();}
  @override void didChangeAppLifecycleState(AppLifecycleState state){
    _foreground=state==AppLifecycleState.resumed;_epoch++;
    if(_foreground){_schedule();if(_basemap=='pmtiles'&&_rasterId!=null&&_rasterServer==null)unawaited(_resumeRaster());}else{_rasterEpoch++;if(_basemap=='pmtiles'){unawaited(_releaseRaster());}_timer?.cancel();_locationEpoch++;if(mounted)setState((){_fix=null;_locating=false;});if(_loaded)unawaited(_gpsMarker().catchError((Object _){}));}
  }
  void _applyFocus(){
    final c=widget.controller,p=widget.controller.focusPoint,map=_map;
    if(_focusSeen==c.focusEpoch||map==null||!_loaded||p==null)return;
    _focusSeen=c.focusEpoch;
    unawaited(map.animateCamera(CameraUpdate.newLatLngZoom(LatLng(p[1],p[0]),16)).then<void>((_){}).catchError((Object _){}));
  }
  void _changed(){
    final c=widget.controller;
    _applyFocus();
    if(_scope==c.selected&&_seen==c.dataEpoch)return;
    _scope=c.selected;_seen=c.dataEpoch;_selected=null;_epoch++;
    _schedule();
  }
  void _schedule(){
    _epoch++;_timer?.cancel();
    if(!_loaded||!_foreground)return;
    _timer=Timer(const Duration(milliseconds:120),(){_pending=true;unawaited(_drain());});
  }
  Future<void> _drain()async{
    if(_running)return;_running=true;
    try{
      while(mounted&&_pending&&_loaded&&_foreground){
        _pending=false;final epoch=_epoch;final map=_map;if(map==null)break;
        try{
          // A new workspace gets a new platform view. Hide explicitly, otherwise retain the previous same-scope frame.
          if(!_visible||!widget.controller.ready){await map.setGeoJsonSource(_source,_empty);if(mounted)setState(()=>_screenLabels.clear());continue;}
          if(widget.controller.busy)continue;
          final bounds=await map.getVisibleRegion();
          if(bounds.southwest.longitude>bounds.northeast.longitude){await map.setGeoJsonSource(_source,_empty);if(mounted)setState(()=>_truncated=true);continue;}
          final field=_filterField,value=_filterValue;
          final styled=_labelField!=null||_categoryField!=null||field!=null;
          final raw=styled?await widget.controller.local.viewportStyled(west:bounds.southwest.longitude,south:bounds.southwest.latitude,east:bounds.northeast.longitude,north:bounds.northeast.latitude,filterField:field,filterJson:value,label:_labelField,category:_categoryField):await widget.controller.viewport(bounds.southwest.longitude,bounds.southwest.latitude,bounds.northeast.longitude,bounds.northeast.latitude);
          if(!mounted||epoch!=_epoch)continue;
          final v=jsonDecode(raw) as Map<String,dynamic>;
          final data=v['data'] as Map<String,dynamic>;
          await map.setGeoJsonSource(_source,data);
          if(mounted&&epoch==_epoch)await _placeLabels(map,data,epoch);
          if(!mounted||epoch!=_epoch)continue;
          if(_selected!=null)await map.setFeatureState(_source,_selected!,{'selected':true});
          if(mounted&&epoch==_epoch)setState((){_truncated=v['truncated']==true;_failed=false;});
        }catch(_){if(mounted&&epoch==_epoch)setState(()=>_failed=true);}
      }
    }finally{_running=false;}
  }
  Future<void> _placeLabels(MapLibreMapController map,Map<String,dynamic> data,int epoch)async{
    final generation=++_labelEpoch;
    if(_labelField==null||!_showPoints){if(mounted)setState(()=>_screenLabels.clear());return;}
    final positions=<LatLng>[],texts=<String>[];
    for(final feature in (data['features'] as List).take(512)){
      final geometry=feature['geometry'] as Map,props=feature['properties'] as Map;
      final label=props['display_label'];
      if(label is! String||label.isEmpty||geometry['type']!='Point')continue;
      final xy=geometry['coordinates'] as List;
      positions.add(LatLng((xy[1] as num).toDouble(),(xy[0] as num).toDouble()));
      texts.add(label);
      if(positions.length>=80)break;
    }
    if(positions.isEmpty){if(mounted)setState(()=>_screenLabels.clear());return;}
    final projected=await map.toScreenLocationBatch(positions);
    if(!mounted||epoch!=_epoch||generation!=_labelEpoch||map!=_map)return;
    final size=context.size;
    if(size==null)return;
    final labels=<({double x,double y,String text})>[];
    final occupied=<Rect>[];
    for(var i=0;i<projected.length&&i<texts.length;i++){
      final x=projected[i].x.toDouble()+8,y=projected[i].y.toDouble()-18;
      if(!x.isFinite||!y.isFinite||x<0||y<0||x+120>size.width||y+26>size.height)continue;
      final rect=Rect.fromLTWH(x,y,120,26);
      if(occupied.any((other)=>other.overlaps(rect)))continue;
      occupied.add(rect);labels.add((x:x,y:y,text:texts[i]));
    }
    setState(()=>_screenLabels..clear()..addAll(labels));
  }
  void _hideLabels(){
    _labelEpoch++;
    if(mounted&&_screenLabels.isNotEmpty)setState(()=>_screenLabels.clear());
  }
  Future<void> _tap(dynamic point)async{
    final map=_map;final epoch=_epoch;if(map==null||!_visible||!_loaded)return;
    try{
      final layers=[if(_showPolygons)'local-fill',if(_showLines||_showPolygons)'local-line',if(_showPoints)'local-point'];
      if(layers.isEmpty)return;
      final hits=await map.queryRenderedFeatures(point,layers,null);
      if(!mounted||epoch!=_epoch)return;
      final old=_selected;
      if(old!=null)await map.removeFeatureState(_source,featureId:old);
      if(!mounted||epoch!=_epoch)return;
      final id=hits.isEmpty?null:(hits.first as Map)['id']?.toString();
      _selected=id;
      if(id!=null)await map.setFeatureState(_source,id,{'selected':true});
      if(mounted)setState((){});
    }catch(_){if(mounted)setState(()=>_failed=true);}
  }
  Future<void> _preview()async{
    await _refreshMeasure();
    if(!mounted)return;
    final map=_map;if(map==null||!_loaded)return;
    final coords=_vertices.map((v)=>[v.longitude,v.latitude]).toList();
    final d=_structured;
    final features=<Map<String,dynamic>>[
      if(d!=null&&d.type!='MultiPoint'&&d.type!='Point')for(var j=0;j<d.paths.length;j++)if(j!=_partIndex){'type':'Feature','properties':{},'geometry':{'type':'LineString','coordinates':[...d.paths[j],if(d.rings)d.paths[j].first]}},
      for(var i=0;i<coords.length;i++){'type':'Feature','properties':{'chosen':_replaceId!=null&&i==_vertexIndex},'geometry':{'type':'Point','coordinates':coords[i]}},
      if(coords.length>=2&&d?.type!='MultiPoint'){'type':'Feature','properties':{},'geometry':{'type':'LineString','coordinates':(_drawing=='polygon'||_drawing=='measure_area')&&coords.length>=3?[...coords,coords.first]:coords}},
    ];
    await map.setGeoJsonSource('draft',{'type':'FeatureCollection','features':features});
  }
  Future<void> _addVertex(LatLng p,{bool exact=false})async{
    if(_editingBusy||_drawing==null||(_totalVertices>=4095&&(_replaceId==null||_insertVertex))||!p.latitude.isFinite||!p.longitude.isFinite||p.latitude.abs()>90||p.longitude.abs()>180)return;
    final epoch=++_draftEpoch;final dataEpoch=widget.controller.dataEpoch;setState(()=>_editingBusy=true);
    try{
      if(_snapping&&!_isMeasurement&&!exact){
        final zoom=_map?.cameraPosition?.zoom??18;
        final metres=(8*156543.03392804097*math.cos(p.latitude*math.pi/180)/math.pow(2,zoom)).clamp(0.1,100.0).toDouble();
        final w=widget.controller.local,exclude=_replaceId;
        final raw=exclude==null?await w.snapLocal(x:p.longitude,y:p.latitude,toleranceM:metres):await w.snapExcluding(x:p.longitude,y:p.latitude,toleranceM:metres,excludeId:exclude);
        if(!mounted||epoch!=_draftEpoch||dataEpoch!=widget.controller.dataEpoch)return;
        final hit=jsonDecode(raw);
        if(hit is Map)p=LatLng((hit['y'] as num).toDouble(),(hit['x'] as num).toDouble());
      }
      if(!mounted||epoch!=_draftEpoch)return;
      setState((){
        if(_replaceId!=null){
          if(_insertVertex&&_canInsert){_vertices.insert(++_vertexIndex,p);_insertVertex=false;}
          else{_vertices[_vertexIndex]=p;}
        }else{if(_drawing=='point')_vertices.clear();_vertices.add(p);}
      });
      await _preview();
    }catch(_){if(mounted)setState(()=>_failed=true);}
    finally{if(mounted)setState(()=>_editingBusy=false);}
  }
  Future<void> _endDraft(bool save)async{
    if(_editingBusy)return;
    final kind=_drawing;if(kind==null)return;
    if(save&&_isMeasurement){return;}
    if(!save&&!_isMeasurement&&_vertices.isNotEmpty){
      final discard=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(widget.controller.vi?'Bỏ bản nháp?':'Discard draft?'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(widget.controller.vi?'Tiếp tục vẽ':'Keep editing')),TextButton(onPressed:()=>Navigator.pop(d,true),child:Text(widget.controller.vi?'Bỏ':'Discard'))]));
      if(discard!=true||!mounted)return;
    }
    if(save){
      final minimum=_minimumVertices;
      if(_vertices.length<minimum){
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(widget.controller.vi?'Chưa đủ đỉnh để lưu':'Not enough vertices to save')));return;
      }
      setState(()=>_editingBusy=true);
      try{
        final c=widget.controller,scope=c.selected;
        final replacement=_replaceId,revision=_replaceRevision;
        if(replacement!=null&&revision!=null){
          _savePart();
          final geometry=_structured;
          if(geometry==null)throw StateError('MISSING_GEOMETRY');
          await c.mutateGeometry((w)=>w.replaceLocalGeometry(featureId:replacement,expectedRevision:revision,geometryJson:jsonEncode(geometry.toGeoJson())));
        }else{
        final schema=jsonDecode(await c.local.attributeSchemaJson());
        if(!mounted||scope!=c.selected)return;
        Map<String,dynamic> attrs={};
        if(schema is List&&schema.isNotEmpty){
          final fields=schema.cast<Map<String,dynamic>>();
          final value=await showSurveyForm(context,vi:c.vi,fields:fields);
          if(!mounted)return;
          if(value==null||scope!=c.selected){setState(()=>_editingBusy=false);return;}
          attrs=value;
        }
        await c.draw(kind,[for(final p in _vertices)...[p.longitude,p.latitude]],attrs);
        }
      }
      catch(_){if(mounted){setState(()=>_editingBusy=false);ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content:Text('Invalid geometry or attribute constraints')));}return;}
    }
    if(!mounted)return;
    _draftEpoch++;setState((){_drawing=null;_vertices.clear();_editingBusy=false;_replaceId=null;_replaceRevision=null;_insertVertex=false;_vertexIndex=0;_partIndex=0;_structured=null;});
    widget.onDraftChanged?.call(false);
    try{await _preview();}catch(_){}
  }
  Future<void> _selectedTools()async{
    final id=_selected,c=widget.controller,scope=widget.controller.selected;
    if(id==null||_drawing!=null||_editingBusy||c.busy)return;
    setState(()=>_editingBusy=true);
    final vi=c.vi;
    try{
      final detail=jsonDecode(await c.local.featureJson(featureId:id)) as Map<String,dynamic>;
      if(!mounted||scope!=c.selected||_selected!=id)return;
      final revision=detail['revision'].toString();
      final d=GeometryDraft.parse(Map<String,dynamic>.from(detail['geometry'] as Map));

      final action=await showModalBottomSheet<String>(context:context,isScrollControlled:true,builder:(sheet)=>SafeArea(child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
        ListTile(title:Text(vi?'Đối tượng đã chọn':'Selected feature'),subtitle:Text('${d.type} · ${d.vertexCount} · $id')),
        ListTile(leading:const Icon(Icons.info_outline),title:Text(vi?'Thông tin thuộc tính':'Attributes'),onTap:()=>Navigator.pop(sheet,'info')),
        if(d.type=='Point')ListTile(leading:const Icon(Icons.flag_outlined),title:Text(vi?'Mốc đo ảnh':'Photo survey marker'),onTap:()=>Navigator.pop(sheet,'photo')),
        ListTile(leading:const Icon(Icons.edit_location_alt_outlined),title:Text(vi?'Chỉnh sửa đỉnh':'Edit vertices'),subtitle:Text(vi?'Giữ nguyên cấu trúc phần/vòng':'Preserve parts and rings'),onTap:()=>Navigator.pop(sheet,'edit')),
        ListTile(leading:const Icon(Icons.call_split),enabled:d.type=='LineString'&&d.paths.single.length>2,title:Text(vi?'Tách đường tại đỉnh':'Split line at vertex'),onTap:d.type=='LineString'&&d.paths.single.length>2?()=>Navigator.pop(sheet,'split'):null),
        ListTile(leading:const Icon(Icons.merge_type),enabled:d.type=='LineString',title:Text(vi?'Nối hai đường':'Merge lines'),onTap:d.type=='LineString'?()=>Navigator.pop(sheet,'merge'):null),
        ListTile(leading:const Icon(Icons.delete_outline),title:Text(vi?'Xóa đối tượng':'Delete feature'),onTap:()=>Navigator.pop(sheet,'delete')),
      ]))));
      if(!mounted||scope!=c.selected||_selected!=id)return;
      if(action=='edit'){
        setState((){
          _replaceId=id;_replaceRevision=revision;_vertexIndex=0;_insertVertex=false;_structured=d;_partIndex=0;
          _drawing=d.rings?'polygon':d.type=='Point'?'point':'line';
          _vertices..clear()..addAll(d.paths.first.map((p)=>LatLng(p[1],p[0])));
        });
        widget.onDraftChanged?.call(true);await _preview();
      }else if(action=='photo'){
        final original=Map<String,dynamic>.from(detail['attributes'] as Map);
        if(original.containsKey('photo_ref_version')&&original['photo_ref_version']!=1){
          ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'Phiên bản sổ mốc chưa được hỗ trợ.':'Unsupported marker version.')));return;
        }
        final saved=await showDialog<bool>(context:context,barrierDismissible:false,builder:(_)=>PhotoReferenceForm(attributes:original,vi:vi,save:(attrs)async{
          if(!mounted||scope!=c.selected||_selected!=id)throw StateError('WORKSPACE_CHANGED');
          await c.updateAttributes(id,revision,jsonEncode(attrs));
        }));
        if(mounted&&saved==true&&scope==c.selected){ScaffoldMessenger.of(context).showSnackBar(SnackBar(
          content:Text(vi?'Đã lưu mốc đo ảnh.':'Photo survey marker saved.'),
          action:widget.onSurvey==null?null:SnackBarAction(label:vi?'Sổ khảo sát':'Survey book',onPressed:widget.onSurvey!)));}
      }else if(action=='info'){
        await showDialog<void>(context:context,builder:(dialog)=>AlertDialog(title:Text(vi?'Thuộc tính':'Attributes'),content:SingleChildScrollView(child:SelectableText(const JsonEncoder.withIndent('  ').convert(detail['attributes']))),actions:[TextButton(onPressed:()=>Navigator.pop(dialog),child:Text(vi?'Đóng':'Close'))]));
      }else if(action=='delete'){
        final ok=await showDialog<bool>(context:context,builder:(dialog)=>AlertDialog(title:Text(vi?'Xóa đối tượng?':'Delete feature?'),content:Text(id),actions:[TextButton(onPressed:()=>Navigator.pop(dialog,false),child:Text(vi?'Hủy':'Cancel')),FilledButton(onPressed:()=>Navigator.pop(dialog,true),child:Text(vi?'Xóa':'Delete'))]));
        if(ok==true&&mounted&&scope==c.selected)await c.mutateGeometry((w)=>w.deleteLocalFeature(featureId:id,expectedRevision:revision));
      }else if(action=='split'){
        final index=await showDialog<int>(context:context,builder:(dialog)=>AlertDialog(
          title:Text(vi?'Chọn đỉnh tách':'Choose split vertex'),
          content:SizedBox(width:320,child:ListView.builder(shrinkWrap:true,itemCount:d.paths.single.length-2,itemBuilder:(context,i){
            final n=i+1,p=d.paths.single[n];
            return ListTile(title:Text(vi?'Đỉnh ${n+1}':'Vertex ${n+1}'),subtitle:Text('${p[0]}, ${p[1]}'),onTap:()=>Navigator.pop(dialog,n));
          })),
          actions:[TextButton(onPressed:()=>Navigator.pop(dialog),child:Text(vi?'Hủy':'Cancel'))]));
        if(index!=null&&mounted&&scope==c.selected)await c.mutateGeometry((w)async{await w.splitFeature(featureId:id,expectedRevision:revision,vertexIndex:index);});
      }else if(action=='merge'){
        final input=TextEditingController();
        String? second;
        try{second=await showDialog<String>(context:context,builder:(dialog)=>AlertDialog(
          title:Text(vi?'Nối đường trùng đầu mút':'Merge lines with shared endpoint'),
          content:Column(mainAxisSize:MainAxisSize.min,children:[
            Text(vi?'Nhập UUID đường thứ hai. Rust kiểm tra đầu mút và revision.':'Enter the second line UUID. Rust checks endpoints and revisions.'),
            TextField(controller:input,decoration:const InputDecoration(labelText:'UUID')),
          ]),actions:[TextButton(onPressed:()=>Navigator.pop(dialog),child:Text(vi?'Hủy':'Cancel')),FilledButton(onPressed:()=>Navigator.pop(dialog,input.text.trim()),child:Text(vi?'Nối':'Merge'))]));
        }finally{input.dispose();}
        if(second==null||second==id||!mounted||scope!=c.selected)return;
        final otherId=second;
        final other=jsonDecode(await c.local.featureJson(featureId:otherId)) as Map;
        if(!mounted||scope!=c.selected)return;
        await c.mutateGeometry((w)=>w.mergeFeatures(firstId:id,firstRevision:revision,secondId:otherId,secondRevision:other['revision'].toString()));
      }
    }catch(_){if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'Không thực hiện được: kiểm tra hình học và revision':'Operation failed: check geometry and revision')));}
    finally{if(mounted)setState(()=>_editingBusy=false);}
  }
  Future<void> _startDraft()async{
    final vi=widget.controller.vi;
    final kind=await showModalBottomSheet<String>(context:context,isScrollControlled:true,showDragHandle:true,builder:(sheet)=>SafeArea(child:ConstrainedBox(constraints:BoxConstraints(maxHeight:MediaQuery.sizeOf(sheet).height*.72),child:ListView(shrinkWrap:true,children:[
      for(final tool in [('point',Icons.place_outlined,vi?'Tạo điểm':'Create point'),('line',Icons.timeline,vi?'Vẽ đường':'Draw line'),('polygon',Icons.pentagon_outlined,vi?'Vẽ vùng':'Draw polygon')])
        ListTile(leading:Icon(tool.$2),title:Text(tool.$3),onTap:()=>Navigator.pop(sheet,tool.$1)),
      const Divider(height:1),
      ListTile(leading:const Icon(Icons.straighten),title:Text(vi?'Đo khoảng cách':'Measure distance'),onTap:()=>Navigator.pop(sheet,'measure')),
      ListTile(leading:const Icon(Icons.crop_square),title:Text(vi?'Đo diện tích / chu vi':'Measure area / perimeter'),onTap:()=>Navigator.pop(sheet,'measure_area')),
      ListTile(leading:const Icon(Icons.navigation_outlined),title:Text(vi?'Dẫn hướng điểm mốc':'Waypoint guidance'),onTap:()=>Navigator.pop(sheet,'navigate')),
      if(widget.onSurvey!=null)ListTile(leading:const Icon(Icons.gps_fixed),title:Text(vi?'Điểm mốc / Tracklog':'Waypoints / Tracklog'),onTap:()=>Navigator.pop(sheet,'survey')),
      const Divider(height:1),
      ListTile(leading:const Icon(Icons.undo),title:Text(vi?'Hoàn tác':'Undo'),onTap:()=>Navigator.pop(sheet,'undo')),
      ListTile(leading:const Icon(Icons.redo),title:Text(vi?'Làm lại':'Redo'),onTap:()=>Navigator.pop(sheet,'redo')),
    ]))));
    if(!mounted||_rasterBusy||!_foreground)return;
    if((kind=='undo'||kind=='redo')&&mounted){
      try{await widget.controller.history(kind=='redo');}catch(_){if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'Không thực hiện được lịch sử chỉnh sửa':'Unable to apply edit history')));}
      return;
    }
    if(kind=='navigate'&&mounted){await _waypoint();return;}
    if(kind=='survey'&&mounted){widget.onSurvey?.call();return;}
    if(kind!=null&&mounted){setState(()=>_drawing=kind);widget.onDraftChanged?.call(true);}
  }
  void _restorePreferences(){
    final p=widget.controller.mapPreferences(_preferenceScope);
    double? number(String key,double min,double max){
      final v=p[key];return v is num&&v.isFinite&&v>=min&&v<=max?v.toDouble():null;
    }
    final x=number('lon',-180,180),y=number('lat',-85.05112878,85.05112878),z=number('zoom',0,22);
    if(x!=null&&y!=null&&z!=null){
      _restoreCamera=CameraPosition(target:LatLng(y,x),zoom:z,bearing:number('bearing',0,360)??0,tilt:number('tilt',0,60)??0);
      _camera=_restoreCamera;
    }
    _opacity=number('opacity',0,1)??1;
    _labelSize=number('labelSize',10,18)??12;
    String? field(String key){final v=p[key];return v is String&&v.isNotEmpty&&v.length<=128?v:null;}
    _labelField=field('labelField');_categoryField=field('categoryField');
    _pointSize=number('pointSize',3,16)??6;_lineWidth=number('lineWidth',1,8)??2;
    if(_palette.contains(p['symbolColor']))_symbolColor=p['symbolColor'] as String;
    _showPoints=p['showPoints']!=false;_showLines=p['showLines']!=false;_showPolygons=p['showPolygons']!=false;
    _visible=p['visible'] is bool?p['visible'] as bool:true;
    _snapping=p['snapping'] is bool?p['snapping'] as bool:true;
    // Network sources always require a new explicit choice after reopening.
  }
  void _persistPreferences(){
    final c=_camera;
    if(c==null)return;
    unawaited(widget.controller.saveMapPreferences(_preferenceScope,{
      'lon':c.target.longitude,'lat':c.target.latitude,'zoom':c.zoom,
      'bearing':((c.bearing%360)+360)%360,'tilt':c.tilt,
      'opacity':_opacity,'visible':_visible,'snapping':_snapping,'labelSize':_labelSize,'labelField':_labelField,'categoryField':_categoryField,'pointSize':_pointSize,'lineWidth':_lineWidth,'symbolColor':_symbolColor,'showPoints':_showPoints,'showLines':_showLines,'showPolygons':_showPolygons,
    }));
  }
  void _cameraIdle(){
    if(!mounted)return;
    setState(()=>_camera=_map?.cameraPosition??_camera);
    _saveTimer?.cancel();_saveTimer=Timer(const Duration(milliseconds:500),_persistPreferences);
    _schedule();
  }
  Future<void> _moveCamera({double? zoom,bool north=false})async{
    final map=_map;final p=map?.cameraPosition;
    if(map==null||p==null||!_loaded)return;
    try{await map.animateCamera(CameraUpdate.newCameraPosition(CameraPosition(
      target:p.target,zoom:(zoom??p.zoom).clamp(0.0,22.0).toDouble(),
      bearing:north?0:p.bearing,tilt:p.tilt,
    )));}catch(_){if(mounted)setState(()=>_failed=true);}
  }
  Future<void> _gpsMarker()async{
    final map=_map;final fix=_fix;
    if(map==null||!_loaded)return;
    await map.setGeoJsonSource('gps',{'type':'FeatureCollection','features':[
      if(fix!=null){'type':'Feature','properties':{'kind':'fix'},'geometry':{'type':'Point','coordinates':[fix.longitude,fix.latitude]}},
      if(_destination!=null){'type':'Feature','properties':{'kind':'destination'},'geometry':{'type':'Point','coordinates':[_destination!.longitude,_destination!.latitude]}},
      if(fix!=null&&_destination!=null&&(fix.longitude-_destination!.longitude).abs()<180){'type':'Feature','properties':{'kind':'guide'},'geometry':{'type':'LineString','coordinates':[[fix.longitude,fix.latitude],[_destination!.longitude,_destination!.latitude]]}},
    ]});
  }
  Future<void> _surveyGps() async {
    final c=widget.controller, scope=c.selected;
    final fix=await showModalBottomSheet<Position>(context:context,isScrollControlled:true,
      builder:(sheet)=>SurveyGpsPanel(vi:c.vi,initial:_fix,acquire:()=>_locate(center:false),
        error:()=>_gpsError,onChoose:c.ready&&!c.busy&&_drawing==null&&!_editingBusy?(p){
          if(ModalRoute.of(sheet)?.isCurrent==true)Navigator.pop(sheet,p);
        }:null));
    if(!mounted||fix==null||!_foreground||scope!=c.selected||!identical(_fix,fix))return;
    final epoch=_locationEpoch;
    try{
      final id=await saveWaypoint(context,c,fix,stillActive:()=>_foreground&&epoch==_locationEpoch&&_drawing==null);
      if(!mounted||id==null||scope!=c.selected)return;
      setState(()=>_selected=id);
      c.focus(fix.longitude,fix.latitude);
      ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(c.vi?'Đã lưu điểm vào dự án':'Waypoint saved to project')));
    }catch(e){if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(e.toString())));}
  }
  Future<Position?> _locate({bool center=true})async{
    if(_locating||!_foreground||!_loaded)return null;
    final epoch=++_locationEpoch;
    _fixExpiry?.cancel();
    setState((){_locating=true;_gpsError=null;_fix=null;});
    try{
      await _gpsMarker();
      if(!await Geolocator.isLocationServiceEnabled())throw StateError('GPS_DISABLED');
      var permission=await Geolocator.checkPermission();
      if(permission==LocationPermission.denied)permission=await Geolocator.requestPermission();
      if(permission!=LocationPermission.whileInUse&&permission!=LocationPermission.always)throw StateError('LOCATION_PERMISSION_DENIED');
      final p=await Geolocator.getCurrentPosition(locationSettings:const LocationSettings(accuracy:LocationAccuracy.high,timeLimit:Duration(seconds:20)));
      if(!mounted||!_foreground||epoch!=_locationEpoch)return null;
      final remaining=freshFixRemaining(p.timestamp,DateTime.now());
      if(remaining==Duration.zero)throw StateError('STALE_FIX');
      setState(()=>_fix=p);
      _fixExpiry=Timer(remaining,(){
        if(!mounted||epoch!=_locationEpoch)return;
        setState(()=>_fix=null);
        unawaited(_gpsMarker().catchError((Object _){}));
      });
      await _gpsMarker();
      if(!mounted||!_foreground||epoch!=_locationEpoch)return null;
      if(center)await _map?.animateCamera(CameraUpdate.newLatLngZoom(LatLng(p.latitude,p.longitude),16));
      return p;
    }catch(e){
      final vi=widget.controller.vi;
      final message=switch(e){
        StateError(message:'GPS_DISABLED')=>vi?'Hãy bật dịch vụ vị trí để lấy GPS.':'Turn on location services to read GPS.',
        StateError(message:'LOCATION_PERMISSION_DENIED')=>vi?'Cần quyền vị trí khi sử dụng ứng dụng.':'Allow location while using the app.',
        StateError(message:'STALE_FIX')=>vi?'Vị trí đã cũ. Hãy lấy lại GPS tại điểm khảo sát.':'Position expired. Read GPS again at the survey point.',
        _=>vi?'Chưa lấy được vị trí. Kiểm tra tín hiệu rồi thử lại.':'Position unavailable. Check the signal and try again.',
      };
      if(mounted&&epoch==_locationEpoch)setState(()=>_gpsError=message);
      return null;
    }finally{if(mounted&&epoch==_locationEpoch)setState(()=>_locating=false);}
  }
  bool get _isMeasurement=>_drawing=='measure'||_drawing=='measure_area';
  Future<void> _refreshMeasure()async{
    final epoch=++_measureEpoch;
    final polygon=_drawing=='measure_area';
    if(!mounted)return;
    setState((){_measurement=null;_measureError=null;});
    if(!_isMeasurement||_vertices.length<(polygon?3:2))return;
    final xy=Float64List.fromList([for(final p in _vertices)...[p.longitude,p.latitude]]);
    try{
      final result=jsonDecode(await measureSurveyWgs84(kind:polygon?'polygon':'line',xy:xy)) as Map<String,dynamic>;
      if(mounted&&epoch==_measureEpoch)setState(()=>_measurement=result);
    }catch(_){
      if(mounted&&epoch==_measureEpoch)setState(()=>_measureError=widget.controller.vi?'Hình học không hợp lệ hoặc ngoài phạm vi đo hỗ trợ':'Invalid geometry or unsupported measurement extent');
    }
  }
  String _measurementLabel(bool vi){
    final result=_measurement;
    if(_measureError!=null)return _measureError!;
    if(result==null)return vi?'Thêm đỉnh để tính kết quả':'Add vertices to measure';
    if(_drawing=='measure'){
      return '${(result['distance_m'] as num).toStringAsFixed(2)} m · WGS84';
    }
    final area=result['area_m2'] as num,perimeter=result['perimeter_m'] as num;
    return '${area.toStringAsFixed(2)} m² · ${(area/10000).toStringAsFixed(4)} ha\n${vi?'Chu vi':'Perimeter'}: ${perimeter.toStringAsFixed(2)} m · WGS84';
  }
  Future<void> _coordinateVertex()async{
    final c=widget.controller,vi=c.vi,scope=c.selected;
    final form=GlobalKey<FormState>();
    final x=TextEditingController(text:_camera?.target.longitude.toStringAsFixed(7)??'');
    final y=TextEditingController(text:_camera?.target.latitude.toStringAsFixed(7)??'');
    final epsg=TextEditingController(text:'4326');
    String? validate(String? text){
      final n=double.tryParse((text??'').trim());
      return n==null||!n.isFinite?(vi?'Tọa độ không hợp lệ':'Invalid coordinate'):null;
    }
    List<double>? values;int? source;
    try{
      final ok=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(
        title:Text(vi?'Nhập tọa độ đỉnh':'Enter vertex coordinates'),
        content:Form(key:form,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
          Text(vi?'X = kinh độ/easting; Y = vĩ độ/northing. Chỉ CRS và phép chuyển đổi được Core hỗ trợ.':'X = longitude/easting; Y = latitude/northing. Only Core-supported operations.'),
          TextFormField(controller:epsg,decoration:const InputDecoration(labelText:'EPSG nguồn / Source'),keyboardType:TextInputType.number,validator:(v){final n=int.tryParse(v??'');return n==null||n<=0||n>2147483647?'EPSG không hợp lệ':null;}),
          TextFormField(controller:x,decoration:const InputDecoration(labelText:'X'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true),validator:validate),
          TextFormField(controller:y,decoration:const InputDecoration(labelText:'Y'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true),validator:validate),
        ]))),
        actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(vi?'Hủy':'Cancel')),
        FilledButton(onPressed:(){if(form.currentState!.validate())Navigator.pop(d,true);},child:Text(vi?'Áp dụng':'Apply'))],
      ));
      if(ok==true){source=int.parse(epsg.text);values=[double.parse(x.text),double.parse(y.text)];}
    }finally{x.dispose();y.dispose();epsg.dispose();}
    if(values==null||source==null||!mounted||scope!=c.selected||_drawing==null)return;
    NativeJob? job;
    LatLng? vertex;
    setState(()=>_editingBusy=true);
    try{
      if(source!=4326){
        await surveyCrsProfile(epsg:source);
        job=await c.local.startTransform(sourceEpsg:source,targetEpsg:4326,xy:Float64List.fromList(values));
        final deadline=DateTime.now().add(const Duration(seconds:15));
        while(!await job.isFinished()){
          if(!mounted||scope!=c.selected||DateTime.now().isAfter(deadline)){await job.cancel();return;}
          await Future<void>.delayed(const Duration(milliseconds:80));
        }
        values=await job.takeResult();
      }
      if(values.length!=2||values.any((v)=>!v.isFinite)||values[0].abs()>180||values[1].abs()>90)throw StateError('INVALID_XY');
      vertex=LatLng(values[1],values[0]);
    }catch(_){
      if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'CRS, tọa độ hoặc phép chuyển đổi chưa được Core hỗ trợ':'Unsupported CRS, coordinate or transformation')));
    }finally{
      if(job!=null){try{await job.close();}catch(_){}}
      if(mounted)setState(()=>_editingBusy=false);
    }
    if(vertex!=null&&mounted&&scope==c.selected)await _addVertex(vertex,exact:true);
  }
  Future<List<String>> _rasterIds()async{
    final support=await getApplicationSupportDirectory();
    final dir=Directory('${support.path}/offline-raster');
    if(!await dir.exists())return [];
    final pattern=RegExp(r'^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.pmtiles$');
    final ids=<String>[];
    await for(final entry in dir.list(followLinks:false)){
      if(entry is File&&pattern.hasMatch(entry.uri.pathSegments.last))ids.add(entry.uri.pathSegments.last.split('.').first);
    }
    ids.sort();return ids;
  }
  Future<void> _releaseRaster()async{
    final server=_rasterServer,archive=_rasterArchive;
    _rasterServer=null;_rasterArchive=null;_rasterMeta=null;
    try{await server?.close();}catch(_){}
    try{await archive?.close();}catch(_){}
  }
  Future<bool> _prepareRaster(String id)async{
    final epoch=++_rasterEpoch;
    NativeRasterArchive? archive;LocalTileServer? server;
    try{
      final root=await getApplicationSupportDirectory();
      final next=await openRasterArchive(rootPath:'${root.path}/offline-raster',archiveId:id);
      archive=next;
      final meta=jsonDecode(await next.metadata()) as Map<String,dynamic>;
      server=await LocalTileServer.start({id},(_,z,x,y)=>next.rasterTile(z:z,x:x,y:y),format:meta['format'] as String);
      if(!mounted||!_foreground||epoch!=_rasterEpoch)return false;
      await _releaseRaster();
      if(!mounted||!_foreground||epoch!=_rasterEpoch)return false;
      _rasterArchive=archive;_rasterServer=server;_rasterMeta=meta;
      archive=null;server=null;return true;
    }catch(_){return false;}
    finally{
      try{await server?.close();}catch(_){}
      try{await archive?.close();}catch(_){}
    }
  }
  void _rebuildMap(){
    _restoreCamera=_map?.cameraPosition??_camera;
    _labelEpoch++;_screenLabels.clear();
    _epoch++;_timer?.cancel();_map=null;
    _loaded=false;_styleEpoch++;
  }
  Future<void> _resumeRaster()async{
    final id=_rasterId;
    if(id==null||_rasterBusy||!mounted)return;
    setState(()=>_rasterBusy=true);
    final ok=await _prepareRaster(id);
    if(!mounted)return;
    setState((){
      _rasterBusy=false;
      if(!ok&&_foreground){_basemap='offline';_rasterId=null;_failed=true;}
      if(_foreground)_rebuildMap();
    });
  }
  String _mapStyle(){
    final style=jsonDecode(jsonEncode(_style)) as Map<String,dynamic>;
    final sources=style['sources'] as Map<String,dynamic>;
    final layers=style['layers'] as List;
    if(_basemap=='osm'){
      sources['street']={'type':'raster','tiles':['https://tile.openstreetmap.org/{z}/{x}/{y}.png'],'tileSize':256,'maxzoom':19,'attribution':'© OpenStreetMap contributors'};
      layers.insert(1,{'id':'street','type':'raster','source':'street'});
    }else if(_basemap=='pmtiles'&&_rasterServer!=null&&_rasterMeta!=null&&_rasterId!=null){
      final meta=_rasterMeta!;
      sources['offline-raster']={'type':'raster','tiles':[_rasterServer!.template(_rasterId!)],'tileSize':256,'minzoom':meta['min_zoom'],'maxzoom':meta['max_zoom'],'attribution':meta['attribution']};
      layers.insert(1,{'id':'offline-raster','type':'raster','source':'offline-raster'});
    }else if(_basemap=='custom'){
      sources['custom-raster']={'type':'raster','tiles':[_customTiles],'tileSize':256,'maxzoom':22,'attribution':_customAttribution};
      layers.insert(1,{'id':'custom-raster','type':'raster','source':'custom-raster'});
    }
    final symbol=_categoryField==null?_symbolColor:['coalesce',['get','display_color'],_symbolColor];
    for(final layer in layers.cast<Map>()){
      final paint=layer['paint'] as Map?;
      switch(layer['id']){
        case 'local-fill':
          paint!['fill-opacity']=0.5*_opacity;paint['fill-color']=['case',['boolean',['feature-state','selected'],false],'#f57c00',symbol];
          layer['layout']={'visibility':_showPolygons?'visible':'none'};break;
        case 'local-line':
          paint!['line-opacity']=_opacity;paint['line-width']=_lineWidth;paint['line-color']=['case',['boolean',['feature-state','selected'],false],'#f57c00',symbol];
          layer['layout']={'visibility':_showLines||_showPolygons?'visible':'none'};
          layer['filter']=['in',['geometry-type'],['literal',[if(_showLines)'LineString',if(_showPolygons)'Polygon',if(!_showLines&&!_showPolygons)'__hidden__']]];break;
        case 'local-point':
          paint!['circle-opacity']=_opacity;paint['circle-radius']=_pointSize;paint['circle-color']=['case',['boolean',['feature-state','selected'],false],'#f57c00',symbol];
          layer['layout']={'visibility':_showPoints?'visible':'none'};break;
      }
    }
    return jsonEncode(style);
  }
  Future<void> _transformCenter()async{
    final camera=_camera;
    final c=widget.controller;
    if(camera==null||!c.ready||c.busy)return;
    final vi=c.vi;
    final scope=c.selected;
    final input=TextEditingController(text:'3857');
    int? target;
    try{
      target=await showDialog<int>(context:context,builder:(d)=>AlertDialog(
        title:Text(vi?'Chuyển tọa độ tâm bản đồ':'Transform map center'),
        content:TextField(controller:input,keyboardType:TextInputType.number,decoration:const InputDecoration(labelText:'EPSG đích / Target EPSG',helperText:'Nguồn / Source: EPSG:4326')),
        actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),
        FilledButton(onPressed:(){final n=int.tryParse(input.text.trim());if(n!=null&&n>0&&n<=2147483647)Navigator.pop(d,n);},child:Text(vi?'Chuyển đổi':'Transform'))],
      ));
    }finally{input.dispose();}
    if(target==null||!mounted||scope!=c.selected||c.busy)return;
    NativeJob? job;
    List<double>? result;
    Map<String,dynamic>? profile;
    try{
      final raw=jsonDecode(await surveyCrsProfile(epsg:target));
      if(raw is Map<String,dynamic>)profile=raw;
      if(!mounted||scope!=c.selected||c.busy)return;
      job=await c.local.startTransform(sourceEpsg:4326,targetEpsg:target,xy:Float64List.fromList([camera.target.longitude,camera.target.latitude]));
      final deadline=DateTime.now().add(const Duration(seconds:15));
      while(!await job.isFinished()){
        if(!mounted||scope!=c.selected||DateTime.now().isAfter(deadline)){await job.cancel();return;}
        await Future<void>.delayed(const Duration(milliseconds:80));
      }
      result=await job.takeResult();
    }catch(_){
      if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'CRS không được Core hỗ trợ hoặc chuyển đổi thất bại.':'CRS unsupported by Core or transformation failed.')));
    }finally{if(job!=null){try{await job.close();}catch(_){}}}
    if(!mounted||scope!=c.selected||result==null||result.length!=2)return;
    final transformed=result;
    await showDialog<void>(context:context,builder:(d)=>AlertDialog(
      title:Text('EPSG:$target'),
      content:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,crossAxisAlignment:CrossAxisAlignment.start,children:[
        SelectableText('X: ${transformed[0]}\nY: ${transformed[1]}'),
        if(profile!=null)ExpansionTile(title:Text(vi?'Thông tin CRS từ Core':'Core CRS profile'),children:[SelectableText(const JsonEncoder.withIndent('  ').convert(profile))]),
      ])),
      actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Đóng':'Close'))],
    ));
  }
  Future<void> _waypoint()async{
    final vi=widget.controller.vi;
    final p=_camera?.target;
    if(p==null)return;
    final x=TextEditingController(text:p.longitude.toStringAsFixed(7));
    final y=TextEditingController(text:p.latitude.toStringAsFixed(7));
    final form=GlobalKey<FormState>();
    String? validate(String? raw,double limit){
      final n=double.tryParse(raw??'');
      return n==null||!n.isFinite||n.abs()>limit?(vi?'Tọa độ không hợp lệ':'Invalid coordinate'):null;
    }
    LatLng? chosen;
    try{
      chosen=await showDialog<LatLng>(context:context,builder:(d)=>AlertDialog(
        title:Text(vi?'Dẫn hướng đến điểm mốc':'Navigate to waypoint'),
        content:Form(key:form,child:Column(mainAxisSize:MainAxisSize.min,children:[
          Text(vi?'Dẫn hướng đường thẳng, không phải chỉ đường giao thông.':'Straight-line guidance, not road routing.'),
          TextFormField(controller:x,decoration:const InputDecoration(labelText:'X · WGS84'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true),validator:(v)=>validate(v,180)),
          TextFormField(controller:y,decoration:const InputDecoration(labelText:'Y · WGS84'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true),validator:(v)=>validate(v,90)),
        ])),
        actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),
          FilledButton(onPressed:(){if(form.currentState!.validate())Navigator.pop(d,LatLng(double.parse(y.text),double.parse(x.text)));},child:Text(vi?'Đặt đích':'Set destination'))],
      ));
    }finally{x.dispose();y.dispose();}
    if(chosen==null||!mounted)return;
    setState(()=>_destination=chosen);
    try{await _gpsMarker();}catch(_){if(mounted)setState(()=>_failed=true);}
    if(mounted)await _locate();
  }
  Future<void> _clearWaypoint()async{
    setState(()=>_destination=null);
    try{await _gpsMarker();}catch(_){if(mounted)setState(()=>_failed=true);}
  }
  Future<void> showLayers()async{
    if(_drawing!=null||_rasterBusy||!_foreground)return;
    final vi=widget.controller.vi;
    List<String> archives=[];
    try{archives=await _rasterIds();}catch(_){}
    if(!mounted||_drawing!=null||!_foreground)return;
    var rasterId=_rasterId;
    var visible=_visible;
    var opacity=_opacity,pointSize=_pointSize,lineWidth=_lineWidth;
    var color=_symbolColor,points=_showPoints,lines=_showLines,polygons=_showPolygons;
    var labelField=_labelField??'',categoryField=_categoryField??'',labelSize=_labelSize;
    var filterField=_filterField??'',filterInput=_filterValue??'',filterKind='text';
    if(_filterValue!=null){try{final v=jsonDecode(_filterValue!);filterKind=v is String?'text':v is bool?'boolean':v==null?'null':'number';filterInput=v?.toString()??'';}catch(_){}}
    String? filterJson;
    var filtering=_filterField!=null;
    var basemap=_basemap;
    var customTiles=_customTiles,customAttribution=_customAttribution;
    String? invalid;
    final apply=await showModalBottomSheet<bool>(context:context,isScrollControlled:true,builder:(sheet)=>SafeArea(child:StatefulBuilder(builder:(context,update)=>SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
      ListTile(title:Text(vi?'Lớp bản đồ':'Map layers'),subtitle:Text(vi?'GeoPackage cục bộ · WGS84':'Local GeoPackage · WGS84')),
      SwitchListTile(title:Text(vi?'Lớp dữ liệu cục bộ':'Local data layer'),value:visible,onChanged:(value)=>update(()=>visible=value)),
      ListTile(title:Text(vi?'Độ trong suốt lớp':'Layer opacity'),subtitle:Slider(value:opacity,onChanged:visible?(v)=>update(()=>opacity=v):null),trailing:Text('${(opacity*100).round()}%')),
      ExpansionTile(title:Text(vi?'Ký hiệu và nhóm hình học':'Symbology and geometry groups'),children:[
        SwitchListTile(title:Text(vi?'Điểm':'Points'),value:points,onChanged:(v)=>update(()=>points=v)),
        SwitchListTile(title:Text(vi?'Đường':'Lines'),value:lines,onChanged:(v)=>update(()=>lines=v)),
        SwitchListTile(title:Text(vi?'Vùng':'Polygons'),value:polygons,onChanged:(v)=>update(()=>polygons=v)),
        Wrap(spacing:8,children:[for(final c in _palette)ChoiceChip(label:Text(c),selected:color==c,onSelected:(_)=>update(()=>color=c),avatar:CircleAvatar(backgroundColor:Color(int.parse('FF${c.substring(1)}',radix:16))))]),
        ListTile(title:Text(vi?'Kích thước điểm':'Point size'),subtitle:Slider(value:pointSize,min:3,max:16,onChanged:(v)=>update(()=>pointSize=v)),trailing:Text(pointSize.toStringAsFixed(0))),
        ListTile(title:Text(vi?'Độ rộng nét':'Line width'),subtitle:Slider(value:lineWidth,min:1,max:8,onChanged:(v)=>update(()=>lineWidth=v)),trailing:Text(lineWidth.toStringAsFixed(1))),
      ]),
      ExpansionTile(title:Text(vi?'Nhãn và phân loại':'Labels and categories'),children:[
        TextFormField(initialValue:labelField,maxLength:128,onChanged:(v)=>labelField=v.trim(),decoration:InputDecoration(labelText:vi?'Trường nhãn điểm (trống = tắt)':'Point label field (empty = off)')),
        ListTile(title:Text(vi?'Cỡ chữ nhãn':'Label size'),subtitle:Slider(value:labelSize,min:10,max:18,onChanged:(v)=>update(()=>labelSize=v)),trailing:Text(labelSize.toStringAsFixed(0))),
        TextFormField(initialValue:categoryField,maxLength:128,onChanged:(v)=>categoryField=v.trim(),decoration:InputDecoration(labelText:vi?'Trường phân loại màu (trống = đơn màu)':'Category field (empty = single color)')),
        Padding(padding:const EdgeInsets.all(8),child:Text(vi?'Màu tự động theo giá trị; các nhóm có thể trùng màu. Nhãn điểm giới hạn 80 ứng viên và tránh chồng chữ.':'Automatic colors may repeat across categories. Point labels use up to 80 candidates with collision avoidance.')),
      ]),
      ExpansionTile(title:Text(vi?'Lọc thuộc tính':'Attribute filter'),children:[
        SwitchListTile(title:Text(vi?'Bật bộ lọc bằng giá trị':'Enable equality filter'),value:filtering,onChanged:(v)=>update(()=>filtering=v)),
        if(filtering)Padding(padding:const EdgeInsets.all(12),child:Column(children:[
          Text(vi?'Lọc đúng kiểu dữ liệu trong phạm vi khung nhìn. Không sửa hoặc xóa dữ liệu.':'Typed equality within viewport. Does not change data.'),
          TextFormField(initialValue:filterField,maxLength:128,decoration:InputDecoration(labelText:vi?'Tên trường':'Field'),onChanged:(v)=>filterField=v.trim()),
          DropdownButton<String>(value:filterKind,isExpanded:true,items:[for(final k in ['text','number','boolean','null'])DropdownMenuItem(value:k,child:Text(k))],onChanged:(v){if(v!=null)update(()=>filterKind=v);}),
          if(filterKind!='null')TextFormField(initialValue:filterInput,maxLength:1024,decoration:InputDecoration(labelText:filterKind=='boolean'?'true / false':(vi?'Giá trị':'Value')),onChanged:(v)=>filterInput=v),
        ])),
        if(invalid!=null)Text(invalid!),
      ]),
      const Divider(),
      ListTile(title:Text(vi?'Bản đồ nền':'Basemap')),
      ListTile(leading:Icon(basemap=='offline'?Icons.check_circle:Icons.circle_outlined),title:Text(vi?'Nền trống · ngoại tuyến':'Blank offline'),onTap:()=>update(()=>basemap='offline')),
      for(final id in archives)ListTile(leading:Icon(basemap=='pmtiles'&&rasterId==id?Icons.check_circle:Icons.map_outlined),title:Text('PMTiles · ${id.substring(0,8)}'),subtitle:Text(vi?'Ảnh nền cục bộ · không dùng Internet':'Local raster · no Internet'),onTap:()=>update((){basemap='pmtiles';rasterId=id;})),
      if(archives.isEmpty)ListTile(title:Text(vi?'Chưa có gói PMTiles':'No PMTiles archive'),subtitle:Text(vi?'Nhập gói từ Kho bản đồ ngoại tuyến.':'Import a package from Offline map library.')),
      ListTile(leading:Icon(basemap=='osm'?Icons.check_circle:Icons.circle_outlined),title:const Text('OpenStreetMap'),subtitle:Text(vi?'Trực tuyến · vùng bản đồ xem được gửi đến nhà cung cấp. Không tải hàng loạt.':'Online · viewport tiles requested from provider. No bulk downloading.'),onTap:()=>update(()=>basemap='osm')),
      ListTile(leading:Icon(basemap=='custom'?Icons.check_circle:Icons.circle_outlined),title:Text(vi?'XYZ riêng / ảnh vệ tinh':'Custom XYZ / imagery'),subtitle:Text(vi?'Nguồn HTTPS được phép sử dụng, không nhập khóa API hoặc thông tin đăng nhập.':'Use an authorized HTTPS provider without credentials or API keys.'),onTap:()=>update(()=>basemap='custom')),
      if(basemap=='custom')Padding(padding:const EdgeInsets.symmetric(horizontal:16),child:Column(children:[
        TextFormField(initialValue:customTiles,onChanged:(v)=>customTiles=v.trim(),decoration:const InputDecoration(labelText:'HTTPS XYZ URL',hintText:'https://tiles.example.org/{z}/{x}/{y}.png')),
        TextFormField(initialValue:customAttribution,onChanged:(v)=>customAttribution=v.trim(),decoration:InputDecoration(labelText:vi?'Nguồn / bản quyền':'Attribution'),maxLength:160),
        if(invalid!=null)Text(invalid!,style:TextStyle(color:Theme.of(context).colorScheme.error)),
      ])),
      Padding(padding:const EdgeInsets.all(12),child:FilledButton(onPressed:(){
        if(labelField.length>128||categoryField.length>128){update(()=>invalid=vi?'Tên trường quá dài':'Field name too long');return;}
        if(filtering){
          final n=double.tryParse(filterInput.trim());
          if(filterField.isEmpty||(filterKind=='number'&&(n==null||!n.isFinite))||(filterKind=='boolean'&&!['true','false'].contains(filterInput.trim()))){update(()=>invalid=vi?'Bộ lọc không hợp lệ':'Invalid filter');return;}
          filterJson=jsonEncode(filterKind=='text'?filterInput:filterKind=='number'?(int.tryParse(filterInput.trim())??n):filterKind=='boolean'?filterInput.trim()=='true':null);
        }else{filterJson=null;}
        if(basemap=='custom'){
          final uri=Uri.tryParse(customTiles.replaceAll('{z}','0').replaceAll('{x}','0').replaceAll('{y}','0'));
          if(uri==null||uri.scheme!='https'||uri.host.isEmpty||uri.userInfo.isNotEmpty||uri.hasQuery||uri.hasFragment||customTiles.length>2048||!customTiles.contains('{z}')||!customTiles.contains('{x}')||!customTiles.contains('{y}')||customAttribution.isEmpty||customAttribution.length>160){
            update(()=>invalid=vi?'URL hoặc thông tin nguồn không hợp lệ.':'Invalid URL or attribution.');return;
          }
        }
        Navigator.pop(sheet,true);
      },child:Text(vi?'Áp dụng':'Apply'))),
    ])))));
    if(apply!=true||!mounted||_drawing!=null)return;
    if(!_foreground||_rasterBusy)return;
    final rasterChanged=basemap=='pmtiles'&&(rasterId!=_rasterId||_rasterServer==null);
    if(rasterChanged){
      if(rasterId==null)return;
      setState(()=>_rasterBusy=true);
      final ok=await _prepareRaster(rasterId!);
      if(!mounted)return;
      setState(()=>_rasterBusy=false);
      if(!ok){ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'Không mở được gói PMTiles':'Unable to open PMTiles archive')));return;}
    }
    if(basemap!='pmtiles'&&_rasterServer!=null){_rasterEpoch++;unawaited(_releaseRaster());}
    final rebuild=rasterChanged||categoryField!=(_categoryField??'')||basemap!=_basemap||opacity!=_opacity||pointSize!=_pointSize||lineWidth!=_lineWidth||color!=_symbolColor||points!=_showPoints||lines!=_showLines||polygons!=_showPolygons||(basemap=='custom'&&(customTiles!=_customTiles||customAttribution!=_customAttribution));
    setState((){
      _rasterId=basemap=='pmtiles'?rasterId:null;
      _pointSize=pointSize;_lineWidth=lineWidth;_symbolColor=color;_showPoints=points;_showLines=lines;_showPolygons=polygons;
      _filterField=filtering?filterField:null;_filterValue=filterJson;_selected=null;
      _labelField=labelField.isEmpty?null:labelField;_categoryField=categoryField.isEmpty?null:categoryField;_labelSize=labelSize;
      _labelEpoch++;_screenLabels.clear();
      _visible=visible;_opacity=opacity;_basemap=basemap;_customTiles=customTiles;_customAttribution=customAttribution;
      if(rebuild)_rebuildMap();
    });
    _persistPreferences();
    if(!rebuild)_schedule();
  }
  @override Widget build(BuildContext context){
    final vi=widget.controller.vi;
    final c=_camera;
    final fix=_fix;
    final zoom=c?.zoom;
    final ready=_loaded&&widget.controller.ready&&!widget.controller.busy&&!_rasterBusy;
    final styleEpoch=_styleEpoch;
    Widget control(IconData icon,String label,VoidCallback? run)=>IconButton(
      tooltip:label,onPressed:run,icon:Icon(icon),visualDensity:VisualDensity.compact,
    );
    return Stack(children:[
      Positioned.fill(child:MapLibreMap(
        key:ValueKey(_styleEpoch),
        styleString:_mapStyle(),
        initialCameraPosition:_restoreCamera??const CameraPosition(target:LatLng(10.8,106.7),zoom:4),
        onMapCreated:(map){if(mounted&&styleEpoch==_styleEpoch){_map=map;_applyFocus();}},
        onStyleLoadedCallback:(){if(!mounted||styleEpoch!=_styleEpoch)return;setState(()=>_loaded=true);_cameraIdle();_applyFocus();unawaited(_gpsMarker().catchError((Object _){}));if(_drawing!=null)unawaited(_preview().catchError((Object _){}));},
        onCameraIdle:(){if(styleEpoch==_styleEpoch)_cameraIdle();},
        onCameraMove:(_){if(styleEpoch==_styleEpoch)_hideLabels();},
        trackCameraPosition:true,
        onMapClick:(p,coord)=>unawaited(_drawing==null?_tap(p):_addVertex(coord)),
      )),
      for(final label in _screenLabels)Positioned(left:label.x,top:label.y,width:120,child:IgnorePointer(child:Text(label.text,maxLines:1,overflow:TextOverflow.ellipsis,style:TextStyle(fontSize:_labelSize,color:const Color(0xff17252a),backgroundColor:const Color(0xccffffff))))),
      const Positioned.fill(child:IgnorePointer(child:Center(child:Icon(Icons.add,size:28,shadows:[Shadow(color:Color(0xffffffff),blurRadius:3)])))),
      Positioned(top:58,bottom:84,right:8,child:SafeArea(child:Align(alignment:Alignment.topRight,child:SingleChildScrollView(
        child:Card(margin:EdgeInsets.zero,child:Column(mainAxisSize:MainAxisSize.min,children:[
          control(Icons.explore_outlined,vi?'Hướng Bắc':'North',_loaded?()=>unawaited(_moveCamera(north:true)):null),
          control(Icons.gps_fixed,vi?'Thông tin GPS':'GPS information',_loaded&&!_locating?_surveyGps:null),
          control(Icons.add,vi?'Phóng to':'Zoom in',zoom==null?null:()=>unawaited(_moveCamera(zoom:zoom+1))),
          control(Icons.remove,vi?'Thu nhỏ':'Zoom out',zoom==null?null:()=>unawaited(_moveCamera(zoom:zoom-1))),
          Padding(padding:const EdgeInsets.all(6),child:Text(zoom==null?'Z —':'Z${zoom.toStringAsFixed(1)}')),
          if(_drawing!=null)...[
            const Divider(height:1),
            control(_snapping?Icons.my_location:Icons.location_searching,vi?'Bắt điểm (loại đối tượng đang sửa)':'Snap (exclude edited feature)',_editingBusy?null:()=>setState(()=>_snapping=!_snapping)),
            control(Icons.add_location_alt_outlined,vi?'Thêm đỉnh tại tâm':'Add center vertex',_editingBusy||c==null?null:()=>unawaited(_addVertex(c.target))),
            control(Icons.pin_drop_outlined,vi?'Thêm đỉnh GPS':'Add GPS vertex',_editingBusy||fix==null?null:()=>unawaited(_addVertex(LatLng(fix.latitude,fix.longitude),exact:true))),
            control(Icons.edit_location_alt_outlined,vi?'Nhập tọa độ':'Enter coordinates',_editingBusy?null:()=>unawaited(_coordinateVertex())),
            if(_replaceId!=null)...[
              control(Icons.chevron_left,vi?'Đỉnh trước':'Previous vertex',_editingBusy||_vertexIndex==0?null:(){setState(()=>_vertexIndex--);unawaited(_preview());}),
              control(Icons.chevron_right,vi?'Đỉnh sau':'Next vertex',_editingBusy||_vertexIndex>=_vertices.length-1?null:(){setState(()=>_vertexIndex++);unawaited(_preview());}),
              if(_structured!=null&&_structured!.paths.length>1)...[
                control(Icons.skip_previous,vi?'Phần/vòng trước':'Previous part/ring',_editingBusy||_partIndex==0?null:()=>_changePart(_partIndex-1)),
                control(Icons.skip_next,vi?'Phần/vòng sau':'Next part/ring',_editingBusy||_partIndex>=_structured!.paths.length-1?null:()=>_changePart(_partIndex+1)),
              ],
              if(_structured?.type!='Point')control(Icons.add,vi?'Chèn sau đỉnh chọn':'Insert after selected vertex',_editingBusy||!_canInsert?null:()=>setState(()=>_insertVertex=!_insertVertex)),
            ],
            control(Icons.undo,_replaceId==null?(vi?'Xóa đỉnh cuối':'Remove last vertex'):(vi?'Xóa đỉnh đang chọn':'Remove selected vertex'),_editingBusy||_vertices.isEmpty||(_replaceId!=null&&_vertices.length<=_minimumVertices)?null:(){
              setState((){if(_replaceId==null){_vertices.removeLast();}else{_vertices.removeAt(_vertexIndex);_vertexIndex=math.min(_vertexIndex,_vertices.length-1).toInt();_insertVertex=false;}});
              unawaited(_preview());
            }),
            if(!_isMeasurement)control(Icons.check,vi?'Lưu':'Save',_editingBusy?null:()=>unawaited(_endDraft(true))),
            control(Icons.close,vi?'Hủy':'Cancel',_editingBusy?null:()=>unawaited(_endDraft(false))),
          ],
        ])),
      )))),
      Positioned(bottom:12,right:8,child:SafeArea(top:false,child:Card(margin:EdgeInsets.zero,child:Column(mainAxisSize:MainAxisSize.min,children:[
        control(Icons.add_circle_outline,vi?'Tạo điểm / đường / vùng':'Create point / line / polygon',ready&&_drawing==null?_startDraft:null),
        control(Icons.my_location,vi?'Về vị trí GPS':'Locate GPS',_loaded&&!_locating?()=>unawaited(_locate()):null),
      ])))),
      Positioned(bottom:12,left:8,right:72,child:SafeArea(top:false,child:Align(alignment:Alignment.bottomLeft,child:Card(margin:EdgeInsets.zero,child:Padding(
        padding:const EdgeInsets.all(8),
        child:Column(mainAxisSize:MainAxisSize.min,crossAxisAlignment:CrossAxisAlignment.start,children:[
          if(_basemap=='osm')const Text('© OpenStreetMap contributors',style:TextStyle(fontSize:10)),
          if(_basemap=='pmtiles')Text(_rasterMeta?['attribution']?.toString()??(vi?'Đang mở lại bản đồ offline':'Reopening offline map'),style:const TextStyle(fontSize:10),maxLines:2,overflow:TextOverflow.ellipsis),
          if(_basemap=='custom')Text(_customAttribution,style:const TextStyle(fontSize:10),maxLines:2,overflow:TextOverflow.ellipsis),
          InkWell(onTap:ready&&_drawing==null?()=>unawaited(_transformCenter()):null,child:Text(c==null?'WGS84 · —':'WGS84 · ${c.target.longitude.toStringAsFixed(6)}, ${c.target.latitude.toStringAsFixed(6)}',style:Theme.of(context).textTheme.bodySmall)),
          if(_locating)Text(vi?'Đang lấy GPS…':'Locating…'),
          if(fix!=null)Text('GPS: ${fix.longitude.toStringAsFixed(6)}, ${fix.latitude.toStringAsFixed(6)} · ±${fix.accuracy.toStringAsFixed(1)} m',style:Theme.of(context).textTheme.bodySmall),
          if(_isMeasurement)Text(_measurementLabel(vi),style:Theme.of(context).textTheme.bodySmall),
          if(_structured!=null&&_structured!.paths.length>1)Text('${vi?'Phần/vòng':'Part/ring'} ${_partIndex+1}/${_structured!.paths.length}'),
          if(_replaceId!=null)Text('${vi?'Đỉnh':'Vertex'} ${_vertexIndex+1}/${_vertices.length} · ${_insertVertex?(vi?'Chèn':'Insert'):(vi?'Chạm để di chuyển':'Tap to move')}'),
          if(_selected!=null&&_drawing==null)TextButton(onPressed:ready&&!_editingBusy?_selectedTools:null,child:Text(vi?'Công cụ đối tượng':'Feature tools')),
          if(_destination!=null)Row(mainAxisSize:MainAxisSize.min,children:[
            Flexible(child:Text(fix==null?(vi?'Đã đặt đích · cần GPS mới':'Destination set · acquire GPS'):
              '${Geolocator.distanceBetween(fix.latitude,fix.longitude,_destination!.latitude,_destination!.longitude).toStringAsFixed(1)} m · ${((Geolocator.bearingBetween(fix.latitude,fix.longitude,_destination!.latitude,_destination!.longitude)+360)%360).toStringAsFixed(0)}°',
              style:Theme.of(context).textTheme.bodySmall)),
            IconButton(tooltip:vi?'Xóa đích':'Clear destination',onPressed:()=>unawaited(_clearWaypoint()),icon:const Icon(Icons.close,size:18),visualDensity:VisualDensity.compact),
          ]),
          if(_filterField!=null)Text(vi?'Đang lọc: $_filterField':'Filter: $_filterField',maxLines:1,overflow:TextOverflow.ellipsis),
          if(_gpsError!=null)Text(_gpsError!,style:Theme.of(context).textTheme.bodySmall),
          Text(_failed?(vi?'Lỗi tải lớp local':'Local layer unavailable'):_truncated?(vi?'Giới hạn hiển thị · phóng to':'Display limit · zoom in'):_drawing!=null?'${_drawing!} · ${_vertices.length}':_selected!=null?'ID: ${_selected!}':(vi?'GeoPackage cục bộ':'Local GeoPackage'),maxLines:2,overflow:TextOverflow.ellipsis,style:Theme.of(context).textTheme.bodySmall),
        ]),
      ))))),
    ]);
  }
}
