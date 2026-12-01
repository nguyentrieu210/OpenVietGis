import 'dart:io';
import 'dart:convert';
import 'dart:typed_data';
import 'package:flutter_test/flutter_test.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';
import 'package:openvietgis_mobile/src/rust/frb_generated.dart';
void main(){
  setUpAll(()async{await RustLib.init();});
  tearDownAll(()=>RustLib.dispose());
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
