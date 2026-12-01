import 'dart:io';
import 'dart:convert';
import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/survey/photo_reference_form.dart';
import 'package:openvietgis_mobile/features/survey/photo_survey_book.dart';
import 'package:openvietgis_mobile/features/workspace/export_cache.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';
import 'package:openvietgis_mobile/src/rust/frb_generated.dart';
void main(){
  setUpAll(()async{await RustLib.init();});
  tearDownAll(()=>RustLib.dispose());
  testWidgets('survey-book checkpoint survives native reopen and GeoJSON export', (tester) async {
    const original={'name':'K01','altitude_m':81.0,'accuracy_m':6.5,'survey_provider':'os'};
    Map<String,dynamic>? measured;
    var attempts=0;
    await tester.pumpWidget(MaterialApp(home:Scaffold(body:Builder(builder:(context)=>TextButton(
      onPressed:()async{await showDialog<bool>(context:context,
        builder:(_)=>PhotoReferenceForm(attributes:original,vi:false,save:(attrs)async{
          if(++attempts==1)throw StateError('busy');
          measured=attrs;
        }));},child:const Text('Open'))))));
    await tester.tap(find.text('Open'));
    await tester.pumpAndSettle();
    final fields=find.byType(TextFormField);
    expect(tester.widget<TextFormField>(fields.first).initialValue,'K01');
    expect(tester.widget<TextFormField>(fields.at(5)).initialValue,isEmpty);
    expect(tester.widget<TextFormField>(fields.at(6)).initialValue,isEmpty);
    await tester.tap(find.byType(DropdownButtonFormField<String>));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Independent checkpoint').last);
    await tester.pumpAndSettle();
    const values=['32648','Mốc thử','500021.125','1200031.25','17.125','0.025'];
    for(var i=0;i<values.length;i++){await tester.ensureVisible(fields.at(i+1));await tester.enterText(fields.at(i+1),values[i]);}
    await tester.tap(find.text('Save marker'));
    await tester.pumpAndSettle();
    expect(measured,isNull);
    expect(find.textContaining('Marker not saved'),findsOneWidget);
    await tester.tap(find.text('Save marker'));
    await tester.pumpAndSettle();
    expect(find.byType(PhotoReferenceForm),findsNothing);
    expect(measured?['photo_role'],'checkpoint');
    expect(measured?['photo_sigma_m'],0.025);
    expect(measured?['accuracy_m'],6.5);
    await tester.runAsync(()async{
      final dir=await Directory.systemTemp.createTemp('ovg-field-book-');
      try{
        final id=await createLocalWorkspace(rootPath:dir.path);
        final w=await openLocalWorkspace(rootPath:dir.path,workspaceId:id);
        final xy=Float64List.fromList([105.0002,10.85]);
        final point=await w.commitDrawing(kind:'point',xy:xy,attributesJson:jsonEncode(original));
        await w.updateAttributes(featureId:point,expectedRevision:'1',attributesJson:jsonEncode(measured));
        await w.commitDrawing(kind:'point',xy:xy,attributesJson:'{"name":"GPS only"}');
        await w.commitDrawing(kind:'point',xy:xy,attributesJson:jsonEncode({...measured!,'photo_id':'K02','photo_datum':'Datum B'}));
        await w.close();
        final reopened=await openLocalWorkspace(rootPath:dir.path,workspaceId:id);
        final exported=await reopened.exportGeojson();
        await reopened.close();
        final features=jsonDecode(exported)['features'] as List;
        expect(features.length,3);
        final marker=features.singleWhere((f)=>f['id']==point);
        expect(marker['properties'],measured);
        expect(marker['geometry']['coordinates'],xy);
        final groups=photoSurveyBooks(exported);
        expect(groups.length,2);
        final entry=groups.entries.singleWhere((v)=>v.key.datum=='Mốc thử');
        expect(entry.key,(epsg:32648,datum:'Mốc thử'));
        expect(entry.value.single['properties'].containsKey('survey_provider'),false);
        expect(entry.value.single['properties']['photo_z'],17.125);
        final payload=jsonEncode({'type':'FeatureCollection','features':entry.value});
        final staged=await stageGeojsonExport(dir,payload,surveyEpsg:entry.key.epsg);
        expect(staged.path.endsWith('survey-32648.geojson'),true);
        final out=Platform.environment['OVG_PHOTO_MOBILE_BOOK'];
        if(out!=null)await staged.copy(out);
      }finally{await dir.delete(recursive:true);}
    });
  });
  test('find an offline waypoint by field name after reopening the project',()async{
    final dir=await Directory.systemTemp.createTemp('ovg-waypoint-');
    try{
      final id=await createLocalWorkspace(rootPath:dir.path);
      final w=await openLocalWorkspace(rootPath:dir.path,workspaceId:id);
      final attrs={'name':'G01','survey_provider':'os','fix_quality':'unknown',
        'utc':'2026-01-01T01:00:00.000Z','accuracy_m':2.0};
      final feature=await w.commitDrawing(kind:'point',xy:Float64List.fromList([105.2,21.4]),attributesJson:jsonEncode(attrs));
      await w.close();
      final other=await createLocalWorkspace(rootPath:dir.path);
      final empty=await openLocalWorkspace(rootPath:dir.path,workspaceId:other);
      expect(jsonDecode(await empty.attributePage(after:'0',limit:10,contains:'G01')),isEmpty);
      await empty.close();
      final reopened=await openLocalWorkspace(rootPath:dir.path,workspaceId:id);
      final rows=jsonDecode(await reopened.attributePage(after:'0',limit:10,contains:'G01')) as List;
      expect(rows.single['id'],feature);
      final saved=jsonDecode(await reopened.featureJson(featureId:feature)) as Map;
      expect(saved['geometry']['coordinates'],[105.2,21.4]);
      expect(saved['attributes'],attrs);
      await reopened.close();
    }finally{await dir.delete(recursive:true);}
  });
  test('preview is nonmutating and committed geometry survives history',()async{
    final dir=await Directory.systemTemp.createTemp('ovg-edit-');
    try{
      final id=await createLocalWorkspace(rootPath:dir.path);
      final w=await openLocalWorkspace(rootPath:dir.path,workspaceId:id);
      final xy=Float64List.fromList([106,10,106.01,10.01]);
      expect(await w.previewEdit(kind:'line',xy:xy),isNotEmpty);
      expect(jsonDecode(await w.attributePage(after:'0',limit:100,contains:'')),isEmpty);
      final feature=await w.commitDrawing(kind:'line',xy:xy,attributesJson:'{"name":"test"}');
      final row=jsonDecode(await w.featureJson(featureId:feature)) as Map;
      expect(row['revision'],1);
      expect(await w.undoRedo(redo:false),true);
      expect(jsonDecode(await w.attributePage(after:'0',limit:100,contains:'')),isEmpty);
      expect(await w.undoRedo(redo:true),true);
      final restored=jsonDecode(await w.featureJson(featureId:feature)) as Map;
      expect(restored['revision'],3);
      await w.close();
    }finally{await dir.delete(recursive:true);}
  });
}
