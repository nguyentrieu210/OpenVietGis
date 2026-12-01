import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_ui/openvietgis_ui.dart';
void main(){
 testWidgets('busy and disabled buttons', (tester)async{
  var count=0;
  await tester.pumpWidget(MaterialApp(theme:ovgNativeTheme(Brightness.light),home:Scaffold(body:OvgButton(label:'Save',onPressed:()=>count++))));
  await tester.tap(find.text('Save'));expect(count,1);
  await tester.pumpWidget(MaterialApp(home:Scaffold(body:OvgButton(label:'Save',busy:true,onPressed:()=>count++))));
  expect(tester.widget<FilledButton>(find.byType(FilledButton)).onPressed,isNull);
  expect(find.bySemanticsLabel('Save'), findsOneWidget);
 });
 test('mobile command registry enforces platform, document and binding',()async{
  var ran=0;final r=OvgCommandRegistry(platform:'mobile',documentType:'gis',handlers:{'view.attributes':()async{ran++;}});
  expect(r.reason('view.attributes'),isNull);await r.execute('view.attributes');expect(ran,1);
  expect(r.reason('workspace.cad'),'unsupported-platform');expect(r.reason('view.photo'),'unsupported-platform');
  expect(r.reason('workspace.plugins'),'unbound');
 });
 testWidgets('layer visibility callback', (tester)async{
  bool? changed;
  await tester.pumpWidget(MaterialApp(home:Scaffold(body:OvgLayerTile(label:'Roads',visible:false,onVisibility:(v)=>changed=v))));
  await tester.tap(find.byType(Checkbox));expect(changed,true);
 });
 testWidgets('adaptive workspace keeps map state across phone and tablet widths', (tester)async{
  final key=GlobalKey<_MapProbeState>();
  await tester.binding.setSurfaceSize(const Size(600,800));
  await tester.pumpWidget(MaterialApp(home:Scaffold(body:OvgAdaptiveWorkspace(map:_MapProbe(key:key),tools:const Text('Tools')))));
  final state=key.currentState!;state.bump();await tester.pump();expect(find.text('map-1'),findsOneWidget);
  await tester.binding.setSurfaceSize(const Size(1000,800));await tester.pump();
  expect(key.currentState,same(state));expect(find.text('map-1'),findsOneWidget);expect(find.text('Tools'),findsOneWidget);
  addTearDown(()=>tester.binding.setSurfaceSize(null));
 });

}
class _MapProbe extends StatefulWidget {
 const _MapProbe({super.key});
 @override State<_MapProbe> createState()=>_MapProbeState();
}
class _MapProbeState extends State<_MapProbe>{
 int n=0;void bump()=>setState(()=>n++);
 @override Widget build(BuildContext context)=>Text('map-$n');
}
