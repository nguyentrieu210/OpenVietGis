import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/plugins/marketplace_release_tile.dart';
import 'package:openvietgis_mobile/features/plugins/plugin_inventory.dart';

const release = <String, dynamic>{
  'display_name': 'Công cụ đo ảnh',
  'release_digest': 'sample-digest',
  'envelope': {
    'extension_key': 'photo',
    'version': '2',
    'publisher_id': 'Nhóm đo ảnh',
    'permissions': ['map.read'],
    'platforms': ['android', 'ios'],
  },
};

const registered = <Map<String, dynamic>>[
  {'id': 'm1', 'extension_key': 'photo', 'version': '1'},
  {'id': 'm2', 'extension_key': 'photo', 'version': '2'},
];

Map<String, dynamic> activation({String status = 'active', String? version}) =>
    {
      'manifest_id': 'm1',
      'extension_key': 'photo',
      'status': status,
      'manifest_version': ?version,
    };

void main() {
  test('distinguishes registration, activation and ambiguous version', () {
    const inactive = PluginInventory(registered, []);
    expect(
      inactive.releaseStatus('photo', '2'),
      'Đã đăng ký v2 trong tổ chức · Chưa bật trong dự án',
    );
    expect(
      inactive.releaseStatus('other', '2'),
      'Chưa đăng ký v2 trong tổ chức',
    );
    final disabled = PluginInventory(registered, [
      activation(status: 'disabled', version: '1'),
    ]);
    expect(disabled.releaseStatus('photo', '1'), 'Đã tắt v1 trong dự án');
    final conflict = PluginInventory(registered, [activation(version: '2')]);
    expect(
      conflict.releaseStatus('photo', '2'),
      'Chưa xác minh được phiên bản trong dự án',
    );
  });

  testWidgets(
    'checks project status from a release and keeps it visible after collapse',
    (tester) async {
      PluginInventory? inventory;
      String? error;
      var attempts = 0;
      var authenticated = true;
      late StateSetter refresh;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: ListView(
              children: [
                StatefulBuilder(
                  builder: (context, setState) {
                    refresh = setState;
                    return MarketplaceReleaseTile(
                      row: release,
                      inventory: inventory,
                      error: error,
                      busy: false,
                      checkInventory: authenticated
                          ? () => setState(() {
                              if (++attempts == 1) {
                                error = 'Không đọc được danh sách';
                              } else {
                                error = null;
                                inventory = PluginInventory(registered, [
                                  activation(),
                                ]);
                              }
                            })
                          : null,
                    );
                  },
                ),
              ],
            ),
          ),
        ),
      );
      await tester.tap(find.text('Công cụ đo ảnh'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Kiểm tra'));
      await tester.pump();
      expect(find.text('Không đọc được danh sách'), findsOneWidget);
      await tester.tap(find.text('Thử lại'));
      await tester.pump();
      expect(find.text('map.read'), findsOneWidget);
      await tester.tap(find.text('Công cụ đo ảnh'));
      await tester.pumpAndSettle();
      const status = 'Đang bật v1 trong dự án · Đang xem v2';
      expect(find.text(status), findsOneWidget);
      expect(find.text('map.read'), findsNothing);
      refresh(() {
        authenticated = false;
        inventory = null;
      });
      await tester.pump();
      await tester.tap(find.text('Công cụ đo ảnh'));
      await tester.pumpAndSettle();
      expect(find.text(status), findsNothing);
      expect(find.text('Kiểm tra'), findsNothing);
    },
  );
}
