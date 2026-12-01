import 'dart:async';
import 'package:geolocator/geolocator.dart';
import 'package:material_ui/material_ui.dart';

/// Remaining time for using an observation as a current survey vertex.
Duration freshFixRemaining(DateTime timestamp, DateTime now) {
  final age = now.difference(timestamp);
  const lifetime = Duration(seconds: 30);
  if (age.isNegative || age >= lifetime) return Duration.zero;
  return lifetime - age;
}

class SurveyGpsPanel extends StatefulWidget {
  final bool vi;
  final Position? initial;
  final Future<Position?> Function() acquire;
  final String? Function() error;
  final ValueChanged<Position>? onChoose;
  const SurveyGpsPanel({
    super.key,
    required this.vi,
    required this.initial,
    required this.acquire,
    required this.error,
    this.onChoose,
  });

  @override
  State<SurveyGpsPanel> createState() => _SurveyGpsPanelState();
}

class _SurveyGpsPanelState extends State<SurveyGpsPanel>
    with WidgetsBindingObserver {
  Position? _observation;
  String? _error;
  bool _busy = false;
  int _epoch = 0;
  Timer? _expiry;
  bool _fresh = false;
  void _observe(Position? fix) {
    _expiry?.cancel();
    _observation = fix;
    final remaining = fix == null ? Duration.zero : freshFixRemaining(fix.timestamp, DateTime.now());
    _fresh = remaining > Duration.zero;
    if (_fresh) _expiry = Timer(remaining, () => setState(() => _fresh = false));
  }
  String t(String vi, String en) => widget.vi ? vi : en;

  @override
  void initState() {
    super.initState();
    _observe(widget.initial);
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    _expiry?.cancel();
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.paused ||
        state == AppLifecycleState.hidden) {
      _epoch++;
      setState(() {
        _observe(null);
        _busy = false;
        _error = null;
      });
    }
  }

  Future<void> _read() async {
    if (_busy) return;
    final epoch = ++_epoch;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final fix = await widget.acquire();
      if (!mounted || epoch != _epoch) return;
      setState(() {
        _observe(fix);
        if (fix == null) {
          _error =
              widget.error() ??
              t('Chưa lấy được vị trí.', 'Position unavailable.');
        }
      });
    } catch (_) {
      if (mounted && epoch == _epoch) {
        setState(() {
          _observe(null);
          _error = t('Chưa lấy được vị trí.', 'Position unavailable.');
        });
      }
    } finally {
      if (mounted && epoch == _epoch) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final p = _observation;
    final theme = Theme.of(context);
    return SafeArea(
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 20),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              children: [
                Expanded(
                  child: Text(
                    t('Thông tin GPS', 'GPS information'),
                    style: theme.textTheme.titleLarge,
                  ),
                ),
                IconButton(
                  tooltip: t('Đóng', 'Close'),
                  onPressed: () => Navigator.of(context).pop(),
                  icon: const Icon(Icons.close),
                ),
              ],
            ),
            if (p == null && _error == null && !_busy)
              Text(
                t(
                  'Lấy vị trí của điện thoại tại điểm khảo sát.',
                  'Read the phone position at the survey point.',
                ),
              ),
            if (p != null) ...[
              Text(
                t('Lần đo lúc ', 'Observation at ') +
                    p.timestamp
                        .toLocal()
                        .toIso8601String()
                        .split('.')
                        .first
                        .replaceFirst('T', ' '),
              ),
              const SizedBox(height: 12),
              Text('WGS 84 · EPSG:4326', style: theme.textTheme.labelLarge),
              SelectableText(
                '${t("Vĩ độ", "Latitude")}   ${p.latitude.toStringAsFixed(7)}°\n${t("Kinh độ", "Longitude")}   ${p.longitude.toStringAsFixed(7)}°',
                style: theme.textTheme.titleMedium,
              ),
              if (p.accuracy.isFinite && p.accuracy > 0)
                Text(
                  '${t("Độ chính xác ngang", "Horizontal accuracy")}   ±${p.accuracy.toStringAsFixed(1)} m',
                ),
              if (p.altitude.isFinite &&
                  p.altitudeAccuracy.isFinite &&
                  p.altitudeAccuracy > 0)
                Text(
                  '${t("Độ cao GPS", "GPS altitude")}   ${p.altitude.toStringAsFixed(1)} ±${p.altitudeAccuracy.toStringAsFixed(1)} m',
                ),
              if (p.speed.isFinite && p.speed >= 0 && p.speedAccuracy > 0)
                Text(
                  '${t("Tốc độ", "Speed")}   ${(p.speed * 3.6).toStringAsFixed(1)} km/h',
                ),
              if (p.speed > 0 &&
                  p.heading.isFinite &&
                  p.heading >= 0 &&
                  p.heading < 360 &&
                  p.headingAccuracy > 0)
                Text(
                  '${t("Hướng di chuyển", "Course over ground")}   ${p.heading.toStringAsFixed(0)}°',
                ),
              if (p.isMocked)
                Text(t('Nguồn vị trí mô phỏng', 'Simulated location source')),
            ],
            if (_error != null)
              Semantics(liveRegion: true, child: Text(_error!)),
            if (p != null && widget.onChoose != null) ...[
              if (!_fresh)
                Text(t('Vị trí đã cũ. Lấy lại GPS để lưu điểm.', 'Position expired. Read GPS again to save a point.')),
              FilledButton.icon(
                onPressed: !_fresh || _busy ? null : () {
                  if (freshFixRemaining(p.timestamp, DateTime.now()) > Duration.zero) widget.onChoose!(p);
                },
                icon: const Icon(Icons.add_location_alt),
                label: Text(t('Ghi điểm tại vị trí này', 'Record point here')),
              ),
            ],
            const SizedBox(height: 12),
            FilledButton.icon(
              onPressed: _busy ? null : _read,
              icon: const Icon(Icons.gps_fixed),
              label: Text(
                _busy
                    ? t('Đang lấy GPS…', 'Reading GPS…')
                    : t('Lấy vị trí GPS', 'Read GPS position'),
              ),
            ),
          ],
        ),
      ),
    );
  }
}
