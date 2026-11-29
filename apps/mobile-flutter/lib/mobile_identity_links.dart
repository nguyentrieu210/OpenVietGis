import 'dart:async';
import 'package:flutter/services.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

/// An opt-in Android host adapter. No clipboard, custom URL scheme, pasted
/// authorization code, or unverified browser callback is accepted.
final class MobileIdentityLinks {
 final MethodChannel _channel;
 MobileGrantAttempt? _attempt;
 int _generation=0;
 bool _opening=false;
 MobileIdentityLinks({MethodChannel? channel}):_channel=channel??const MethodChannel('org.openvietgis/mobile_identity_links');
 Future<bool> available(Uri origin)async{
  try{return await _channel.invokeMethod<String>('verifiedOrigin')==origin.origin;}
  on PlatformException{return false;}on MissingPluginException{return false;}
 }
 Future<void> begin({required Uri origin,required String device})async{
  if(_opening||_attempt!=null)throw StateError('ATTEMPT_ACTIVE');
  final generation=++_generation;
  _opening=true;
  try{
   if(!await available(origin)||generation!=_generation)throw StateError('UNVERIFIED_LINK');
   final attempt=MobileGrantAttempt(origin:origin,device:device);
   _attempt=attempt;
   final opened=await _channel.invokeMethod<bool>('openAuthorization',{'url':attempt.authorizationUri().toString()});
   if(opened!=true||generation!=_generation)throw StateError('AUTHORIZATION_UNAVAILABLE');
  }catch(_){if(generation==_generation){await cancel();}rethrow;}
  finally{if(generation==_generation)_opening=false;}
 }
 /// Poll only after a foreground resume. Nothing is persisted if the
 /// process dies, which intentionally requires a new browser grant.
 Future<({String code,String verifier,String device})?> take(Uri origin)async{
  final attempt=_attempt,generation=_generation;
  if(attempt==null||attempt.origin.origin!=origin.origin)return null;
  if(!await available(origin)||generation!=_generation){if(generation==_generation)await cancel();return null;}
  final raw=await _channel.invokeMethod<String>('takeCallback');
  if(raw==null||generation!=_generation)return null;
  _attempt=null;
  try{
   if(raw.length>8192)throw StateError('INVALID_CALLBACK');
   final code=attempt.consume(Uri.parse(raw));
   return (code:code,verifier:attempt.verifier,device:attempt.device);
  }finally{attempt.cancel();}
 }
 Future<void> cancel()async{
  _generation++;_opening=false;
  _attempt?.cancel();_attempt=null;
  try{await _channel.invokeMethod<void>('cancel');}
  on MissingPluginException{}on PlatformException{}
 }
}
