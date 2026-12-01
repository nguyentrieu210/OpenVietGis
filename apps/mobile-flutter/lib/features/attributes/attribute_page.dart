import 'dart:convert';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_ui/openvietgis_ui.dart' show OvgButton;
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/features/survey/survey_form.dart';
class AttributePage extends StatefulWidget{
 final WorkspaceController controller;
 const AttributePage({super.key,required this.controller});
 @override State<AttributePage> createState()=>_AttributePageState();
}
class _AttributePageState extends State<AttributePage>{
 final _search=TextEditingController();
 final _rows=<Map<String,dynamic>>[];
 String _cursor='0',_query='';
 bool _busy=false,_end=false;
 String? _error;
 @override void initState(){super.initState();_load(true);}
 @override void dispose(){_search.dispose();super.dispose();}
 Future<void> _load(bool reset)async{
   if(_busy)return;
   setState((){_busy=true;_error=null;if(reset){_cursor='0';_rows.clear();_query=_search.text;_end=false;}});
   try{
     final v=jsonDecode(await widget.controller.local.attributePage(after:_cursor,limit:100,contains:_query)) as List;
     if(!mounted)return;
     setState((){_rows.addAll(v.cast<Map<String,dynamic>>());if(v.isNotEmpty){_cursor=v.last['fid'].toString();}else{_end=true;}});
   }catch(e){if(mounted)setState(()=>_error=e.toString());}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _configureSchema()async{
   if(_busy||widget.controller.busy)return;
   final c=widget.controller,scope=c.selected,vi=c.vi;
   setState(()=>_busy=true);
   try{
     final raw=jsonDecode(await c.local.attributeSchemaJson());
     if(!mounted||scope!=c.selected)return;
     final fields=raw is List?raw.cast<Map<String,dynamic>>().map((f)=>Map<String,dynamic>.from(f)).toList():<Map<String,dynamic>>[];
     final proposed=await showDialog<List<Map<String,dynamic>>>(context:context,builder:(d)=>StatefulBuilder(builder:(context,refresh)=>AlertDialog(
       title:Text(vi?'Cấu hình biểu mẫu':'Configure survey form'),
       content:SizedBox(width:420,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
         Text(vi?'Schema đóng: chỉ cho phép các trường đã khai báo. Core kiểm tra toàn bộ dữ liệu hiện có; thay đổi thành công sẽ xóa lịch sử Undo/Redo cũ.':'Closed schema: only declared fields are allowed. Core validates all existing data; a successful change clears previous Undo/Redo history.'),
         for(var i=0;i<fields.length;i++)Card(key:ValueKey(fields[i]),child:Padding(padding:const EdgeInsets.all(8),child:Column(children:[
           TextFormField(initialValue:fields[i]['name'] as String,onChanged:(v)=>fields[i]['name']=v.trim(),decoration:InputDecoration(labelText:vi?'Tên trường':'Field name')),
           DropdownButton<String>(value:fields[i]['kind'] as String,isExpanded:true,items:const [DropdownMenuItem(value:'text',child:Text('Text')),DropdownMenuItem(value:'integer',child:Text('Integer')),DropdownMenuItem(value:'number',child:Text('Number')),DropdownMenuItem(value:'boolean',child:Text('Boolean'))],onChanged:(v){if(v!=null)refresh((){fields[i]['kind']=v;fields[i]['max_length']=null;fields[i]['min']=null;fields[i]['max']=null;});}),
           if(fields[i]['kind']=='text')TextFormField(
             key:ValueKey('length-$i'),
             initialValue:fields[i]['max_length']?.toString()??'',
             decoration:InputDecoration(labelText:vi?'Số ký tự tối đa (tùy chọn)':'Maximum characters (optional)'),
             keyboardType:TextInputType.number,
             onChanged:(v)=>fields[i]['max_length']=v.trim().isEmpty?null:int.tryParse(v.trim())??-1,
           ),
           if(fields[i]['kind']=='number'||fields[i]['kind']=='integer')
             for(final bound in ['min','max'])TextFormField(
               key:ValueKey('$bound-$i'),
               initialValue:fields[i][bound]?.toString()??'',
               decoration:InputDecoration(labelText:bound=='min'?(vi?'Giá trị nhỏ nhất':'Minimum'):(vi?'Giá trị lớn nhất':'Maximum')),
               keyboardType:const TextInputType.numberWithOptions(decimal:true,signed:true),
               onChanged:(v)=>fields[i][bound]=v.trim().isEmpty?null:double.tryParse(v.trim())??double.nan,
             ),
           SwitchListTile(title:Text(vi?'Bắt buộc':'Required'),value:fields[i]['required']==true,onChanged:(v)=>refresh(()=>fields[i]['required']=v)),
           TextButton(onPressed:()=>refresh(()=>fields.removeAt(i)),child:Text(vi?'Bỏ trường':'Remove field')),
         ]))),
         TextButton(onPressed:fields.length>=128?null:()=>refresh(()=>fields.add({'name':'','kind':'text','required':false})),child:Text(vi?'Thêm trường':'Add field')),
       ]))),
       actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),FilledButton(onPressed:(){
         final names=fields.map((f)=>f['name'] as String).toList();
         if(names.isEmpty||names.any((n)=>n.isEmpty||n.length>128)||names.toSet().length!=names.length||
           fields.any((f){
             final len=f['max_length'],min=f['min'],max=f['max'];
             return (len is num&&(len<0||len>65536))||(min is num&&!min.isFinite)||(max is num&&!max.isFinite)||(min is num&&max is num&&min>max);
           })){
           ScaffoldMessenger.of(this.context).showSnackBar(SnackBar(content:Text(vi?'Tên trường hoặc giới hạn không hợp lệ':'Invalid field names or constraints')));return;
         }
         Navigator.pop(d,fields);
       },child:Text(vi?'Áp dụng':'Apply'))],
     )));
     if(proposed==null||!mounted||scope!=c.selected)return;
     final confirm=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:Text(vi?'Xác nhận thay đổi schema':'Confirm schema change'),content:Text(vi?'Nếu hợp lệ, Core sẽ xóa lịch sử Undo/Redo. Không sửa hoặc xóa thuộc tính hiện có.':'If valid, Core clears Undo/Redo history. Existing attributes are not modified or deleted.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:Text(vi?'Hủy':'Cancel')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:Text(vi?'Xác nhận':'Confirm'))]));
     if(confirm!=true||!mounted||scope!=c.selected||c.busy)return;
     await c.local.setAttributeSchema(fieldsJson:jsonEncode(proposed));
     if(mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(vi?'Đã lưu schema':'Schema saved')));
   }catch(_){if(mounted)setState(()=>_error=vi?'Schema không hợp lệ hoặc xung đột dữ liệu hiện có':'Invalid schema or existing data conflict');}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _edit(Map<String,dynamic> row)async{
   if(_busy)return;
   final vi=widget.controller.vi;
   final raw=row['attributes'];
   if(raw is! Map)return;
   final original=Map<String,dynamic>.from(raw);
   final scope=widget.controller.selected;
   try{
     final schema=jsonDecode(await widget.controller.local.attributeSchemaJson());
     if(!mounted||scope!=widget.controller.selected)return;
     if(schema is List&&schema.isNotEmpty){
       final result=await showSurveyForm(context,vi:vi,fields:schema.cast<Map<String,dynamic>>(),initial:original);
       if(result==null||!mounted||scope!=widget.controller.selected)return;
       await widget.controller.updateAttributes(row['id'].toString(),row['revision'].toString(),jsonEncode(result));
       await _load(true);return;
     }
   }catch(e){if(mounted)setState(()=>_error=e.toString());return;}

   final draft=Map<String,dynamic>.from(original);
   final controllers=<String,TextEditingController>{
     for(final e in original.entries)
       if(e.value is String||e.value is num) e.key:TextEditingController(text:e.value.toString()),
   };
   final form=GlobalKey<FormState>();
   Map<String,dynamic>? value;
   try{
     value=await showDialog<Map<String,dynamic>>(context:context,builder:(d)=>StatefulBuilder(
       builder:(context,refresh)=>AlertDialog(
         title:Text(vi?'Sửa thuộc tính':'Edit attributes'),
         content:SizedBox(width:440,child:Form(key:form,child:SingleChildScrollView(child:Column(
           mainAxisSize:MainAxisSize.min,crossAxisAlignment:CrossAxisAlignment.stretch,
           children:[
             if(original.isEmpty)Text(vi?'Đối tượng chưa có trường thuộc tính.':'No attribute fields on this feature.'),
             for(final e in original.entries)
               if(e.value is bool)
                 SwitchListTile(contentPadding:EdgeInsets.zero,title:Text(e.key),value:draft[e.key] as bool,onChanged:(v)=>refresh(()=>draft[e.key]=v))
               else if(controllers.containsKey(e.key))
                 Padding(padding:const EdgeInsets.only(bottom:12),child:TextFormField(
                   controller:controllers[e.key],
                   decoration:InputDecoration(labelText:e.key),
                   keyboardType:e.value is num?const TextInputType.numberWithOptions(decimal:true,signed:true):TextInputType.text,
                   validator:(text){
                     if(e.value is! num)return null;
                     final v=e.value is int?int.tryParse(text??''):double.tryParse(text??'');
                     return v==null||!v.isFinite?(vi?'Số không hợp lệ':'Invalid number'):null;
                   },
                 ))
               else
                 ListTile(contentPadding:EdgeInsets.zero,title:Text(e.key),subtitle:Text(jsonEncode(e.value)),trailing:const Icon(Icons.lock_outline)),
           ],
         )))),
         actions:[
           TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),
           OvgButton(label:vi?'Lưu':'Save',onPressed:(){
             if(!form.currentState!.validate())return;
             for(final e in controllers.entries){
               final before=original[e.key];
               draft[e.key]=before is int?int.parse(e.value.text):before is double?double.parse(e.value.text):e.value.text;
             }
             Navigator.pop(d,draft);
           }),
         ],
       ),
     ));
   }finally{for(final c in controllers.values){c.dispose();}}
   if(value==null||!mounted)return;
   try{
     await widget.controller.updateAttributes(row['id'].toString(),row['revision'].toString(),jsonEncode(value));
     await _load(true);
   }catch(e){if(mounted)setState(()=>_error=e.toString());}
 }
 @override Widget build(BuildContext context){
   final vi=widget.controller.vi;
   return Scaffold(appBar:AppBar(title:Text(vi?'Bảng thuộc tính':'Attributes'),actions:[IconButton(tooltip:vi?'Thiết kế biểu mẫu':'Configure form',onPressed:_busy?null:_configureSchema,icon:const Icon(Icons.edit_note))]),body:Column(children:[
     Padding(padding:const EdgeInsets.all(12),child:TextField(controller:_search,maxLength:128,onSubmitted:(_)=>_load(true),decoration:InputDecoration(labelText:vi?'Tìm thuộc tính':'Filter attributes',suffixIcon:IconButton(icon:const Icon(Icons.search),onPressed:_busy?null:()=>_load(true))))),
     if(_error!=null)Text(_error!),if(_busy)const LinearProgressIndicator(),
     Expanded(child:ListView.builder(itemCount:_rows.length,itemBuilder:(context,i){final row=_rows[i];return ListTile(title:Text(row['id'].toString()),subtitle:Text(row['attributes'] is Map?(row['attributes'] as Map).entries.take(4).map((e)=>'${e.key}: ${e.value}').join(' · '):''),onTap:_busy?null:()=>_edit(row));})),
     if(!_end)TextButton(onPressed:_busy?null:()=>_load(false),child:Text(vi?'Tải thêm':'Load more')),
   ]));
 }
}
