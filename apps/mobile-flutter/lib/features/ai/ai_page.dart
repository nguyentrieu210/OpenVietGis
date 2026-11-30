import 'package:material_ui/material_ui.dart';
import 'package:url_launcher/url_launcher.dart';
import 'package:openvietgis_mobile/features/ai/ai_platform.dart';

class AiPage extends StatelessWidget{
 const AiPage({super.key});
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('OpenVietGIS AI')),body:ListView(padding:const EdgeInsets.all(16),children:[
  const Text('AI Cloud sử dụng phiên đăng nhập trình duyệt riêng. Không chuyển token, tọa độ, ảnh hoặc workspace local từ Mobile.'),
  FilledButton.icon(icon:const Icon(Icons.open_in_browser),label:const Text('Mở AI Cloud trong trình duyệt'),onPressed:()async{
   final ok=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:const Text('Mở openvietgis.cloud?'),content:const Text('Chỉ mở trang Cloud, không tải dữ liệu local lên.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Hủy')),FilledButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Mở'))]));
   if(ok!=true||!context.mounted)return;
   try{if(!await launchUrl(Uri.parse(AiPlatform.cloudUrl),mode:LaunchMode.externalApplication))throw StateError('BROWSER_UNAVAILABLE');}
   catch(_){if(context.mounted)ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content:Text('Không mở được trình duyệt.')));}
  }),
  const Text('Chưa cấp quyền gọi AI agent trực tiếp qua token Mobile.'),
 ]));
}
