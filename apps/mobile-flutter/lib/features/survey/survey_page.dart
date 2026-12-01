import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'package:path_provider/path_provider.dart';
import 'package:share_plus/share_plus.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_ui/openvietgis_ui.dart';
import 'package:geolocator/geolocator.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/features/survey/save_waypoint.dart';
import 'package:openvietgis_mobile/features/survey/photo_survey_book.dart';
import 'package:openvietgis_mobile/features/workspace/export_cache.dart';
import 'package:openvietgis_mobile/features/survey/gnss_tcp_page.dart';
import 'package:openvietgis_mobile/features/survey/ntrip_page.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

class SurveyPage extends StatefulWidget{
 final WorkspaceController controller;
 const SurveyPage({super.key,required this.controller});
 @override State<SurveyPage> createState()=>_SurveyPageState();
}
class _SurveyPageState extends State<SurveyPage> with WidgetsBindingObserver{
 Position? _fix;
 String? _track;
 List<Map<String,dynamic>> _tracks=[];
 StreamSubscription<Position>? _subscription;
 bool _recording=false,_foreground=true,_writing=false;
 int _trackEpoch=0;
 String? _error;
 bool _busy=false;
 @override void initState(){super.initState();WidgetsBinding.instance.addObserver(this);unawaited(_restore());}
 @override void dispose(){_foreground=false;_trackEpoch++;unawaited(_stop(false));WidgetsBinding.instance.removeObserver(this);super.dispose();}
 Future<void> _read()async{
   if(_busy)return;
   setState((){_busy=true;_error=null;});
   try{
     if(!await Geolocator.isLocationServiceEnabled())throw StateError('GPS_DISABLED');
     var permission=await Geolocator.checkPermission();
     if(permission==LocationPermission.denied){permission=await Geolocator.requestPermission();}
     if(permission!=LocationPermission.whileInUse&&permission!=LocationPermission.always)throw StateError('LOCATION_PERMISSION_DENIED');
     final p=await Geolocator.getCurrentPosition(locationSettings:const LocationSettings(accuracy:LocationAccuracy.high,timeLimit:Duration(seconds:20)));
     if(mounted&&_foreground)setState(()=>_fix=p);
   }catch(e){if(mounted)setState(()=>_error=e.toString());}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 @override void didChangeAppLifecycleState(AppLifecycleState state){
   _foreground=state==AppLifecycleState.resumed;
   if(!_foreground){_trackEpoch++;unawaited(_stop(false));if(mounted)setState(()=>_fix=null);}
 }
 Future<void> _save()async{
   final p=_fix;if(p==null||_busy)return;
   setState(()=>_busy=true);
   try{
     final epoch=_trackEpoch;
     final id=await saveWaypoint(context,widget.controller,p,stillActive:()=>_foreground&&_trackEpoch==epoch);
     if(id!=null&&mounted)ScaffoldMessenger.of(context).showSnackBar(SnackBar(content:Text(widget.controller.vi?'Đã lưu điểm vào dự án':'Waypoint saved to project')));
   }catch(e){if(mounted)setState(()=>_error=e.toString());}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _restore()async{
   try{await widget.controller.local.recoverTracks();await _reload();}
   catch(e){if(mounted)setState(()=>_error=e.toString());}
 }
 Future<void> _reload()async{
   final list=jsonDecode(await widget.controller.local.listTracks()) as List;
   if(mounted)setState(()=>_tracks=list.cast<Map<String,dynamic>>());
 }
 Future<bool> _permission()async{
   if(!await Geolocator.isLocationServiceEnabled())return false;
   var p=await Geolocator.checkPermission();
   if(p==LocationPermission.denied){p=await Geolocator.requestPermission();}
   return p==LocationPermission.whileInUse||p==LocationPermission.always;
 }
 Future<void> _start(String? id)async{
   if(_recording||_busy||!_foreground)return;
   setState(()=>_busy=true);
   try{
     if(!await _permission()||!mounted||!_foreground)throw StateError('LOCATION_PERMISSION_DENIED');
     final track=id??await widget.controller.local.createTrack(name:'Track ${DateTime.now().toUtc().toIso8601String()}');
     await widget.controller.local.trackState(trackId:track,action:'resume');
     _track=track;_recording=true;final epoch=++_trackEpoch;
     if(!_foreground||!mounted){await _stop(false);return;}
     _subscription=Geolocator.getPositionStream(locationSettings:const LocationSettings(accuracy:LocationAccuracy.high,distanceFilter:3)).listen((p){
       if(!mounted||!_foreground||epoch!=_trackEpoch||_writing)return;
       _writing=true;unawaited(_append(track,p,epoch));
     },onError:(Object e){if(mounted)setState(()=>_error=e.toString());unawaited(_stop(false));});
     await _reload();
   }catch(e){if(mounted)setState(()=>_error=e.toString());await _stop(false);}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _append(String id,Position p,int epoch)async{
   try{
     if(DateTime.now().difference(p.timestamp).abs()>const Duration(seconds:30))return;
     await widget.controller.local.appendFix(trackId:id,fixJson:jsonEncode({
       'lon':p.longitude,'lat':p.latitude,'accuracy_m':p.accuracy,'altitude_m':p.altitude,
       'utc_ms':p.timestamp.millisecondsSinceEpoch,'provider':'os','quality':'unknown','satellites':null
     }));
     if(mounted&&epoch==_trackEpoch)setState(()=>_fix=p);
   }catch(e){if(mounted)setState(()=>_error=e.toString());unawaited(_stop(false));}
   finally{_writing=false;}
 }
 Future<void> _stop(bool finish)async{
   final track=_track;
   if(track==null||!_recording)return;
   _recording=false;_trackEpoch++;
   final sub=_subscription;_subscription=null;
   await sub?.cancel();
   try{await widget.controller.local.trackState(trackId:track,action:finish?'finish':'pause');if(mounted)await _reload();}
   catch(e){if(mounted)setState(()=>_error=e.toString());}
   if(mounted)setState((){});
 }
 Future<void> _exportTrack(String id)async{
   final allow=await showDialog<bool>(context:context,builder:(d)=>AlertDialog(title:const Text('Export GPX'),content:Text(widget.controller.vi?'Chia sẻ vị trí và thời gian track. GPX này không giữ metadata độ chính xác/RTK.':'Share track locations and timestamps. This GPX omits accuracy/RTK metadata.'),actions:[TextButton(onPressed:()=>Navigator.pop(d,false),child:const Text('Cancel')),TextButton(onPressed:()=>Navigator.pop(d,true),child:const Text('Export'))]));
   if(allow!=true||!mounted)return;
   try{final xml=await widget.controller.local.trackGpx(trackId:id);final dir=await (await getTemporaryDirectory()).createTemp('ovg-gpx-');
     final file=await File('${dir.path}/track.gpx').writeAsString(xml,flush:true);await Share.shareXFiles([XFile(file.path,mimeType:'application/gpx+xml')]);
   }catch(e){if(mounted)setState(()=>_error=e.toString());}
 }
 Future<void> _shareMarkers(BuildContext anchor)async{
   if(_busy)return;
   final c=widget.controller,vi=c.vi,scope=c.selected,epoch=c.dataEpoch;
   setState((){_busy=true;_error=null;});
   try{
     final books=photoSurveyBooks(await c.exportGeojson());
     if(!mounted||scope!=c.selected||epoch!=c.dataEpoch)return;
     if(books.isEmpty){
       setState(()=>_error=vi?'Chọn một điểm trên bản đồ và mở Mốc đo ảnh để lập sổ.':'Select a map point and open Photo survey marker to create a survey book.');
       return;
     }
     final frame=await showDialog<SurveyFrame>(context:context,builder:(d)=>SimpleDialog(
       title:Text(vi?'Chọn sổ mốc để chia sẻ':'Choose a survey book to share'),
       children:[
         for(final group in books.entries)ListTile(
           title:Text('EPSG:${group.key.epsg} · ${group.key.datum}'),
           subtitle:Text('${group.value.length} ${vi?"mốc":"markers"}'),
           trailing:const Icon(Icons.share),onTap:()=>Navigator.pop(d,group.key)),
         TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),
       ]));
     if(frame==null||!mounted||scope!=c.selected||epoch!=c.dataEpoch)return;
     final json=jsonEncode({'type':'FeatureCollection','features':books[frame]});
     final file=await stageGeojsonExport(await getTemporaryDirectory(),json,surveyEpsg:frame.epsg);
     if(!anchor.mounted||scope!=c.selected||epoch!=c.dataEpoch)return;
     final box=anchor.findRenderObject() as RenderBox;
     await Share.shareXFiles([XFile(file.path,mimeType:'application/geo+json')],
       sharePositionOrigin:box.localToGlobal(Offset.zero)&box.size);
   }catch(_){if(mounted)setState(()=>_error=vi?'Không thể xuất sổ mốc. Kiểm tra dữ liệu và giới hạn xuất GeoJSON của dự án.':'Could not export the survey book. Check marker data and the project GeoJSON export limit.');}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 Future<void> _inspectNmea()async{
   final vi=widget.controller.vi;
   final input=TextEditingController();
   String? sentence;
   try{
     sentence=await showDialog<String>(context:context,builder:(d)=>AlertDialog(
       title:Text(vi?'Kiểm tra NMEA GGA':'Inspect NMEA GGA'),
       content:Column(mainAxisSize:MainAxisSize.min,children:[
         Text(vi?'Dán câu GGA từ thiết bị GNSS. Chỉ phân tích dữ liệu, không xác nhận kết nối hoặc vị trí trực tiếp.':'Paste a GGA sentence from a GNSS receiver. Inspection only, not a live connection or verified current position.'),
         TextField(controller:input,maxLength:128,maxLines:3,decoration:const InputDecoration(labelText:'NMEA GGA')),
       ]),
       actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Hủy':'Cancel')),FilledButton(onPressed:()=>Navigator.pop(d,input.text.trim()),child:Text(vi?'Phân tích':'Inspect'))],
     ));
   }finally{input.dispose();}
   if(!mounted||sentence==null||sentence.isEmpty)return;
   setState(()=>_busy=true);
   try{
     final fix=jsonDecode(await inspectSurveyGga(line:sentence,utcMs:DateTime.now().toUtc().millisecondsSinceEpoch.toString())) as Map;
     if(!mounted)return;
     await showDialog<void>(context:context,builder:(d)=>AlertDialog(
       title:Text(vi?'Kết quả câu GGA':'GGA inspection result'),
       content:SingleChildScrollView(child:Column(crossAxisAlignment:CrossAxisAlignment.start,mainAxisSize:MainAxisSize.min,children:[
         Text('WGS84: ${fix['lon']}, ${fix['lat']}'),
         Text('Fix: ${fix['quality']} · Satellites: ${fix['satellites']}'),
         Text('Altitude (GGA): ${fix['altitude_m']} m'),
         Text(vi?'Độ chính xác ngang: chưa xác định. HDOP không phải mét. Thời điểm nhập không phải thời điểm đo đã xác minh.':'Horizontal accuracy unknown. HDOP is not metres. Inspection time is not verified observation time.'),
       ])),
       actions:[TextButton(onPressed:()=>Navigator.pop(d),child:Text(vi?'Đóng':'Close'))],
     ));
   }catch(_){if(mounted)setState(()=>_error=vi?'Câu GGA không hợp lệ, checksum sai hoặc loại fix chưa hỗ trợ.':'Invalid GGA, checksum or unsupported fix quality.');}
   finally{if(mounted)setState(()=>_busy=false);}
 }
 @override Widget build(BuildContext context){
   final vi=widget.controller.vi;final p=_fix;
   return Scaffold(appBar:AppBar(title:Text(vi?'Khảo sát GPS':'GPS survey')),body:ListView(padding:const EdgeInsets.all(16),children:[
     Text(vi?'Chỉ lấy vị trí khi yêu cầu. Track dừng khi rời ứng dụng; không ghi nền hoặc gửi lên máy chủ.':'Location is requested explicitly. Tracks pause on leaving the app; no background recording or upload.'),
     if(_error!=null)Text(_error!),
     OvgButton(label:vi?'Lấy vị trí':'Get fix',onPressed:_busy?null:_read,busy:_busy),
     Builder(builder:(anchor)=>OutlinedButton.icon(onPressed:_busy?null:()=>_shareMarkers(anchor),icon:const Icon(Icons.flag_outlined),label:Text(vi?'Chia sẻ sổ mốc Flycam':'Share photo survey book'))),
     OutlinedButton.icon(onPressed:_busy||_recording?null:()=>Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>const NtripPage())),icon:const Icon(Icons.router),label:Text(vi?'NTRIP · hiệu chỉnh RTCM3':'NTRIP · RTCM3 corrections')),
     OutlinedButton.icon(onPressed:_busy||_recording?null:_inspectNmea,icon:const Icon(Icons.satellite_alt),label:Text(vi?'Kiểm tra câu GNSS NMEA':'Inspect GNSS NMEA')),
     OutlinedButton.icon(onPressed:_busy||_recording?null:()=>Navigator.of(context).push(MaterialPageRoute<void>(builder:(_)=>GnssTcpPage(controller:widget.controller))),icon:const Icon(Icons.wifi),label:Text(vi?'GNSS ngoài qua Wi-Fi/LAN':'External GNSS over Wi-Fi/LAN')),
     const Divider(),
     OvgButton(label:vi?'Bắt đầu track (màn hình mở)':'Start foreground track',onPressed:_busy||_recording?null:()=>_start(null)),
     if(_recording)Row(children:[TextButton(onPressed:()=>_stop(false),child:Text(vi?'Tạm dừng':'Pause')),TextButton(onPressed:()=>_stop(true),child:Text(vi?'Kết thúc':'Finish'))]),
     for(final track in _tracks)ListTile(title:Text(track['name'].toString()),subtitle:Text(track['state'].toString()),trailing:track['state']=='paused'?TextButton(onPressed:_busy||_recording?null:()=>_start(track['id'].toString()),child:Text(vi?'Tiếp tục':'Resume')):track['state']=='finished'?IconButton(tooltip:'GPX',icon:const Icon(Icons.share),onPressed:()=>_exportTrack(track['id'].toString())):null),
     if(p!=null)...[
       Text('XY: ${p.longitude.toStringAsFixed(7)}, ${p.latitude.toStringAsFixed(7)}'),
       Text('Accuracy: ${p.accuracy.toStringAsFixed(1)} m · OS fix, RTK unknown'),
       Text('${vi?'Độ cao GPS':'GPS altitude'}: ${p.altitude.toStringAsFixed(1)} m · ${vi?'Tốc độ':'Speed'}: ${(p.speed*3.6).toStringAsFixed(1)} km/h'),
       Text('${vi?'Thời điểm đo':'Fix time'}: ${p.timestamp.toLocal()}'),
       Text(vi?'Chất lượng RTK và số vệ tinh: chưa có dữ liệu từ thiết bị ngoài.':'RTK quality and satellite count: no external receiver data.'),
       OvgButton(label:vi?'Lưu điểm khảo sát':'Save waypoint',onPressed:_busy?null:_save,busy:_busy)
     ],
   ]));
 }
}
