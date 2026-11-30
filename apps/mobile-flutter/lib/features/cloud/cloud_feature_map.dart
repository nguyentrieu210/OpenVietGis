import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;
import 'package:material_ui/material_ui.dart';
import 'package:maplibre_gl/maplibre_gl.dart';

/// Render only checked online geometry and opaque feature IDs, never attributes,
/// credentials or external basemap URLs. The owning screen removes this view
/// on background, expiry, invalidation, or project/layer change.
Map<String,dynamic> cloudMapCollection(List<Map<String,dynamic>> rows){
 if(rows.length>200)throw StateError('MAP_FEATURE_LIMIT');
 final features=<Map<String,dynamic>>[],ids=<String>{};
 var vertices=0;
 for(final row in rows){
  final id=row['feature_id'],g=row['geometry'];
  if(id is! String||!RegExp(r'^[A-Za-z0-9_-]{1,128}||!['Point','MultiPoint','LineString','MultiLineString','Polygon','MultiPolygon'].contains(g['type']))throw StateError('MAP_FEATURE');
  final type=g['type'] as String;
  List<double> point(dynamic v){
   if(v is! List||v.length!=2||v.any((x)=>x is! num))throw StateError('MAP_COORDINATE');
   final x=(v[0] as num).toDouble(),y=(v[1] as num).toDouble();
   if(!x.isFinite||!y.isFinite||x.abs()>180||y.abs()>85.05112878||++vertices>819200)throw StateError('MAP_COORDINATE');
   return [x,y];
  }
  List<List<double>> line(dynamic v,{bool ring=false}){
   if(v is! List||v.length<(ring?4:2))throw StateError('MAP_LINE');
   final p=v.map(point).toList();
   if(ring&&(p.first[0]!=p.last[0]||p.first[1]!=p.last[1]))throw StateError('MAP_RING');
   for(var i=1;i<p.length;i++){if((p[i][0]-p[i-1][0]).abs()>180)throw StateError('MAP_DATELINE');}
   return p;
  }
  List<T> many<T>(dynamic v,T Function(dynamic) parse){
   if(v is! List||v.isEmpty)throw StateError('MAP_PARTS');
   return v.map(parse).toList();
  }
  List<List<List<double>>> polygon(dynamic v)=>many(v,(p)=>line(p,ring:true));
  final c=g['coordinates'];
  final coords=switch(type){
   'Point'=>point(c),'MultiPoint'=>many(c,point),'LineString'=>line(c),
   'MultiLineString'=>many(c,(p)=>line(p)),'Polygon'=>polygon(c),
   'MultiPolygon'=>many(c,polygon),_=>throw StateError('MAP_TYPE'),
  };
  features.add({'type':'Feature','id':id,'properties':{'fid':id},'geometry':{'type':type,'coordinates':coords}});
 }
 return {'type':'FeatureCollection','features':features};
}

({double west,double south,double east,double north})? cloudMapBounds(Map<String,dynamic> collection){
 double? west,south,east,north;
 void visit(dynamic c){
  if(c is! List||c.isEmpty)return;
  if(c.length==2&&c[0] is num&&c[1] is num){
   final x=(c[0] as num).toDouble(),y=(c[1] as num).toDouble();
   west=west==null?x:math.min(west!,x);east=east==null?x:math.max(east!,x);
   south=south==null?y:math.min(south!,y);north=north==null?y:math.max(north!,y);
  }else{for(final v in c){visit(v);}}
 }
 for(final f in collection['features'] as List){visit(f['geometry']['coordinates']);}
 if(west==null)return null;
 return (west:west!,south:south!,east:east!,north:north!);
}

const _cloudStyle=<String,dynamic>{
 'version':8,'sources':{'cloud':{'type':'geojson','data':{'type':'FeatureCollection','features':[]}}},
 'layers':[
  {'id':'background','type':'background','paint':{'background-color':'#e9efed'}},
  {'id':'cloud-fill','type':'fill','source':'cloud','filter':['==',['geometry-type'],'Polygon'],'paint':{'fill-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1976d2'],'fill-opacity':0.35}},
  {'id':'cloud-line','type':'line','source':'cloud','filter':['in',['geometry-type'],['literal',['LineString','Polygon']]],'paint':{'line-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1565c0'],'line-width':2.5}},
  {'id':'cloud-point','type':'circle','source':'cloud','filter':['==',['geometry-type'],'Point'],'paint':{'circle-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1565c0'],'circle-radius':6,'circle-stroke-color':'#ffffff','circle-stroke-width':1.5}},
 ]
};

