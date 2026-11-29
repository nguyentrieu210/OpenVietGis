import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'workspaces.dart';
import 'survey_form.dart';
import 'src/rust/api/simple.dart';

/// Foreground-only NMEA receiver connection on an explicitly selected private LAN.
class GnssTcpPage extends StatefulWidget {
  final WorkspaceController controller;
  const GnssTcpPage({super.key,required this.controller});
  @override State<GnssTcpPage> createState()=>_GnssTcpPageState();
}
class _GnssTcpPageState extends State<GnssTcpPage> with WidgetsBindingObserver {
  final _host=TextEditingController(text:'192.168.1.1');
  final _port=TextEditingController(text:'10110');
  Socket? _socket;
  Map<String,dynamic>? _fix;
  Timer? _expiry;
  bool _connecting=false,_foreground=true,_saving=false;
  int _epoch=0,_accepted=0,_rejected=0;
  String? _error;
  String? _scope;
  @override void initState(){super.initState();_scope=widget.controller.selected;WidgetsBinding.instance.addObserver(this);}
  @override void dispose(){_epoch++;_socket?.destroy();_expiry?.cancel();_host.dispose();_port.dispose();WidgetsBinding.instance.removeObserver(this);super.dispose();}
  @override void didChangeAppLifecycleState(AppLifecycleState state){
    _foreground=state==AppLifecycleState.resumed;
    if(!_foreground)_disconnect();
  }
  void _disconnect(){
    _epoch++;_expiry?.cancel();_socket?.destroy();_socket=null;
    if(mounted)setState((){_fix=null;_connecting=false;});
  }
  InternetAddress? _privateAddress(String input){
    final address=InternetAddress.tryParse(input.trim());
    if(address==null||address.type!=InternetAddressType.IPv4)return null;
    final b=address.rawAddress;
    return b[0]==10||(b[0]==172&&b[1]>=16&&b[1]<=31)||(b[0]==192&&b[1]==168)?address:null;
  }
  Future<void> _connect()async{
    if(_connecting||_socket!=null||!_foreground||_saving)return;
    final address=_privateAddress(_host.text),port=int.tryParse(_port.text.trim());
    if(address==null||port==null||port<1||port>65535){
      setState(()=>_error='Nhập IPv4 mạng riêng và cổng hợp lệ.');return;
    }
    final epoch=++_epoch;
    setState((){_connecting=true;_error=null;_accepted=0;_rejected=0;});
    Socket? next;
    try{
      next=await Socket.connect(address,port,timeout:const Duration(seconds:8));
      if(!mounted||!_foreground||epoch!=_epoch){next.destroy();return;}
      _socket=next;
      setState(()=>_connecting=false);
      final line=<int>[];
      var discard=false;
      await for(final chunk in next.timeout(const Duration(seconds:20))){
        if(!mounted||!_foreground||epoch!=_epoch)break;
        for(final byte in chunk){
          if(byte==10){
            if(!discard&&line.isNotEmpty){
              final sentence=ascii.decode(line,allowInvalid:true).trimRight();
              if(RegExp(r'^\$[A-Z]{2}GGA,').hasMatch(sentence)){
                try{
                  final parsed=jsonDecode(await readLiveSurveyGga(line:sentence,receivedMs:DateTime.now().toUtc().millisecondsSinceEpoch.toString())) as Map<String,dynamic>;
                  if(!mounted||epoch!=_epoch||!_foreground)return;
                  _expiry?.cancel();
                  setState((){_fix=parsed;_accepted++;_error=null;});
                  _expiry=Timer(const Duration(seconds:30),(){if(mounted&&epoch==_epoch)setState(()=>_fix=null);});
                }catch(_){
                  if(!mounted||epoch!=_epoch)return;
                  setState(()=>_rejected++);
                }
              }
            }
            line.clear();discard=false;
          }else if(!discard){
            if(line.length>=128||byte>127){line.clear();discard=true;}
            else{line.add(byte);}
          }
        }
      }
    }catch(_){if(mounted&&epoch==_epoch)setState(()=>_error='Mất kết nối GNSS, hết thời gian chờ hoặc thiết bị không phản hồi.');}
    finally{
      next?.destroy();
      if(mounted&&epoch==_epoch){_expiry?.cancel();setState((){_socket=null;_connecting=false;_fix=null;});}
    }
  }
  bool _fresh(Map<String,dynamic> fix)=>DateTime.now().millisecondsSinceEpoch-(fix['utc_ms'] as num).toInt()<30000&&((fix['utc_ms'] as num).toInt()-DateTime.now().millisecondsSinceEpoch)<30000;
  Future<void> _save()async{
    final fix=_fix,c=widget.controller;
    if(fix==null||_saving||!_foreground||!_fresh(fix)||c.selected!=_scope)return;
    setState(()=>_saving=true);
    try{
      final metadata=<String,dynamic>{
        'survey_provider':'nmea','fix_quality':fix['quality'],'satellites':fix['satellites'],
        'accuracy_m':fix['accuracy_m'],'altitude_m':fix['altitude_m'],
        'utc':DateTime.fromMillisecondsSinceEpoch((fix['utc_ms'] as num).toInt(),isUtc:true).toIso8601String(),
      };
      final schema=jsonDecode(await c.local.attributeSchemaJson());
      if(!mounted||c.selected!=_scope)return;
      Map<String,dynamic> attrs=metadata;
      if(schema is List){
        final fields=schema.cast<Map<String,dynamic>>();
        final initial=<String,dynamic>{};
        for(final f in fields){
          final n=f['name'] as String,v=metadata[n],k=f['kind'];
          if((k=='text'&&v is String)||(k=='integer'&&v is int)||(k=='number'&&v is num)||(k=='boolean'&&v is bool))initial[n]=v;
        }
        if(fields.isEmpty){attrs={};}
        else{
          final result=await showSurveyForm(context,vi:c.vi,fields:fields,initial:initial);
          if(result==null)return;attrs=result;
        }
      }
      if(!mounted||!_foreground||c.selected!=_scope||_socket==null||!_fresh(fix))throw StateError('STALE_FIX');
      await c.draw('point',[(fix['lon'] as num).toDouble(),(fix['lat'] as num).toDouble()],attrs);
      if(mounted)ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content:Text('Đã lưu điểm GNSS')));
    }catch(_){if(mounted)setState(()=>_error='Không lưu được điểm GNSS hoặc dữ liệu đã quá hạn.');}
    finally{if(mounted)setState(()=>_saving=false);}
  }
  @override Widget build(BuildContext context){
    final fix=_fix,connected=_socket!=null;
    return Scaffold(appBar:AppBar(title:const Text('GNSS ngoài · NMEA TCP')),body:ListView(padding:const EdgeInsets.all(16),children:[
      const Text('Kết nối đọc NMEA trực tiếp qua Wi-Fi/LAN riêng với thiết bị hoặc cầu nối TCP. Không gửi tọa độ, lệnh hoặc thông tin đăng nhập. Không phải NTRIP, Bluetooth hay USB.'),
      TextField(controller:_host,enabled:!connected&&!_connecting,decoration:const InputDecoration(labelText:'IPv4 thiết bị')),
      TextField(controller:_port,enabled:!connected&&!_connecting,keyboardType:TextInputType.number,decoration:const InputDecoration(labelText:'Cổng TCP')),
      FilledButton(onPressed:_saving?null:connected||_connecting?_disconnect:()=>unawaited(_connect()),child:Text(connected||_connecting?'Ngắt kết nối':'Kết nối')),
      Text(_connecting?'Đang kết nối':connected?'Đã mở TCP · chờ GGA hợp lệ':'Chưa kết nối'),
      Text('GGA hợp lệ: $_accepted · từ chối: $_rejected'),
      if(_error!=null)Text(_error!),
      if(fix!=null)...[
        Text("WGS84: ${fix['lon']}, ${fix['lat']}"),
        Text("Fix: ${fix['quality']} · Vệ tinh: ${fix['satellites']}"),
        Text("Độ cao GGA: ${fix['altitude_m']} m"),
        const Text('Độ chính xác ngang chưa được thiết bị cung cấp theo mét. RTK chỉ là trạng thái do thiết bị báo.'),
        FilledButton(onPressed:_saving?null:_save,child:const Text('Lưu điểm GNSS')),
      ],
    ]));
  }
}
