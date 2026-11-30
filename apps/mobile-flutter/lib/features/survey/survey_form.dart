import 'package:material_ui/material_ui.dart';

/// Render native schema fields without coercing types or inventing required values.
/// Native storage remains the final authority on constraints and revisions.
Future<Map<String,dynamic>?> showSurveyForm(BuildContext context,{
 required bool vi,required List<Map<String,dynamic>> fields,
 Map<String,dynamic> initial=const {},
})async{
 final form=GlobalKey<FormState>();
 final values=Map<String,dynamic>.from(initial);
 final controllers=<String,TextEditingController>{};
 for(final f in fields){
  final name=f['name'] as String;
  if(f['kind']!='boolean')controllers[name]=TextEditingController(text:initial[name]?.toString()??'');
 }
 String? validate(Map<String,dynamic> field,String? value){
  final v=value??'',kind=field['kind'],required=field['required']==true;
  if(v.isEmpty)return required?(vi?'Bắt buộc':'Required'):null;
  if(kind=='text'){
   final max=field['max_length'];
   if(max is num&&v.runes.length>max)return vi?'Vượt chiều dài tối đa':'Exceeds maximum length';
   return null;
  }
  final n=kind=='integer'?int.tryParse(v.trim()):double.tryParse(v.trim());
  if(n==null||!n.isFinite)return vi?'Số không hợp lệ':'Invalid number';
  final min=field['min'],max=field['max'];
  if((min is num&&n<min)||(max is num&&n>max))return vi?'Ngoài khoảng cho phép':'Outside allowed range';
  return null;
 }
 try{
  return await showDialog<Map<String,dynamic>>(context:context,builder:(d)=>StatefulBuilder(builder:(context,refresh)=>AlertDialog(
   title:Text(vi?'Biểu mẫu khảo sát':'Survey form'),
   content:SizedBox(width:420,child:Form(key:form,child:SingleChildScrollView(child:Column(mainAxisSize:MainAxisSize.min,children:[
    for(final f in fields)
     if(f['kind']=='boolean')
      DropdownButtonFormField<String>(
       initialValue:values[f['name']]==true?'true':values[f['name']]==false?'false':'unset',
       decoration:InputDecoration(labelText:'${f['name']}${f['required']==true?' *':''}'),
       items:[DropdownMenuItem(value:'unset',child:Text(vi?'Chưa chọn':'Unset')),DropdownMenuItem(value:'true',child:Text(vi?'Có':'Yes')),DropdownMenuItem(value:'false',child:Text(vi?'Không':'No'))],
       validator:(v)=>f['required']==true&&(v==null||v=='unset')?(vi?'Bắt buộc':'Required'):null,
       onChanged:(v)=>refresh(()=>values[f['name'] as String]=v=='unset'?null:v=='true'),
      )
     else Padding(padding:const EdgeInsets.only(bottom:12),child:TextFormField(
       controller:controllers[f['name']],
       decoration:InputDecoration(labelText:'${f['name']}${f['required']==true?' *':''}'),
       keyboardType:f['kind']=='text'?TextInputType.text:const TextInputType.numberWithOptions(decimal:true,signed:true),
       validator:(v)=>validate(f,v),
     )),
   ])))),
   actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),
    FilledButton(onPressed:(){
     if(!form.currentState!.validate())return;
     for(final f in fields){
      final name=f['name'] as String,kind=f['kind'];
      if(kind=='boolean'){values[name]=values[name] is bool?values[name]:null;continue;}
      final v=controllers[name]!.text;
      values[name]=v.isEmpty?null:kind=='integer'?int.parse(v.trim()):kind=='number'?double.parse(v.trim()):v;
     }
     Navigator.pop(d,values);
    },child:Text(vi?'Lưu':'Save'))],
  )));
 }finally{for(final c in controllers.values){c.dispose();}}
}
