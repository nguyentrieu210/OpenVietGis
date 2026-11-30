import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/features/survey/gnss_serial.dart';
import 'package:openvietgis_mobile/features/survey/survey_form.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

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
  bool _serial=false,_serialConnected=false;
  List<Map<String,String>> _devices=[];
  Map<String,String>? _device;
  int _baud=9600;
  bool get _connected=>_socket!=null||_serialConnected;
  Future<void> _listDevices() async {
    try{await GnssSerial.permission();final rows=await GnssSerial.devices();if(mounted)setState((){_devices=rows;_device=null;});}
    catch(_){if(mounted)setState(()=>_error='Bluetooth/USB chưa sẵn sàng trên thiết bị này.');}
  }
  Map<String,dynamic>? _fix;
  Timer? _expiry;
  bool _connecting=false,_foreground=true,_saving=false;
  int _epoch=0,_accepted=0,_rejected=0;
  String? _error;
  String? _scope,_track;
  NativeWorkspace? _trackWorkspace;
  bool _trackBusy=false,_recording=false,_fixedOnly=false;
  int _saved=0,_filtered=0,_lastUtc=0;
  Future<void>? _appendTask;
  Future<void>? _stopTask;
  @override void initState(){super.initState();_scope=widget.controller.selected;WidgetsBinding.instance.addObserver(this);}
  bool _disposing=false;
  @override void dispose(){_disposing=true;_epoch++;unawaited(_stopTrack(false));_socket?.destroy();if(_serial)unawaited(GnssSerial.close().catchError((Object _){}));_expiry?.cancel();_host.dispose();_port.dispose();WidgetsBinding.instance.removeObserver(this);super.dispose();}
  @override void didChangeAppLifecycleState(AppLifecycleState state){
    _foreground=state==AppLifecycleState.resumed;
    if(!_foreground)_disconnect();
  }
  void _disconnect(){
    _epoch++;_expiry?.cancel();_socket?.destroy();_socket=null;_serialConnected=false;if(_serial)unawaited(GnssSerial.close().catchError((Object _){}));
    unawaited(_stopTrack(false));
    if(mounted)setState((){_fix=null;_connecting=false;});
  }
  InternetAddress? _privateAddress(String input){
    final address=InternetAddress.tryParse(input.trim());
    if(address==null||address.type!=InternetAddressType.IPv4)return null;
    final b=address.rawAddress;
    return b[0]==10||(b[0]==172&&b[1]>=16&&b[1]<=31)||(b[0]==192&&b[1]==168)?address:null;
  }
  Future<void> _connect()async{
    if(_connecting||_connected||!_foreground||_saving||_trackBusy)return;
    final address=_privateAddress(_host.text),port=int.tryParse(_port.text.trim());
    if(!_serial&&(address==null||port==null||port<1||port>65535)){
      setState(()=>_error='Nhập IPv4 mạng riêng và cổng hợp lệ.');return;
    }
    final epoch=++_epoch;
    setState((){_connecting=true;_error=null;_accepted=0;_rejected=0;});
    Socket? next;
    try{
      Stream<List<int>> source;
      if(_serial){
        final device=_device;if(device==null)throw StateError('SELECT_RECEIVER');
        await GnssSerial.open(device,_baud);
        if(!mounted||!_foreground||epoch!=_epoch){await GnssSerial.close();return;}
        _serialConnected=true;source=GnssSerial.read();
      }else{
        next=await Socket.connect(address!,port!,timeout:const Duration(seconds:8));
        if(!mounted||!_foreground||epoch!=_epoch){next.destroy();return;}
        _socket=next;source=next;
      }
      setState(()=>_connecting=false);
      final line=<int>[];
      var discard=false;
      await for(final chunk in source.timeout(const Duration(seconds:20))){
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
                  _expiry=Timer(const Duration(seconds:30),(){if(mounted&&epoch==_epoch){setState(()=>_fix=null);unawaited(_stopTrack(false));}});
                  await _recordFix(parsed);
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
      if(_serial&&epoch==_epoch){try{await GnssSerial.close();}catch(_){}}
      if(mounted&&epoch==_epoch){_expiry?.cancel();setState((){_socket=null;_serialConnected=false;_connecting=false;_fix=null;});await _stopTrack(false);}
    }
  }
  Future<void> _startTrack()async{
    final c=widget.controller;
    if(_trackBusy||_recording||!_connected||!_foreground||c.selected!=_scope||c.busy)return;
    final epoch=_epoch,w=c.local;
    setState(()=>_trackBusy=true);
    String? id;
    try{
      id=_track??await w.createTrack(name:'GNSS ${DateTime.now().toUtc().toIso8601String()}');
      if(!mounted||epoch!=_epoch||!_foreground)return;
      await w.trackState(trackId:id,action:'resume');
      if(!mounted||epoch!=_epoch||!_foreground){await w.trackState(trackId:id,action:'pause');return;}
      setState((){if(_track==null){_saved=0;_filtered=0;_lastUtc=0;}_track=id;_trackWorkspace=w;_recording=true;});
    }catch(_){if(mounted)setState(()=>_error='Không bắt đầu được track GNSS.');}
    finally{if(mounted&&!_disposing)setState(()=>_trackBusy=false);}
  }
  Future<void> _recordFix(Map<String,dynamic> fix)async{
    final id=_track,w=_trackWorkspace;
    if(!_recording||id==null||w==null||!_foreground||widget.controller.selected!=_scope)return;
    final utc=(fix['utc_ms'] as num).toInt();
    if(!_fresh(fix)||utc<=_lastUtc||(_fixedOnly&&fix['quality']!='rtk_fixed')){
      if(mounted)setState(()=>_filtered++);return;
    }
    final task=(()async{
      await w.appendFix(trackId:id,fixJson:jsonEncode(fix));
      _lastUtc=utc;
      if(mounted)setState(()=>_saved++);
    })();
    _appendTask=task;
    try{await task;}
    catch(_){
      if(mounted)setState(()=>_error='Không ghi được điểm GNSS; track đã yêu cầu tạm dừng.');
      unawaited(_stopTrack(false));
    }finally{if(identical(_appendTask,task))_appendTask=null;}
  }
  Future<void> _stopTrack(bool finish){
    if(_stopTask!=null)return _stopTask!;
    final id=_track,w=_trackWorkspace;
    if(id==null||w==null||(!_recording&&!finish))return Future.value();
    _recording=false;
    if(mounted&&!_disposing)setState(()=>_trackBusy=true);
    final task=(()async{
      try{
        try{await _appendTask;}catch(_){}
        await w.trackState(trackId:id,action:finish?'finish':'pause');
        if(finish){_track=null;_trackWorkspace=null;_lastUtc=0;}
      }catch(_){if(mounted)setState(()=>_error='Không cập nhật được trạng thái track; kiểm tra danh sách track đã lưu.');}
      finally{if(mounted)setState(()=>_trackBusy=false);}
    })();
    _stopTask=task;
    return task.whenComplete(()=>_stopTask=null);
  }
  bool _fresh(Map<String,dynamic> fix)=>DateTime.now().millisecondsSinceEpoch-(fix['utc_ms'] as num).toInt()<30000&&((fix['utc_ms'] as num).toInt()-DateTime.now().millisecondsSinceEpoch)<30000;
  Future<void> _save()async{
    final fix=_fix,c=widget.controller,epoch=_epoch;
    if(fix==null||_saving||!_foreground||!_fresh(fix)||c.selected!=_scope||(_fixedOnly&&fix['quality']!='rtk_fixed'))return;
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
      if(!mounted||!_foreground||c.selected!=_scope||!_connected||epoch!=_epoch||!_fresh(fix))throw StateError('STALE_FIX');
      await c.draw('point',[(fix['lon'] as num).toDouble(),(fix['lat'] as num).toDouble()],attrs);
      if(mounted)ScaffoldMessenger.of(context).showSnackBar(const SnackBar(content:Text('Đã lưu điểm GNSS')));
    }catch(_){if(mounted)setState(()=>_error='Không lưu được điểm GNSS hoặc dữ liệu đã quá hạn.');}
    finally{if(mounted)setState(()=>_saving=false);}
  }
  @override Widget build(BuildContext context){
    final fix=_fix,connected=_connected;
    return PopScope(canPop:!_recording&&!_trackBusy&&!_saving,child:Scaffold(appBar:AppBar(title:const Text('GNSS ngoài · NMEA')),body:ListView(padding:const EdgeInsets.all(16),children:[
      const Text('Đọc NMEA qua mạng LAN, Bluetooth Classic SPP, BLE UART đã ghép đôi hoặc USB CDC ACM (Android). Không gửi lệnh khảo sát.'),
      if(Platform.isAndroid)SwitchListTile(title:const Text('Bluetooth SPP / BLE / USB'),value:_serial,onChanged:connected||_connecting?null:(v)=>setState(()=>_serial=v)),
      if(_serial)...[
        OutlinedButton(onPressed:connected||_connecting?null:_listDevices,child:const Text('Cấp quyền / tìm thiết bị đã ghép đôi')),
        DropdownButton<Map<String,String>>(isExpanded:true,value:_device,items:_devices.map((d)=>DropdownMenuItem(value:d,child:Text(d['name']??d['id']??'',overflow:TextOverflow.ellipsis))).toList(),onChanged:connected||_connecting?null:(d)=>setState(()=>_device=d)),
        DropdownButton<int>(value:_baud,items:[9600,115200].map((b)=>DropdownMenuItem(value:b,child:Text(b.toString()))).toList(),onChanged:connected||_connecting?null:(b)=>setState(()=>_baud=b!)),
      ]else...[
      TextField(controller:_host,enabled:!connected&&!_connecting,decoration:const InputDecoration(labelText:'IPv4 thiết bị')),
      TextField(controller:_port,enabled:!connected&&!_connecting,keyboardType:TextInputType.number,decoration:const InputDecoration(labelText:'Cổng TCP')),
      ],
      FilledButton(onPressed:_saving||_trackBusy?null:connected||_connecting?_disconnect:()=>unawaited(_connect()),child:Text(connected||_connecting?'Ngắt kết nối':'Kết nối')),
      Text(_connecting?'Đang kết nối':connected?'Đã mở kết nối · chờ GGA hợp lệ':'Chưa kết nối'),
      Text('GGA hợp lệ: $_accepted · từ chối: $_rejected'),
      if(_error!=null)Text(_error!),
      SwitchListTile(title:const Text('Chỉ nhận RTK Fixed khi lưu'),subtitle:const Text('Lọc theo trạng thái máy thu, không bảo đảm độ chính xác centimet.'),value:_fixedOnly,onChanged:_recording||_trackBusy||_saving?null:(v)=>setState(()=>_fixedOnly=v)),
      const Text('Track dùng chung kho khảo sát GPS. Track đã kết thúc có thể xuất GPX từ danh sách track khảo sát.'),
      Text('Track GNSS: ${_recording?'đang ghi':_track!=null?'tạm dừng':'chưa ghi'} · $_saved điểm · $_filtered bỏ qua'),
      Wrap(spacing:8,children:[
        FilledButton(onPressed:connected&&!_recording&&!_trackBusy&&!_saving?_startTrack:null,child:Text(_track==null?'Bắt đầu track':'Tiếp tục track')),
        OutlinedButton(onPressed:_recording&&!_trackBusy?()=>unawaited(_stopTrack(false)):null,child:const Text('Tạm dừng')),
        OutlinedButton(onPressed:_track!=null&&!_trackBusy?()=>unawaited(_stopTrack(true)):null,child:const Text('Kết thúc')),
      ]),
      if(fix!=null)...[
        Text("WGS84: ${fix['lon']}, ${fix['lat']}"),
        Text("Fix: ${fix['quality']} · Vệ tinh: ${fix['satellites']}"),
        Text("Độ cao GGA: ${fix['altitude_m']} m"),
        const Text('Độ chính xác ngang chưa được thiết bị cung cấp theo mét. RTK chỉ là trạng thái do thiết bị báo.'),
        FilledButton(onPressed:_saving||(_fixedOnly&&fix['quality']!='rtk_fixed')?null:_save,child:const Text('Lưu điểm GNSS')),
      ],
    ])));
  }
}
