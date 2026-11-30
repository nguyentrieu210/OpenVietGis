import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'package:file_picker/file_picker.dart';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

/// Local CAD editing and read-only 3D preview using shared Rust parsers. Native units
/// are retained; unreferenced coordinates never become geographic features.
class SurveyAssetsPage extends StatefulWidget{
 const SurveyAssetsPage({super.key});
 @override State<SurveyAssetsPage> createState()=>_SurveyAssetsPageState();
}
class _SurveyAssetsPageState extends State<SurveyAssetsPage>{
 List<Map<String,dynamic>> _strokes=[];
 Uint8List? _dxf;
 final _undo=<Uint8List>[],_redo=<Uint8List>[];
 List<List<num>> _points=[];
 List<double>? _min,_max;
 String? _handle,_name,_error;
 bool _busy=false,_cloud=false;
 int _count=0;
 double _startZoom=1;
 double _yaw=0.7,_pitch=0.6,_zoom=1;
 Future<void> _pick(bool cloud)async{
  if(_busy)return;setState((){_busy=true;_error=null;});
  try{
   final result=await FilePicker.platform.pickFiles(type:FileType.custom,allowedExtensions:[cloud?'ply':'dxf'],withData:false);
   if(result==null||!mounted)return;
   final path=result.files.single.path;if(path==null)throw StateError('FILE_UNAVAILABLE');
   final f=File(path),limit=(cloud?16:4)*1024*1024;
   if(await f.length()>limit)throw StateError('FILE_LIMIT');
   final b=BytesBuilder(copy:false);
   await for(final chunk in f.openRead()){if(b.length+chunk.length>limit)throw StateError('FILE_LIMIT');b.add(chunk);}
   final bytes=b.takeBytes();
   final raw=cloud?await previewSurveyPointCloud(bytes:bytes):await previewSurveyDxf(bytes:bytes);
   if(!mounted)return;
   final value=jsonDecode(raw);
   if(cloud){
    final v=value as Map<String,dynamic>;
    final points=(v['sample'] as List).map((x)=>(x as List).cast<num>()).toList();
    if(points.isEmpty||points.length>20000)throw StateError('POINT_LIMIT');
    setState((){_points=points;_strokes=[];_dxf=null;_undo.clear();_redo.clear();_min=(v['min'] as List).map((x)=>(x as num).toDouble()).toList();_max=(v['max'] as List).map((x)=>(x as num).toDouble()).toList();_count=v['count'] as int;_cloud=true;_name=result.files.single.name;_zoom=1;});
   }else{
    final rows=(value as List).cast<Map<String,dynamic>>();
    if(rows.isEmpty||rows.length>512)throw StateError('CAD_LIMIT');
    setState((){_strokes=rows;_dxf=bytes;_undo.clear();_redo.clear();_points=[];_handle=null;_cloud=false;_name=result.files.single.name;_zoom=1;});
   }
  }catch(_){if(mounted)setState(()=>_error='Tệp vượt giới hạn hoặc không thuộc hồ sơ DXF/PLY được Core hỗ trợ.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _edit()async{
  final bytes=_dxf,handle=_handle;
  if(_busy||bytes==null||handle==null)return;
  final row=_strokes.firstWhere((r)=>r['handle']==handle);
  final kind=row['kind'];
  final operations=<String,List<String>>{'translate':['dx','dy'],if(kind=='CIRCLE'||kind=='ARC')'radius':['radius'],if(kind=='ARC')'arc_angles':['start','end'],if(kind=='POINT')'point_location':['x','y'],if(kind=='LINE')'line_endpoints':['x1','y1','x2','y2'],if(kind=='INSERT')'block_transform':['scale_x','scale_y','rotation'],if(kind=='LWPOLYLINE'||kind=='HATCH')'vertex':['path','vertex','x','y']};
  String op='translate';
  final fields=<String,TextEditingController>{for(final name in operations.values.expand((v)=>v).toSet())name:TextEditingController()};
  Map<String,dynamic>? args;
  try{args=await showDialog<Map<String,dynamic>>(context:context,builder:(d)=>StatefulBuilder(builder:(d,setLocal)=>AlertDialog(title:Text('Sửa entity $handle · $kind'),content:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
   DropdownButton<String>(value:op,items:[for(final k in operations.keys)DropdownMenuItem(value:k,child:Text(k))],onChanged:(v)=>setLocal(()=>op=v!)),
   for(final key in operations[op]!)TextField(controller:fields[key],keyboardType:const TextInputType.numberWithOptions(signed:true,decimal:true),decoration:InputDecoration(labelText:key)),
   const Text('Tọa độ và đơn vị CAD gốc. Không ghi đè tệp nguồn.'),
  ])),actions:[TextButton(onPressed:()=>Navigator.pop(d),child:const Text('Hủy')),FilledButton(onPressed:(){
   final v=<String,dynamic>{'type':op};for(final key in operations[op]!){final n=double.tryParse(fields[key]!.text);if(n==null||!n.isFinite)return;if(key=='path'||key=='vertex'){if(n<0||n!=n.truncateToDouble()||n>4096)return;v[key]=n.toInt();}else{v[key]=n;}}
   if(op=='point_location'){v['point']=[v.remove('x'),v.remove('y')];}
   if(op=='line_endpoints'){v['start']=[v.remove('x1'),v.remove('y1')];v['end']=[v.remove('x2'),v.remove('y2')];}
   Navigator.pop(d,v);
  },child:const Text('Áp dụng'))])));
  }finally{for(final c in fields.values) {
    c.dispose();
  }}
  if(!mounted||args==null||!identical(bytes,_dxf))return;
  setState(()=>_busy=true);
  try{
   final result=await editSurveyDxf(bytes:bytes,handle:handle,operationJson:jsonEncode(args));
   final rows=(jsonDecode(await previewSurveyDxf(bytes:result)) as List).cast<Map<String,dynamic>>();
   if(!mounted)return;
   setState((){_undo.add(bytes);if(_undo.length>8)_undo.removeAt(0);_redo.clear();_dxf=result;_strokes=rows;_error=null;});
  }catch(_){if(mounted)setState(()=>_error='Core từ chối chỉnh sửa; bản gốc được giữ nguyên.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _history(bool redo)async{
  final from=redo?_redo:_undo,to=redo?_undo:_redo,current=_dxf;
  if(_busy||current==null||from.isEmpty)return;
  final next=from.last;setState(()=>_busy=true);
  try{final rows=(jsonDecode(await previewSurveyDxf(bytes:next)) as List).cast<Map<String,dynamic>>();
   if(mounted)setState((){from.removeLast();to.add(current);_dxf=next;_strokes=rows;_error=null;});
  }catch(_){if(mounted)setState(()=>_error='Không khôi phục được bản CAD.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _export()async{
  final bytes=_dxf;if(_busy||bytes==null)return;
  final yes=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:const Text('Xuất bản sao DXF?'),content:const Text('Chia sẻ toàn bộ bản CAD hiện tại, không ghi đè bản gốc.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Xuất'))]));
  if(yes!=true||!mounted||!identical(bytes,_dxf))return;
  try{final dir=await (await getTemporaryDirectory()).createTemp('ovg-dxf-');final f=await File('${dir.path}/survey-edited.dxf').writeAsBytes(bytes,flush:true);await Share.shareXFiles([XFile(f.path,mimeType:'application/dxf')]);}catch(_){if(mounted)setState(()=>_error='Không xuất được DXF.');}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('CAD / 3D · Khảo sát')),body:Column(children:[
  Padding(padding:const EdgeInsets.all(12),child:Wrap(spacing:8,runSpacing:8,children:[
   OutlinedButton.icon(onPressed:_busy?null:()=>_pick(false),icon:const Icon(Icons.architecture),label:const Text('Mở DXF')),
   OutlinedButton.icon(onPressed:_busy?null:()=>_pick(true),icon:const Icon(Icons.view_in_ar),label:const Text('Mở PLY 3D')),
   if(_busy)const LinearProgressIndicator(),
   if(_name!=null)Text(_name!),if(_error!=null)Text(_error!),
  ])),
  if(!_cloud&&_strokes.isNotEmpty)...[
   Padding(padding:const EdgeInsets.symmetric(horizontal:12),child:DropdownButton<String>(isExpanded:true,value:_handle,hint:const Text('Chọn entity theo Handle'),items:[for(final s in _strokes)DropdownMenuItem(value:s['handle'] as String,child:Text('${s['handle']} · ${s['kind']} · ${s['layer']}',overflow:TextOverflow.ellipsis))],onChanged:(v)=>setState(()=>_handle=v))),
   Text('${_strokes.length} entity · tọa độ CAD gốc'),
   Wrap(spacing:6,children:[TextButton.icon(onPressed:_busy||_handle==null?null:_edit,icon:const Icon(Icons.edit),label:const Text('Sửa entity')),IconButton(tooltip:'Undo',onPressed:_busy||_undo.isEmpty?null:()=>_history(false),icon:const Icon(Icons.undo)),IconButton(tooltip:'Redo',onPressed:_busy||_redo.isEmpty?null:()=>_history(true),icon:const Icon(Icons.redo)),TextButton.icon(onPressed:_busy?null:_export,icon:const Icon(Icons.share),label:const Text('DXF'))]),
   Expanded(child:InteractiveViewer(minScale:0.25,maxScale:32,child:CustomPaint(size:Size.infinite,painter:_CadPainter(_strokes,_handle)))),
  ]else if(_cloud&&_points.isNotEmpty)...[
   Text('$_count điểm · hiển thị ${_points.length} điểm · XYZ/RGB gốc'),
   Expanded(child:GestureDetector(onScaleStart:(_){_startZoom=_zoom;},onScaleUpdate:(d){setState(()=>_zoom=(_startZoom*d.scale).clamp(0.25,12).toDouble());},child:CustomPaint(size:Size.infinite,painter:_CloudPainter(_points,_min!,_max!,_yaw,_pitch,_zoom)))),
   Row(children:[const SizedBox(width:70,child:Text('Xoay')),Expanded(child:Slider(min:-math.pi,max:math.pi,value:_yaw,onChanged:(v)=>setState(()=>_yaw=v)))]),
   Row(children:[const SizedBox(width:70,child:Text('Nghiêng')),Expanded(child:Slider(min:-math.pi/2,max:math.pi/2,value:_pitch,onChanged:(v)=>setState(()=>_pitch=v)))]),
   Row(children:[const SizedBox(width:70,child:Text('Zoom')),Expanded(child:Slider(min:0.25,max:12,value:_zoom,onChanged:(v)=>setState(()=>_zoom=v)))]),
  ]else const Expanded(child:Center(child:Text('Chọn DXF 2D hoặc COLMAP binary PLY. Không tự chuyển CRS.'))),
 ]));
}
class _CadPainter extends CustomPainter{
 final List<Map<String,dynamic>> rows;final String? selected;
 _CadPainter(this.rows,this.selected);
 @override void paint(Canvas canvas,Size size){
  canvas.drawRect(Offset.zero&size,Paint()..color=const Color(0xffedf1f0));
  double? minX,minY,maxX,maxY;
  for(final r in rows){
   for(final path in r['paths'] as List){
    for(final p in path as List){
     final x=(p[0] as num).toDouble(),y=(p[1] as num).toDouble();
     minX=minX==null?x:math.min(minX,x);maxX=maxX==null?x:math.max(maxX,x);
     minY=minY==null?y:math.min(minY,y);maxY=maxY==null?y:math.max(maxY,y);
    }
   }
  }
  if(minX==null)return;
  final cx=(minX+maxX!)/2,cy=(minY!+maxY!)/2,scale=math.min(size.width*0.9/math.max(maxX-minX,1e-9),size.height*0.9/math.max(maxY-minY,1e-9));
  Offset pt(dynamic p)=>Offset(size.width/2+((p[0] as num).toDouble()-cx)*scale,size.height/2-((p[1] as num).toDouble()-cy)*scale);
  for(final r in rows){
   final color=r['handle']==selected?const Color(0xffe65100):const Color(0xff00695c);
   final paint=Paint()..color=color..strokeWidth=1.6..style=PaintingStyle.stroke..isAntiAlias=true;
   final whole=Path()..fillType=PathFillType.evenOdd;
   for(final path in r['paths'] as List){final points=(path as List).map(pt).toList();if(points.isEmpty)continue;
    if(points.length==1){canvas.drawCircle(points.first,3,Paint()..color=color);continue;}
    whole.moveTo(points.first.dx,points.first.dy);for(final p in points.skip(1)) {
      whole.lineTo(p.dx,p.dy);
    }
    if(r['fill']==true)whole.close();
   }
   if(r['fill']==true)canvas.drawPath(whole,Paint()..color=color.withValues(alpha:0.18)..style=PaintingStyle.fill);
   canvas.drawPath(whole,paint);
  }
 }
 @override bool shouldRepaint(covariant _CadPainter old)=>old.rows!=rows||old.selected!=selected;
}
class _CloudPainter extends CustomPainter{
 final List<List<num>> points;final List<double> min,max;final double yaw,pitch,zoom;
 _CloudPainter(this.points,this.min,this.max,this.yaw,this.pitch,this.zoom);
 @override void paint(Canvas canvas,Size size){
  canvas.drawRect(Offset.zero&size,Paint()..color=const Color(0xff17252a));
  final center=List.generate(3,(i)=>(min[i]+max[i])/2),range=List.generate(3,(i)=>max[i]-min[i]).reduce(math.max);
  final scale=math.min(size.width,size.height)*0.75/math.max(range,1e-9)*zoom;
  final c=math.cos(yaw),s=math.sin(yaw),cp=math.cos(pitch),sp=math.sin(pitch);
  final projected=<({double x,double y,double z,Color color})>[];
  for(final p in points){
   final x=p[0].toDouble()-center[0],y=p[1].toDouble()-center[1],z=p[2].toDouble()-center[2],rx=x*c-y*s,ry=x*s+y*c;
   projected.add((x:rx,y:ry*cp-z*sp,z:ry*sp+z*cp,color:Color.fromARGB(255,p[3].toInt(),p[4].toInt(),p[5].toInt())));
  }
  projected.sort((a,b)=>a.z.compareTo(b.z));final paint=Paint()..strokeWidth=2..strokeCap=StrokeCap.round;
  for(final p in projected){paint.color=p.color;canvas.drawCircle(Offset(size.width/2+p.x*scale,size.height/2-p.y*scale),1.2,paint);}
 }
 @override bool shouldRepaint(covariant _CloudPainter old)=>old.points!=points||old.yaw!=yaw||old.pitch!=pitch||old.zoom!=zoom;
}
