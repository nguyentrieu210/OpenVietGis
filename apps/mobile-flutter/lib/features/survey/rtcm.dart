import 'dart:typed_data';

int crc24q(List<int> bytes){
 var crc=0;
 for(final b in bytes){crc^=b<<16;for(var i=0;i<8;i++){crc<<=1;if(crc&0x1000000!=0)crc^=0x1864cfb;}}
 return crc&0xffffff;
}
/// Bounded RTCM3 frame parser; arbitrary HTTP error text never reaches GNSS.
final class RtcmFrames{
 final _pending=<int>[];
 int rejected=0;
 Iterable<Uint8List> feed(List<int> input)sync*{
  for(final byte in input){
   if(_pending.isEmpty&&byte!=0xd3){rejected++;continue;}
   _pending.add(byte);
   if(_pending.length==2&&(_pending[1]&0xfc)!=0){_pending.clear();rejected++;continue;}
   if(_pending.length<3)continue;
   final len=((_pending[1]&3)<<8)|_pending[2],total=len+6;
   if(_pending.length<total)continue;
   final crc=(_pending[total-3]<<16)|(_pending[total-2]<<8)|_pending[total-1];
   if(len>0&&crc24q(_pending.sublist(0,total-3))==crc){yield Uint8List.fromList(_pending);}else{rejected++;}
   _pending.clear();
  }
 }
}