class CloudFeatureMap extends StatefulWidget{
 final List<Map<String,dynamic>> rows;
 final bool vi,partial;
 final ValueChanged<String?> onSelected;
 const CloudFeatureMap({super.key,required this.rows,required this.vi,required this.partial,required this.onSelected});
 @override State<CloudFeatureMap> createState()=>_CloudFeatureMapState();
}
class _CloudFeatureMapState extends State<CloudFeatureMap>{
 MapLibreMapController? _map;
 bool _ready=false,_failed=false;
 int _epoch=0;
 String? _selected;
 late final Map<String,dynamic> _collection;
 late final CameraPosition _initial;
 @override void initState(){
  super.initState();
  try{
   _collection=cloudMapCollection(widget.rows);
   final bounds=cloudMapBounds(_collection);
   _initial=bounds==null?const CameraPosition(target:LatLng(0,0),zoom:1):CameraPosition(target:LatLng((bounds.south+bounds.north)/2,(bounds.west+bounds.east)/2),zoom:bounds.west==bounds.east&&bounds.south==bounds.north?16:2);
  }catch(_){
   _failed=true;
  }
 }
 @override void dispose(){_epoch++;_ready=false;_map=null;super.dispose();}
 Future<void> _fit()async{
  final m=_map,epoch=_epoch;if(m==null||!_ready||_failed)return;
  final b=cloudMapBounds(_collection);if(b==null)return;
  try{
   if(b.west==b.east&&b.south==b.north){await m.animateCamera(CameraUpdate.newLatLngZoom(LatLng(b.south,b.west),16));}
   else{
    // Use padded extent; longitude span >180 is shown conservatively as world.
    final w=b.west,e=b.east;
    if(e-w>180){await m.animateCamera(CameraUpdate.newLatLngZoom(LatLng(0,0),1));}
    else{
     final south=math.max(-85.05,b.south-0.00001),north=math.min(85.05,b.north+0.00001);
     final west=math.max(-180.0,w-0.00001),east=math.min(180.0,e+0.00001);
     if(south>=north||west>=east){await m.animateCamera(CameraUpdate.newLatLngZoom(LatLng((b.south+b.north)/2,(w+e)/2),12));}
     else{await m.animateCamera(CameraUpdate.newLatLngBounds(LatLngBounds(southwest:LatLng(south,west),northeast:LatLng(north,east)),left:24,top:24,right:24,bottom:24));}
    }
   }
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_failed=true);}
 }
 Future<void> _load()async{
  final m=_map,epoch=++_epoch;
  if(m==null||_failed)return;
  try{
   await m.setGeoJsonSource('cloud',_collection);
   if(!mounted||epoch!=_epoch)return;
   setState(()=>_ready=true);
   await _fit();
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_failed=true);}
 }
 Future<void> _pick(dynamic p)async{
  final m=_map,epoch=++_epoch;
  if(m==null||!_ready||_failed)return;
  try{
   final hits=await m.queryRenderedFeatures(p,['cloud-point','cloud-line','cloud-fill'],null);
   if(!mounted||epoch!=_epoch)return;
   String? id;
   for(final hit in hits){
    if(hit is! Map)continue;
    final props=hit['properties'],candidate=props is Map?props['fid']:hit['id'];
    if(candidate is String&&widget.rows.any((r)=>r['feature_id']==candidate)){id=candidate;break;}
   }
   final old=_selected;
   if(old!=null)await m.removeFeatureState('cloud',featureId:old);
   if(!mounted||epoch!=_epoch)return;
   if(id!=null)await m.setFeatureState('cloud',id,{'selected':true});
   if(!mounted||epoch!=_epoch)return;
   _selected=id;widget.onSelected(id);
  }catch(_){if(mounted&&epoch==_epoch){widget.onSelected(null);setState(()=>_failed=true);}}
 }
 @override Widget build(BuildContext context){
  if(_failed)return SizedBox(height:100,child:Center(child:Text(widget.vi?'Không hiển thị được hình học trong phạm vi bản đồ.':'Geometry cannot be displayed in the map domain.')));
  return SizedBox(height:320,child:Stack(children:[
   Positioned.fill(child:MapLibreMap(styleString:jsonEncode(_cloudStyle),initialCameraPosition:_initial,onMapCreated:(m){if(mounted)_map=m;},onStyleLoadedCallback:()=>unawaited(_load()),onMapClick:(p,_)=>unawaited(_pick(p)))),
   Positioned(top:8,right:8,child:Card(child:IconButton(tooltip:widget.vi?'Vừa vùng dữ liệu':'Fit loaded extent',onPressed:_ready?()=>unawaited(_fit()):null,icon:const Icon(Icons.center_focus_strong)))),
   Positioned(left:8,bottom:8,right:8,child:IgnorePointer(child:Card(child:Padding(padding:const EdgeInsets.all(8),child:Text(widget.vi?'Cloud · WGS84 · Chỉ đọc · ${widget.rows.length} đối tượng${widget.partial?' (chưa tải hết)':''}':'Cloud · WGS84 · Read only · ${widget.rows.length} features${widget.partial?' (partial)':''}'))))),
  ]));
 }
}
).hasMatch(id)||!ids.add(id)||g is! Map||!['Point','MultiPoint','LineString','MultiLineString','Polygon','MultiPolygon'].contains(g['type']))throw StateError('MAP_FEATURE');
  final type=g['type'] as String;
  List<double> point(dynamic v){
   if(v is! List||v.length!=2||v.any((x)=>x is! num))throw StateError('MAP_COORDINATE');
   final x=(v[0] as num).toDouble(),y=(v[1] as num).toDouble();
   if(!x.isFinite||!y.isFinite||x.abs()>180||y.abs()>85.05112878||++vertices>819200)throw StateError('MAP_COORDINATE');
   return [x,y];
  }
  List<List<double>> line(dynamic v,{bool ring=false}){
   if(v is! List||v.length<(ring?4:2))throw StateError('MAP_LINE');
   final p=v.map(point).toList();
   if(ring&&(p.first[0]!=p.last[0]||p.first[1]!=p.last[1]))throw StateError('MAP_RING');
   for(var i=1;i<p.length;i++){if((p[i][0]-p[i-1][0]).abs()>180)throw StateError('MAP_DATELINE');}
   return p;
  }
  List<T> many<T>(dynamic v,T Function(dynamic) parse){
   if(v is! List||v.isEmpty)throw StateError('MAP_PARTS');
   return v.map(parse).toList();
  }
  List<List<List<double>>> polygon(dynamic v)=>many(v,(p)=>line(p,ring:true));
  final c=g['coordinates'];
  final coords=switch(type){
   'Point'=>point(c),'MultiPoint'=>many(c,point),'LineString'=>line(c),
   'MultiLineString'=>many(c,(p)=>line(p)),'Polygon'=>polygon(c),
   'MultiPolygon'=>many(c,polygon),_=>throw StateError('MAP_TYPE'),
  };
  features.add({'type':'Feature','id':id,'properties':{'fid':id},'geometry':{'type':type,'coordinates':coords}});
 }
 return {'type':'FeatureCollection','features':features};
}

