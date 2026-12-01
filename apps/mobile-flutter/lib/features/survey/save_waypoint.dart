import 'dart:convert';

import 'package:geolocator/geolocator.dart';
import 'package:material_ui/material_ui.dart';
import 'package:openvietgis_mobile/features/map/survey_gps_panel.dart';
import 'package:openvietgis_mobile/features/survey/survey_form.dart';
import 'package:openvietgis_mobile/features/workspace/workspaces.dart';

Future<String?> saveWaypoint(
  BuildContext context,
  WorkspaceController controller,
  Position fix, {
  required bool Function() stillActive,
}) async {
  final scope = controller.selected;
  final vi = controller.vi;
  void checkObservation() {
    if (!stillActive() ||
        scope == null ||
        scope != controller.selected ||
        freshFixRemaining(fix.timestamp, DateTime.now()) == Duration.zero) {
      throw StateError(
        vi
            ? 'Hãy lấy lại GPS tại điểm khảo sát.'
            : 'Read GPS again at the survey point.',
      );
    }
  }

  checkObservation();
  final schema =
      jsonDecode(await controller.local.attributeSchemaJson()) as List?;
  if (!context.mounted) return null;
  checkObservation();
  final metadata = <String, dynamic>{
    'survey_provider': fix.isMocked ? 'simulated' : 'os',
    'fix_quality': 'unknown',
    if (fix.accuracy.isFinite && fix.accuracy > 0) 'accuracy_m': fix.accuracy,
    if (fix.altitudeAccuracy > 0 && fix.altitude.isFinite)
      'altitude_m': fix.altitude,
    'utc': fix.timestamp.toUtc().toIso8601String(),
  };
  final fields =
      schema?.cast<Map<String, dynamic>>() ??
      [
        {
          'name': 'name',
          'kind': 'text',
          'label': vi ? 'Tên điểm' : 'Point name',
        },
      ];
  final initial = <String, dynamic>{};
  for (final field in fields) {
    final name = field['name'] as String;
    final value = metadata[name];
    if ((field['kind'] == 'text' && value is String) ||
        (field['kind'] == 'number' && value is num) ||
        (field['kind'] == 'integer' && value is int) ||
        (field['kind'] == 'boolean' && value is bool)) {
      initial[name] = value;
    }
  }
  final attrs = fields.isEmpty
      ? <String, dynamic>{}
      : await showSurveyForm(context, vi: vi, fields: fields, initial: initial);
  if (!context.mounted || attrs == null) return null;
  checkObservation();
  return controller.draw(
    'point',
    [fix.longitude, fix.latitude],
    {if (schema == null) ...metadata, ...attrs},
  );
}
