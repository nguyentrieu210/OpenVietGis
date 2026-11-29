import 'dart:convert';
import 'dart:io';
import 'dart:math' as math;
import 'dart:typed_data';
import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'src/rust/api/simple.dart';

/// Read-only local CAD / 3D preview using shared Rust parsers. Native units
/// are retained; unreferenced coordinates never become geographic features.
class SurveyAssetsPage extends StatefulWidget{
 const SurveyAssetsPage({super.key});
 @override State<SurveyAssetsPage> createState()=>_SurveyAssetsPageState();
}
class _SurveyAssetsPageState extends State<SurveyAssetsPage>{
 List<Map<String,dynamic>> _strokes=[];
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
    setState((){_points=points;_strokes=[];_min=(v['min'] as List).map((x)=>(x as num).toDouble()).toList();_max=(v['max'] as List).map((x)=>(x as num).toDouble()).toList();_count=v['count'] as int;_cloud=true;_name=result.files.single.name;_zoom=1;});
   }else{
    final rows=(value as List).cast<Map<String,dynamic>>();
    if(rows.isEmpty||rows.length>512)throw StateError('CAD_LIMIT');
    setState((){_strokes=rows;_points=[];_handle=null;_cloud=false;_name=result.files.single.name;_zoom=1;});
   }
  }catch(_){if(mounted)setState(()=>_error='Tệp vượt giới hạn hoặc không thuộc hồ sơ DXF/PLY được Core hỗ trợ.');}
  finally{if(mounted)setState(()=>_busy=false);}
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
   Text('${_strokes.length} entity · tọa độ CAD gốc · chỉ đọc'),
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
  for(final r in rows)for(final path in r['paths'] as List)for(final p in path as List){final x=(p[0] as num).toDouble(),y=(p[1] as num).toDouble();minX=minX==null?x:math.min(minX,x);maxX=maxX==null?x:math.max(maxX,x);minY=minY==null?y:math.min(minY,y);maxY=maxY==null?y:math.max(maxY,y);}
  if(minX==null)return;
  final cx=(minX+maxX!)/2,cy=(minY!+maxY!)/2,scale=math.min(size.width*0.9/math.max(maxX!-minX,1e-9),size.height*0.9/math.max(maxY!-minY!,1e-9));
  Offset pt(dynamic p)=>Offset(size.width/2+((p[0] as num).toDouble()-cx)*scale,size.height/2-((p[1] as num).toDouble()-cy)*scale);
  for(final r in rows){
   final color=r['handle']==selected?const Color(0xffe65100):const Color(0xff00695c);
   final paint=Paint()..color=color..strokeWidth=1.6..style=PaintingStyle.stroke..isAntiAlias=true;
   final whole=Path()..fillType=PathFillType.evenOdd;
   for(final path in r['paths'] as List){final points=(path as List).map(pt).toList();if(points.isEmpty)continue;
    if(points.length==1){canvas.drawCircle(points.first,3,Paint()..color=color);continue;}
    whole.moveTo(points.first.dx,points.first.dy);for(final p in points.skip(1))whole.lineTo(p.dx,p.dy);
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
