import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_panel.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_sync_status.dart';
import 'package:openvietgis_mobile/features/map/survey_gps_panel.dart';

void main() {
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
