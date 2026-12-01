import 'dart:convert';

import 'package:material_ui/material_ui.dart';

/// Survey-book coordinates and uncertainty have their own source and frame.
/// Keep them separate from the phone fix used to locate the point on the map.
class PhotoReferenceForm extends StatefulWidget {
  const PhotoReferenceForm({
    super.key,
    required this.attributes,
    required this.vi,
    required this.save,
  });
  final Map<String, dynamic> attributes;
  final bool vi;
  final Future<void> Function(Map<String, dynamic>) save;

  @override
  State<PhotoReferenceForm> createState() => _PhotoReferenceFormState();
}

class _PhotoReferenceFormState extends State<PhotoReferenceForm> {
  final form = GlobalKey<FormState>();
  final fields = <String, String>{};
  String? role;
  bool saving = false;
  String? error;

  String t(String vi, String en) => widget.vi ? vi : en;
  @override
  void initState() {
    super.initState();
    final a = widget.attributes;
    for (final key in ['id', 'epsg', 'datum', 'e', 'n', 'z', 'sigma_m']) {
      fields[key] =
          (a['photo_$key'] ?? (key == 'id' ? a['name'] : null))?.toString() ??
          '';
    }
    if (['control', 'checkpoint'].contains(a['photo_role'])) {
      role = a['photo_role'] as String;
    }
  }

  Widget field(String key, String label) {
    final numeric = !['id', 'datum'].contains(key);
    return TextFormField(
      enabled: !saving,
      initialValue: fields[key],
      decoration: InputDecoration(labelText: label),
      keyboardType: numeric
          ? const TextInputType.numberWithOptions(signed: true, decimal: true)
          : TextInputType.text,
      onChanged: (v) => fields[key] = v.trim(),
      validator: (value) {
        final v = (value ?? '').trim();
        if (v.isEmpty) return t('Bắt buộc', 'Required');
        if (key == 'id') {
          return RegExp(r'^[a-zA-Z0-9_-]{1,128}$').hasMatch(v)
              ? null
              : t(
                  'Dùng chữ A–Z, số, dấu - hoặc _.',
                  'Use letters A–Z, digits, - or _.',
                );
        }
        if (key == 'datum') {
          return utf8.encode(v).length <= 128 &&
                  !RegExp(r'[\x00-\x1f\x7f-\x9f]').hasMatch(v)
              ? null
              : t('Tên mốc cao độ không hợp lệ', 'Invalid vertical datum');
        }
        if (key == 'epsg') {
          return RegExp(r'^(326|327)(0[1-9]|[1-5]\d|60)$').hasMatch(v)
              ? null
              : t('Nhập mã EPSG UTM WGS 84', 'Enter a WGS 84 UTM EPSG code');
        }
        final n = double.tryParse(v);
        if (n == null || !n.isFinite) {
          return t('Nhập số hữu hạn', 'Enter a finite number');
        }
        if (key == 'e' && (n < 100000 || n > 900000)) {
          return '100000 – 900000 m';
        }
        if (key == 'n' && (n < 0 || n > 10000000)) return '0 – 10000000 m';
        if (key == 'sigma_m' && (n <= 0 || n > 1000000)) {
          return '0 < σ ≤ 1000000 m';
        }
        return null;
      },
    );
  }

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: !saving,
    child: AlertDialog(
      title: Text(t('Mốc đo ảnh', 'Photo survey marker')),
      content: Form(
        key: form,
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                t(
                  'Nhập số liệu từ sổ đo của mốc này. Vị trí GPS trên bản đồ được lưu riêng.',
                  'Enter the survey-book values for this marker. The map location is stored separately.',
                ),
              ),
              field('id', t('Mã mốc', 'Marker ID')),
              DropdownButtonFormField<String>(
                initialValue: role,
                decoration: InputDecoration(labelText: t('Vai trò', 'Role')),
                items: [
                  DropdownMenuItem(
                    value: 'control',
                    child: Text(t('Khống chế', 'Ground control')),
                  ),
                  DropdownMenuItem(
                    value: 'checkpoint',
                    child: Text(
                      t('Kiểm tra độc lập', 'Independent checkpoint'),
                    ),
                  ),
                ],
                onChanged: saving ? null : (v) => role = v,
                validator: (v) =>
                    v == null ? t('Chọn vai trò', 'Choose a role') : null,
              ),
              field('epsg', 'WGS 84 UTM · EPSG'),
              field('datum', t('Mốc cao độ', 'Vertical datum')),
              field('e', 'E (m)'),
              field('n', 'N (m)'),
              field('z', 'Z (m)'),
              field(
                'sigma_m',
                t('Độ lệch chuẩn σ (m)', 'Standard deviation σ (m)'),
              ),
              if (error != null)
                Semantics(liveRegion: true, child: Text(error!)),
            ],
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: saving ? null : () => Navigator.pop(context),
          child: Text(t('Hủy', 'Cancel')),
        ),
        FilledButton(
          onPressed: saving
              ? null
              : () async {
                  if (saving || !form.currentState!.validate()) return;
                  setState(() {
                    saving = true;
                    error = null;
                  });
                  try {
                    await widget.save(<String, dynamic>{
                      ...widget.attributes,
                      'photo_ref_version': 1,
                      'photo_id': fields['id']!.trim(),
                      'photo_role': role,
                      'photo_epsg': int.parse(fields['epsg']!),
                      'photo_datum': fields['datum']!.trim(),
                      for (final k in ['e', 'n', 'z', 'sigma_m'])
                        'photo_$k': double.parse(fields[k]!),
                    });
                    if (context.mounted) Navigator.pop(context, true);
                  } catch (_) {
                    if (mounted) {
                      setState(() {
                        saving = false;
                        error = t(
                          'Không lưu được mốc. Kiểm tra phiên bản điểm và các trường biểu mẫu của dự án.',
                          'Marker not saved. Check the point revision and project attribute schema.',
                        );
                      });
                    }
                  }
                },
          child: Text(t('Lưu mốc', 'Save marker')),
        ),
      ],
    ),
  );
}
