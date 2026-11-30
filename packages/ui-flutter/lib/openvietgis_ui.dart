import 'dart:async';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_design_tokens/openvietgis_design_tokens.dart';
import 'src/command_catalog.g.dart';
export 'package:openvietgis_design_tokens/openvietgis_design_tokens.dart';
export 'src/command_catalog.g.dart';

typedef OvgCommandHandler=FutureOr<void> Function();
class OvgCommandRegistry {
 final String platform;final String? documentType;final Set<String> capabilities,permissions;final Map<String,OvgCommandHandler> handlers;
 const OvgCommandRegistry({required this.platform,this.documentType,this.capabilities=const {},this.permissions=const {},this.handlers=const {}});
 String? reason(String id,{bool enabled=true}){
  OvgCommandSpec spec;try{spec=ovgCommandSpec(id);}catch(_){return 'unknown';}
  if(!spec.supports(platform))return 'unsupported-platform';
  if(spec.documentTypes.isNotEmpty&&documentType!=null&&!spec.documentTypes.contains(documentType))return 'unsupported-document';
  if(spec.capability!=null&&!capabilities.contains(spec.capability))return 'forbidden';
  if(spec.permission!=null&&!permissions.contains(spec.permission))return 'forbidden';
  if(!enabled)return 'disabled';if(!handlers.containsKey(id))return 'unbound';return null;
 }
 bool enabled(String id,{bool state=true})=>reason(id,enabled:state)==null;
 Future<void> execute(String id,{bool state=true})async{final denied=reason(id,enabled:state);if(denied!=null)throw StateError('COMMAND_DENIED:$id:$denied');await handlers[id]!();}
 String reasonLabel(String id,bool vi,{bool state=true})=>switch(reason(id,enabled:state)){'unsupported-platform'=>vi?'Không hỗ trợ trên thiết bị này':'Unsupported on this device','unsupported-document'=>vi?'Không áp dụng cho tài liệu hiện tại':'Unavailable for this document','forbidden'=>vi?'Thiếu quyền hoặc khả năng':'Missing permission or capability','disabled'=>vi?'Tạm thời không khả dụng':'Temporarily unavailable','unbound'=>vi?'Chưa có bộ xử lý tương thích':'No compatible handler','unknown'=>vi?'Lệnh không xác định':'Unknown command',_=>''};
}

class OvgButton extends StatelessWidget {
 final String label; final VoidCallback? onPressed; final bool busy;
 const OvgButton({super.key,required this.label,this.onPressed,this.busy=false});
 @override Widget build(BuildContext context) => FilledButton(
   onPressed: busy ? null : onPressed,
   child: busy
       ? SizedBox(width: 18, height: 18, child: CircularProgressIndicator(strokeWidth: 2, semanticsLabel: label))
       : Text(label),
 );
}
class OvgField extends StatelessWidget {
 final String label;final TextEditingController controller;final String? error;final bool readOnly;final TextInputType? keyboardType;
 const OvgField({super.key,required this.label,required this.controller,this.error,this.readOnly=false,this.keyboardType});
 @override Widget build(BuildContext context)=>TextField(controller:controller,readOnly:readOnly,keyboardType:keyboardType,decoration:InputDecoration(labelText:label,errorText:error));
}
class OvgLayerTile extends StatelessWidget {
 final String label;final bool visible;final bool selected;final ValueChanged<bool>? onVisibility;final VoidCallback? onSelect;
 const OvgLayerTile({super.key,required this.label,required this.visible,this.selected=false,this.onVisibility,this.onSelect});
 @override Widget build(BuildContext context)=>ListTile(title:Text(label),selected:selected,onTap:onSelect,leading:Checkbox(value:visible,onChanged:onVisibility==null?null:(v){if(v!=null)onVisibility!(v);}));
}
class OvgFieldStatus extends StatelessWidget {
 final bool offline;final String gpsLabel;final String syncLabel;
 const OvgFieldStatus({super.key,required this.offline,required this.gpsLabel,required this.syncLabel});
 @override Widget build(BuildContext context)=>Wrap(spacing:8,runSpacing:8,children:[Chip(label:Text(offline?'Offline':'Online')),Chip(label:Text(gpsLabel)),Chip(label:Text(syncLabel))]);
}
class OvgAdaptiveWorkspace extends StatelessWidget {
 final Widget map;final Widget tools;final String toolsLabel;
 const OvgAdaptiveWorkspace({super.key,required this.map,required this.tools,this.toolsLabel='Tools'});
 @override Widget build(BuildContext context)=>LayoutBuilder(builder:(context,c){
  final wide=c.maxWidth>=840;
  return Stack(children:[
   Positioned(top:0,bottom:0,left:0,right:wide?320:0,child:map),
   if(wide)Positioned(top:0,bottom:0,right:0,width:320,child:SafeArea(child:tools))
   else Positioned(bottom:16,right:16,child:SafeArea(child:OvgButton(label:toolsLabel,onPressed:()=>showModalBottomSheet<void>(context:context,isScrollControlled:true,useSafeArea:true,builder:(context)=>FractionallySizedBox(heightFactor:.75,child:tools)))))
  ]);
 });
}
ThemeData ovgNativeTheme(Brightness brightness,{OvgDensity density=OvgDensity.touch}){
 final base=OvgTokens.theme(brightness,density:density);const minimum=Size(48,48);
 return base.copyWith(
  filledButtonTheme:FilledButtonThemeData(style:(base.filledButtonTheme.style??const ButtonStyle()).copyWith(minimumSize:const WidgetStatePropertyAll(minimum))),
  outlinedButtonTheme:OutlinedButtonThemeData(style:(base.outlinedButtonTheme.style??const ButtonStyle()).copyWith(minimumSize:const WidgetStatePropertyAll(minimum))),
  textButtonTheme:TextButtonThemeData(style:(base.textButtonTheme.style??const ButtonStyle()).copyWith(minimumSize:const WidgetStatePropertyAll(minimum))),
 );
}