({double west,double south,double east,double north})? cloudMapBounds(Map<String,dynamic> collection){
 double? west,south,east,north;
 void visit(dynamic c){
  if(c is! List||c.isEmpty)return;
  if(c.length==2&&c[0] is num&&c[1] is num){
   final x=(c[0] as num).toDouble(),y=(c[1] as num).toDouble();
   west=west==null?x:math.min(west!,x);east=east==null?x:math.max(east!,x);
   south=south==null?y:math.min(south!,y);north=north==null?y:math.max(north!,y);
  }else{for(final v in c){visit(v);}}
 }
 for(final f in collection['features'] as List){visit(f['geometry']['coordinates']);}
 if(west==null)return null;
 return (west:west!,south:south!,east:east!,north:north!);
}

const _cloudStyle=<String,dynamic>{
 'version':8,'sources':{'cloud':{'type':'geojson','data':{'type':'FeatureCollection','features':[]}}},
 'layers':[
  {'id':'background','type':'background','paint':{'background-color':'#e9efed'}},
  {'id':'cloud-fill','type':'fill','source':'cloud','filter':['==',['geometry-type'],'Polygon'],'paint':{'fill-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1976d2'],'fill-opacity':0.35}},
  {'id':'cloud-line','type':'line','source':'cloud','filter':['in',['geometry-type'],['literal',['LineString','Polygon']]],'paint':{'line-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1565c0'],'line-width':2.5}},
  {'id':'cloud-point','type':'circle','source':'cloud','filter':['==',['geometry-type'],'Point'],'paint':{'circle-color':['case',['boolean',['feature-state','selected'],false],'#f57c00','#1565c0'],'circle-radius':6,'circle-stroke-color':'#ffffff','circle-stroke-width':1.5}},
 ]
};

