import 'dart:convert';

typedef SurveyFrame = ({int epsg, String datum});

/// The native exporter supplies a consistent RFC 7946 snapshot of the local project.
/// Export only map positions and the survey-book columns required by Studio.
Map<SurveyFrame, List<Map<String, dynamic>>> photoSurveyBooks(String snapshot) {
  final books = <SurveyFrame, List<Map<String, dynamic>>>{};
  for (final f in jsonDecode(snapshot)['features'] as List) {
    final p = f['properties'] as Map;
    if (!p.containsKey('photo_ref_version')) continue;
    if (p['photo_ref_version'] != 1 ||
        f['geometry']['type'] != 'Point' ||
        p['photo_epsg'] is! int ||
        p['photo_datum'] is! String) {
      throw const FormatException('Unsupported photo marker');
    }
    final frame = (
      epsg: p['photo_epsg'] as int,
      datum: p['photo_datum'] as String,
    );
    final rows = books.putIfAbsent(frame, () => []);
    rows.add({
      'type': 'Feature',
      'id': f['id'],
      'geometry': f['geometry'],
      'properties': {
        for (final k in [
          'ref_version',
          'id',
          'role',
          'epsg',
          'datum',
          'e',
          'n',
          'z',
          'sigma_m',
        ])
          'photo_$k': p['photo_$k'],
      },
    });
  }
  return books;
}
