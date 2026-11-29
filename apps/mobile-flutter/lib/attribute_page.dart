import 'dart:convert';
import 'package:material_ui/material_ui.dart';
import 'workspaces.dart';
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
 Future<void> _edit(Map<String,dynamic> row)async{
   if(_busy)return;
   final vi=widget.controller.vi;
   final raw=row['attributes'];
   if(raw is! Map)return;
   final original=Map<String,dynamic>.from(raw);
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
           FilledButton(onPressed:(){
             if(!form.currentState!.validate())return;
             for(final e in controllers.entries){
               final before=original[e.key];
               draft[e.key]=before is int?int.parse(e.value.text):before is double?double.parse(e.value.text):e.value.text;
             }
             Navigator.pop(d,draft);
           },child:Text(vi?'Lưu':'Save')),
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
   return Scaffold(appBar:AppBar(title:Text(vi?'Bảng thuộc tính':'Attributes')),body:Column(children:[
     Padding(padding:const EdgeInsets.all(12),child:TextField(controller:_search,maxLength:128,onSubmitted:(_)=>_load(true),decoration:InputDecoration(labelText:vi?'Tìm thuộc tính':'Filter attributes',suffixIcon:IconButton(icon:const Icon(Icons.search),onPressed:_busy?null:()=>_load(true))))),
     if(_error!=null)Text(_error!),if(_busy)const LinearProgressIndicator(),
     Expanded(child:ListView.builder(itemCount:_rows.length,itemBuilder:(context,i){final row=_rows[i];return ListTile(title:Text(row['id'].toString()),subtitle:Text(row['attributes'] is Map?(row['attributes'] as Map).entries.take(4).map((e)=>'${e.key}: ${e.value}').join(' · '):''),onTap:_busy?null:()=>_edit(row));})),
     if(!_end)TextButton(onPressed:_busy?null:()=>_load(false),child:Text(vi?'Tải thêm':'Load more')),
   ]));
 }
}
