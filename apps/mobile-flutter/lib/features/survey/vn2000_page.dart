import 'dart:async';
import 'dart:convert';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

/// Native VN-2000 projection only. Never assigns a WGS84 datum or provenance.
class Vn2000Page extends StatefulWidget{
 const Vn2000Page({super.key});
 @override State<Vn2000Page> createState()=>_Vn2000PageState();
}
class _Vn2000PageState extends State<Vn2000Page>{
 final _x=TextEditingController(),_y=TextEditingController();
 final _form=GlobalKey<FormState>();
 Map<String,dynamic>? _catalog;
 int _source=4756,_target=5899;
 bool _busy=true;
 String? _error;
 List<double>? _result;
 @override void initState(){super.initState();unawaited(_load());}
 @override void dispose(){_x.dispose();_y.dispose();super.dispose();}
 Future<void> _load()async{
  try{
   final data=jsonDecode(await surveyVn2000Catalog()) as Map<String,dynamic>;
   if(mounted)setState(()=>_catalog=data);
  }catch(_){if(mounted)setState(()=>_error='Không đọc được danh mục CRS từ Core.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 List<Map<String,dynamic>> get _zones=>(_catalog?['zones'] as List? ?? []).cast<Map<String,dynamic>>();
 String _label(Map<String,dynamic> z){
  final meridian=(z['central_meridian'] as num).toDouble();
  final d=meridian.floor(),m=((meridian-d)*60).round();
  return 'EPSG:${z['code']} · ${z['scale_factor']==0.9996?'UTM':'TM-3'} · $d°$m′';
 }
 void _invalidate(){setState((){_result=null;_error=null;});}
 String? _validate(String? text){
  final v=double.tryParse(text?.trim()??'');
  return v==null||!v.isFinite?'Nhập giá trị số hữu hạn':null;
 }
 Future<void> _convert()async{
  if(_busy||_catalog==null||!_form.currentState!.validate())return;
  final source=_source,target=_target;
  final x=double.parse(_x.text.trim()),y=double.parse(_y.text.trim());
  setState((){_busy=true;_error=null;_result=null;});
  try{
   final result=await projectSurveyVn2000(sourceEpsg:source,targetEpsg:target,x:x,y:y);
   if(result.length!=2||result.any((v)=>!v.isFinite))throw StateError('INVALID_RESULT');
   if(mounted)setState(()=>_result=result.toList());
  }catch(_){if(mounted)setState(()=>_error='Tọa độ ngoài miền hợp lệ hoặc phép chiếu không được Core hỗ trợ. Kiểm tra đúng CRS nguồn và thứ tự X/Y.');}
  finally{if(mounted)setState(()=>_busy=false);}
 }
 Widget _crs(String label,int code,ValueChanged<int> change)=>DropdownButtonFormField<int>(
  key:ValueKey('$label-$code'),
  initialValue:code,isExpanded:true,decoration:InputDecoration(labelText:label),
  items:[
   const DropdownMenuItem(value:4756,child:Text('EPSG:4756 · VN-2000 kinh/vĩ độ')),
   for(final z in _zones)DropdownMenuItem(value:z['code'] as int,child:Text(_label(z))),
  ],
  onChanged:_busy?(null):(v){if(v!=null)change(v);},
 );
 Widget _profile(int code){
  if(code==4756)return const Text('Datum VN-2000 · X kinh độ, Y vĩ độ (độ).');
  final z=_zones.firstWhere((v)=>v['code']==code);
  final b=z['bounds'] as List;
  return Text('k₀ = ${z['scale_factor']} · False Easting 500.000 m · False Northing 0 m\nMiền kinh/vĩ độ: ${b[0]}, ${b[1]} — ${b[2]}, ${b[3]}');
 }
 @override Widget build(BuildContext context)=>Scaffold(
  appBar:AppBar(title:const Text('VN-2000 · chuyển múi chiếu')),
  body:ListView(padding:const EdgeInsets.all(16),children:[
   const Text('Chuyển đổi toán học trong cùng datum VN-2000. Không dùng công cụ này để chuyển GPS WGS84 sang VN-2000; không tự xác định tỉnh hoặc kinh tuyến theo vị trí.'),
   if(_catalog!=null)...[
    Text('Danh mục Core: ${_zones.length} hệ chiếu · ${_catalog!['registry_version']}'),
    const SizedBox(height:12),
    Form(key:_form,child:Column(crossAxisAlignment:CrossAxisAlignment.stretch,children:[
     _crs('CRS nguồn',_source,(v){setState((){_source=v;_result=null;_error=null;_x.clear();_y.clear();});}),
     _profile(_source),
     const SizedBox(height:12),
     TextFormField(controller:_x,enabled:!_busy,validator:_validate,onChanged:(_)=>_invalidate(),decoration:InputDecoration(labelText:_source==4756?'X · Kinh độ (độ)':'X · Easting (m)'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true)),
     TextFormField(controller:_y,enabled:!_busy,validator:_validate,onChanged:(_)=>_invalidate(),decoration:InputDecoration(labelText:_source==4756?'Y · Vĩ độ (độ)':'Y · Northing (m)'),keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true)),
     const SizedBox(height:12),
     _crs('CRS đích',_target,(v)=>setState((){_target=v;_result=null;_error=null;})),
     _profile(_target),
     const SizedBox(height:12),
     FilledButton(onPressed:_busy?null:_convert,child:const Text('Chuyển tọa độ bằng Rust')),
    ])),
    if(_result!=null)Card(child:Padding(padding:const EdgeInsets.all(12),child:Column(crossAxisAlignment:CrossAxisAlignment.start,children:[
     Text('EPSG:$_target'),
     SelectableText('X: ${_result![0].toStringAsFixed(_target==4756?8:3)}\nY: ${_result![1].toStringAsFixed(_target==4756?8:3)}'),
     const Text('Kết quả phép chiếu, không phải chứng nhận độ chính xác trắc địa.'),
     TextButton(onPressed:_busy?null:(){final p=_result!;setState((){final old=_source;_source=_target;_target=old;_x.text=p[0].toString();_y.text=p[1].toString();_result=null;});},child:const Text('Dùng kết quả để chuyển ngược')),
    ]))),
   ],
   if(_busy)const LinearProgressIndicator(),
   if(_error!=null)Text(_error!),
  ]),
 );
}
