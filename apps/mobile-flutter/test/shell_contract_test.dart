import 'dart:convert';

import 'package:flutter_test/flutter_test.dart';
import 'package:maplibre_gl/maplibre_gl.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/map/native_map.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/main.dart';

void main() {
  testWidgets(
    'fresh offline map passes empty local sources to MapLibre without URLs',
    variant: const TargetPlatformVariant({TargetPlatform.linux}),
    (tester) async {
      final controller = WorkspaceController();
      addTearDown(controller.dispose);
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(body: NativeLocalMap(controller: controller)),
        ),
      );

      final map = tester.widget<MapLibreMap>(find.byType(MapLibreMap));
      final style = jsonDecode(map.styleString) as Map<String, dynamic>;
      final sources = style['sources'] as Map<String, dynamic>;
      expect(sources.keys, unorderedEquals(['local', 'draft', 'gps']));
      for (final source in sources.values) {
        expect(source, {
          'type': 'geojson',
          'data': {'type': 'FeatureCollection', 'features': []},
        });
      }
      expect(map.styleString, isNot(contains('http')));
    },
  );

  test('standalone mode has both shell labels', () {
    expect(tr(true, 'Độc lập', 'Standalone'), 'Độc lập');
    expect(tr(false, 'Độc lập', 'Standalone'), 'Standalone');
  });
}
