import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/features/survey/rtcm.dart';
void main(){
 test('CRC24Q standard check and split RTCM frame',(){
  expect(crc24q('123456789'.codeUnits),0xcde703);
  final body=[0xd3,0,3,1,2,3],crc=crc24q(body);
  final frame=[...body,crc>>16,(crc>>8)&255,crc&255];
  final parser=RtcmFrames();
  expect(parser.feed(frame.sublist(0,4)).isEmpty,true);
  expect(parser.feed(frame.sublist(4)).single,frame);
  final bad=[...frame];bad[4]^=1;expect(parser.feed(bad).isEmpty,true);
  expect(parser.rejected,1);
 });
}
