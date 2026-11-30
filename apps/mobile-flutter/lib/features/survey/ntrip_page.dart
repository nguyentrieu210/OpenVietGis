import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/survey/rtcm.dart';

/// Foreground-only NTRIP v2 TLS caster -> private TCP correction input.
/// No GGA upload, automatic reconnection, saved password or accuracy claim.
class NtripPage extends StatefulWidget{
 const NtripPage({super.key});
 @override State<NtripPage> createState()=>_NtripPageState();
}
class _NtripPageState extends State<NtripPage> with WidgetsBindingObserver{
 final _caster=TextEditingController(),_user=TextEditingController(),_password=TextEditingController(),_receiver=TextEditingController(),_port=TextEditingController(text:'2101');
 HttpClient? _http;Socket? _socket;int _epoch=0,_frames=0,_bytes=0,_bad=0;
 bool _active=false,_consent=false,_foreground=true;String _status='Chưa kết nối';
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);}
 @override void dispose(){WidgetsBinding.instance.removeObserver(this);_stop(false);for(final c in [_caster,_user,_password,_receiver,_port]) {
   c.dispose();
 }super.dispose();}
 @override void didChangeAppLifecycleState(AppLifecycleState state){_foreground=state==AppLifecycleState.resumed;if(!_foreground)_stop();}
 void _stop([bool notify=true]){_password.clear();_epoch++;_http?.close(force:true);_socket?.destroy();_http=null;_socket=null;_active=false;if(notify&&mounted)setState(()=>_status='Đã ngắt');}
 InternetAddress? _private(String input){final a=InternetAddress.tryParse(input.trim());if(a==null||a.type!=InternetAddressType.IPv4)return null;final b=a.rawAddress;return b[0]==10||b[0]==192&&b[1]==168||b[0]==172&&b[1]>=16&&b[1]<=31?a:null;}
 Future<void> _connect()async{
  if(_active||!_foreground||!_consent)return;
  final uri=Uri.tryParse(_caster.text.trim()),receiver=_private(_receiver.text),port=int.tryParse(_port.text.trim()),user=_user.text,password=_password.text;
  if(uri==null||uri.scheme!='https'||uri.host.isEmpty||uri.userInfo.isNotEmpty||uri.hasQuery||uri.hasFragment||uri.pathSegments.length!=1||uri.pathSegments.single.isEmpty||receiver==null||port==null||port<1||port>65535||user.length>256||password.length>1024||user.contains(':')||user.runes.any((r)=>r<32)||password.runes.any((r)=>r<32)){setState(()=>_status='Cần caster HTTPS/mountpoint và IPv4 riêng hợp lệ.');return;}
  final epoch=++_epoch;
  setState((){_active=true;_frames=0;_bytes=0;_bad=0;_status='Đang kết nối caster';});
  final http=HttpClient()..connectionTimeout=const Duration(seconds:10)..autoUncompress=false;_http=http;
  Socket? socket;
  try{
   final req=await http.getUrl(uri).timeout(const Duration(seconds:12));
   req.followRedirects=false;req.headers.set('Ntrip-Version','Ntrip/2.0');req.headers.set('User-Agent','NTRIP OpenVietGIS/0.2');req.headers.set('Accept','gnss/data, application/octet-stream');req.headers.set('Accept-Encoding','identity');
   if(user.isNotEmpty||password.isNotEmpty)req.headers.set('Authorization','Basic ${base64Encode(utf8.encode('$user:$password'))}');
   final response=await req.close().timeout(const Duration(seconds:15));
   if(response.statusCode!=200||!['gnss/data','application/octet-stream'].contains(response.headers.contentType?.mimeType)||response.headers.value('content-encoding')!=null&&response.headers.value('content-encoding')!='identity')throw StateError('CASTER_REJECTED');
   if(!mounted||epoch!=_epoch||!_foreground)return;
   socket=await Socket.connect(receiver,port,timeout:const Duration(seconds:8));
   if(!mounted||epoch!=_epoch||!_foreground)return;
   _socket=socket;
   final parser=RtcmFrames();
   setState(()=>_status='Caster TLS và đầu vào TCP đã mở; chờ RTCM3');
   await for(final chunk in response.timeout(const Duration(seconds:20))){
    if(!mounted||epoch!=_epoch||!_foreground)break;
    for(final frame in parser.feed(chunk)){
     socket.add(frame);await socket.flush().timeout(const Duration(seconds:5));
     if(!mounted||epoch!=_epoch)return;
     _frames++;_bytes+=frame.length;
    }
    if(mounted&&epoch==_epoch)setState((){_bad=parser.rejected;_status=_frames>0?'Đang chuyển RTCM3 đã kiểm CRC':'Chờ khung RTCM3 hợp lệ';});
   }
  }catch(_){if(mounted&&epoch==_epoch)setState(()=>_status='Mất kết nối, caster từ chối hoặc máy thu không phản hồi.');}
  finally{http.close(force:true);socket?.destroy();if(mounted&&epoch==_epoch)setState((){_active=false;_http=null;_socket=null;_password.clear();});}
 }
 @override Widget build(BuildContext context)=>Scaffold(appBar:AppBar(title:const Text('NTRIP · RTCM3')),body:ListView(padding:const EdgeInsets.all(16),children:[
  const Text('NTRIP v2 HTTPS đến cổng TCP nhận hiệu chỉnh của máy GNSS trong mạng riêng. Không gửi GGA/vị trí lên caster; mountpoint cần GGA chưa được hỗ trợ. Truyền RTCM không chứng minh RTK Fixed.'),
  TextField(controller:_caster,enabled:!_active,decoration:const InputDecoration(labelText:'https://caster:port/mountpoint')),
  TextField(controller:_user,enabled:!_active,decoration:const InputDecoration(labelText:'Tên tài khoản')),
  TextField(controller:_password,enabled:!_active,obscureText:true,decoration:const InputDecoration(labelText:'Mật khẩu (không lưu)')),
  TextField(controller:_receiver,enabled:!_active,decoration:const InputDecoration(labelText:'IPv4 riêng của máy thu')),
  TextField(controller:_port,enabled:!_active,keyboardType:TextInputType.number,decoration:const InputDecoration(labelText:'Cổng nhận RTCM TCP')),
  CheckboxListTile(value:_consent,onChanged:_active?null:(v)=>setState(()=>_consent=v??false),title:const Text('Cho phép kết nối caster và gửi hiệu chỉnh tới máy thu')),
  FilledButton(onPressed:_active?()=>_stop():_consent?()=>unawaited(_connect()):null,child:Text(_active?'Ngắt kết nối':'Kết nối NTRIP')),
  Text(_status),Text('RTCM3 hợp lệ: $_frames · $_bytes byte · lỗi parser: $_bad'),
 ]));
}
