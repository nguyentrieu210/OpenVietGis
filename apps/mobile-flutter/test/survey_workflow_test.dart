import 'package:flutter_test/flutter_test.dart';
import 'package:geolocator/geolocator.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_panel.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_status.dart';
import 'package:openvietgis_mobile/features/map/survey_gps_panel.dart';
import 'package:openvietgis_mobile/features/survey/save_waypoint.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';
import 'package:openvietgis_mobile/src/rust/api/simple.dart';

class _SurveyWorkspace implements NativeWorkspace {
  @override
  Future<String> attributeSchemaJson() async => 'null';
  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

class _SurveyController extends WorkspaceController {
  @override
  final local = _SurveyWorkspace();
  final writes = <Map<String, dynamic>>[];
  @override
  Future<String> draw(
    String kind,
    List<double> xy,
    Map<String, dynamic> attributes,
  ) async {
    writes.add({'kind': kind, 'xy': xy, ...attributes});
    return 'point-1';
  }
}

void main() {
  testWidgets(
    'record the displayed GPS observation and retain its field name and source',
    (tester) async {
      final fix = Position(
        longitude: 105.2,
        latitude: 21.4,
        timestamp: DateTime.now(),
        accuracy: 2,
        altitude: 0,
        altitudeAccuracy: 0,
        heading: 0,
        headingAccuracy: 0,
        speed: 0,
        speedAccuracy: 0,
        isMocked: true,
      );
      final c = _SurveyController()
        ..selected = 'field'
        ..vi = false;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: Builder(
              builder: (context) => SurveyGpsPanel(
                vi: false,
                initial: fix,
                acquire: () => throw StateError('unexpected second reading'),
                error: () => null,
                onChoose: (p) async {
                  await saveWaypoint(context, c, p, stillActive: () => true);
                },
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('Record point here'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextFormField), 'G01');
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(c.writes, [
        {
          'kind': 'point',
          'xy': [105.2, 21.4],
          'survey_provider': 'simulated',
          'fix_quality': 'unknown',
          'accuracy_m': 2.0,
          'utc': fix.timestamp.toUtc().toIso8601String(),
          'name': 'G01',
        },
      ]);
      await tester.pump(const Duration(seconds: 31));
      expect(
        tester
            .widget<FilledButton>(
              find.widgetWithText(FilledButton, 'Record point here'),
            )
            .onPressed,
        isNull,
      );
    },
  );
  test('a cached GPS observation expires relative to its measurement time', () {
    final now = DateTime.utc(2026, 1, 1);
    expect(
      freshFixRemaining(now.subtract(const Duration(seconds: 29)), now),
      const Duration(seconds: 1),
    );
    expect(
      freshFixRemaining(now.subtract(const Duration(seconds: 30)), now),
      Duration.zero,
    );
    expect(
      freshFixRemaining(now.add(const Duration(seconds: 1)), now),
      Duration.zero,
    );
  });

  testWidgets(
    'checking a missing receipt preserves the edit and allows another lookup',
    (tester) async {
      var lookups = 0;
      var state = SyncQueueState.unknown;
      await tester.pumpWidget(
        MaterialApp(
          home: Scaffold(
            body: SingleChildScrollView(
              child: MobileSyncPanel(
                vi: false,
                read: ({String? after}) async => SyncQueuePage(
                  SyncAvailability.active,
                  '14',
                  [SyncQueueItem('op-1', 'survey', state)],
                  canEdit: true,
                ),
                lock: () async {},
                send: (_) async =>
                    fail('looking up a receipt must never submit an edit'),
                recover: (id) async {
                  expect(id, 'op-1');
                  if (++lookups == 1) throw StateError('offline');
                  state = SyncQueueState.acknowledged;
                },
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Check receipt'));
      await tester.pumpAndSettle();
      expect(lookups, 1);
      expect(find.textContaining('saved on this device'), findsOneWidget);
      await tester.tap(find.text('Check receipt'));
      await tester.pumpAndSettle();
      expect(find.text('Receipt acknowledged'), findsOneWidget);
      expect(find.textContaining('saved on this device'), findsNothing);
    },
  );

  testWidgets('discarding a queued survey edit requires confirmation', (
    tester,
  ) async {
    var discarded = false;
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: MobileSyncPanel(
            vi: false,
            read: ({String? after}) async => SyncQueuePage(
              SyncAvailability.active,
              '14',
              discarded
                  ? []
                  : [
                      const SyncQueueItem(
                        'op-1',
                        'survey',
                        SyncQueueState.queued,
                      ),
                    ],
              canEdit: true,
            ),
            lock: () async {},
            discard: (_) async {
              discarded = true;
            },
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Discard'));
    await tester.pumpAndSettle();
    expect(discarded, false);
    await tester.tap(find.text('Go back'));
    await tester.pumpAndSettle();
    expect(find.text('Queued'), findsOneWidget);
    await tester.tap(find.text('Discard'));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(FilledButton, 'Discard edit'));
    await tester.pumpAndSettle();
    expect(find.text('Your queue is empty.'), findsOneWidget);
  });
}