class CloudFeatureMap extends StatefulWidget{
 final List<Map<String,dynamic>> rows;
 final bool vi,partial;
 final ValueChanged<String?> onSelected;
 const CloudFeatureMap({super.key,required this.rows,required this.vi,required this.partial,required this.onSelected});
 @override State<CloudFeatureMap> createState()=>_CloudFeatureMapState();
}
class _CloudFeatureMapState extends State<CloudFeatureMap>{
 MapLibreMapController? _map;
 bool _ready=false,_failed=false;
 int _epoch=0;
 String? _selected;
 late final Map<String,dynamic> _collection;
 late final CameraPosition _initial;
 @override void initState(){
  super.initState();
  try{
   _collection=cloudMapCollection(widget.rows);
   final bounds=cloudMapBounds(_collection);
   _initial=bounds==null?const CameraPosition(target:LatLng(0,0),zoom:1):CameraPosition(target:LatLng((bounds.south+bounds.north)/2,(bounds.west+bounds.east)/2),zoom:bounds.west==bounds.east&&bounds.south==bounds.north?16:2);
  }catch(_){
   _failed=true;
  }
 }
 @override void dispose(){_epoch++;_ready=false;_map=null;super.dispose();}
 Future<void> _fit()async{
  final m=_map,epoch=_epoch;if(m==null||!_ready||_failed)return;
  final b=cloudMapBounds(_collection);if(b==null)return;
  try{
   if(b.west==b.east&&b.south==b.north){await m.animateCamera(CameraUpdate.newLatLngZoom(LatLng(b.south,b.west),16));}
   else{
    // Use padded extent; longitude span >180 is shown conservatively as world.
    final w=b.west,e=b.east;
    if(e-w>180){await m.animateCamera(CameraUpdate.newLatLngZoom(LatLng(0,0),1));}
    else{await m.animateCamera(CameraUpdate.newLatLngBounds(LatLngBounds(southwest:LatLng(b.south,w),northeast:LatLng(b.north,e)),left:24,top:24,right:24,bottom:24));}
   }
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_failed=true);}
 }
 Future<void> _load()async{
  final m=_map,epoch=++_epoch;
  if(m==null||_failed)return;
  try{
   await m.setGeoJsonSource('cloud',_collection);
   if(!mounted||epoch!=_epoch)return;
   setState(()=>_ready=true);
   await _fit();
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_failed=true);}
 }
 Future<void> _pick(dynamic p)async{
  final m=_map,epoch=++_epoch;
  if(m==null||!_ready||_failed)return;
  try{
   final hits=await m.queryRenderedFeatures(p,['cloud-point','cloud-line','cloud-fill'],null);
   if(!mounted||epoch!=_epoch)return;
   String? id;
   for(final hit in hits){
    if(hit is! Map)continue;
    final props=hit['properties'],candidate=props is Map?props['fid']:hit['id'];
    if(candidate is String&&widget.rows.any((r)=>r['feature_id']==candidate)){id=candidate;break;}
   }
   final old=_selected;
   if(old!=null)await m.removeFeatureState('cloud',featureId:old);
   if(!mounted||epoch!=_epoch)return;
   if(id!=null)await m.setFeatureState('cloud',id,{'selected':true});
   if(!mounted||epoch!=_epoch)return;
   _selected=id;widget.onSelected(id);
  }catch(_){if(mounted&&epoch==_epoch){widget.onSelected(null);setState(()=>_failed=true);}}
 }
 @override Widget build(BuildContext context){
  if(_failed)return SizedBox(height:100,child:Center(child:Text(widget.vi?'Không hiển thị được hình học trong phạm vi bản đồ.':'Geometry cannot be displayed in the map domain.')));
  return SizedBox(height:320,child:Stack(children:[
   Positioned.fill(child:MapLibreMap(styleString:jsonEncode(_cloudStyle),initialCameraPosition:_initial,onMapCreated:(m){if(mounted)_map=m;},onStyleLoadedCallback:()=>unawaited(_load()),onMapClick:(p,_)=>unawaited(_pick(p)))),
   Positioned(top:8,right:8,child:Card(child:IconButton(tooltip:widget.vi?'Vừa vùng dữ liệu':'Fit loaded extent',onPressed:_ready?()=>unawaited(_fit()):null,icon:const Icon(Icons.center_focus_strong)))),
   Positioned(left:8,bottom:8,right:8,child:IgnorePointer(child:Card(child:Padding(padding:const EdgeInsets.all(8),child:Text(widget.vi?'Cloud · WGS84 · Chỉ đọc · ${widget.rows.length} đối tượng${widget.partial?' (chưa tải hết)':''}':'Cloud · WGS84 · Read only · ${widget.rows.length} features${widget.partial?' (partial)':''}'))))),
  ]));
 }
}
