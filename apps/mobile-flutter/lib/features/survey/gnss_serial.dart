import 'dart:async';
import 'dart:typed_data';
import 'package:flutter/services.dart';
class GnssSerial {
 static const _channel=MethodChannel('openvietgis/gnss_serial');
 static Future<List<Map<String,String>>> devices() async =>
   (await _channel.invokeListMethod<dynamic>('devices')??[]).map((v)=>Map<String,String>.from(v as Map)).toList();
 static Future<void> permission() async {await _channel.invokeMethod<bool>('bluetoothPermission');}
 static Future<void> open(Map<String,String> device,int baud) async {
   final state=await _channel.invokeMethod<String>('open',{'id':device['id'],'kind':device['kind'],'baud':baud});
   if(state=='permission_requested')throw StateError('USB_PERMISSION_REQUESTED');
   if(state!='opening')throw StateError('SERIAL_UNAVAILABLE');
 }
 static Stream<List<int>> read() async* {
   while(true){
     final result=await _channel.invokeMapMethod<String,dynamic>('read');
     final state=result?['state'];
     if(state!='open'&&state!='opening')throw StateError('SERIAL_CLOSED');
     final bytes=result?['bytes'];
     if(bytes is Uint8List&&bytes.isNotEmpty)yield bytes;
     await Future<void>.delayed(const Duration(milliseconds:50));
   }
 }
 static Future<void> close() async {await _channel.invokeMethod<void>('close');}
}
