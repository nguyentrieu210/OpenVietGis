import 'dart:convert';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:openvietgis_mobile/features/cloud/mobile_signin.dart';

// In-session refresh of a signed-in MobileSignIn: host link and vault channels are faked,
// the server is a MockClient. Nothing here touches the native Rust store.
const org = '12345678-1234-4234-8234-123456789abc';
const project = '22345678-1234-4234-8234-123456789abc';
const session = '32345678-1234-4234-8234-123456789abc';
const user = '42345678-1234-4234-8234-123456789abc';
final origin = Uri.parse('https://gis.example.invalid');
String token(String prefix, String suffix) => prefix + List.filled(43, suffix).join();
http.Response json(Object value, {int status = 200}) =>
    http.Response(jsonEncode(value), status, headers: {'content-type': 'application/json'});

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  late String device, state;
  Map<String, dynamic> reply(String suffix, int expires) => {
        'iss': origin.origin, 'sub': user, 'session_id': session, 'device_id': device,
        'access_token': token('ovg_ma_', suffix), 'refresh_token': token('ovg_mr_', suffix),
        'token_type': 'Bearer', 'expires_in': expires,
      };
  setUp(() {
    final messenger = TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(const MethodChannel('org.openvietgis/mobile_identity_links'), (call) async {
      switch (call.method) {
        case 'verifiedOrigin':
          return origin.origin;
        case 'openAuthorization':
          final url = Uri.parse((call.arguments as Map)['url'] as String);
          state = url.queryParameters['state']!;
          device = url.queryParameters['device_id']!;
          return true;
        case 'takeCallback':
          return '${origin.origin}/mobile/callback#code=reviewed-code&state=$state&iss=${Uri.encodeComponent(origin.origin)}';
      }
      return null;
    });
    final vault = <String, String>{};
    messenger.setMockMethodCallHandler(const MethodChannel('org.openvietgis/mobile_identity_vault'), (call) async {
      final args = call.arguments as Map;
      switch (call.method) {
        case 'save':
          vault[args['scope'] as String] = args['refresh'] as String;
          return null;
        case 'take':
          return vault.remove(args['scope']);
      }
      vault.remove(args['scope']);
      return null;
    });
  });

  Future<MobileSignIn> signedIn(Future<http.Response> Function(http.Request) server) async {
    final signIn = MobileSignIn(clientFactory: () => MockClient(server));
    await signIn.begin(origin, organization: org, project: project);
    expect(await signIn.complete(origin), true);
    return signIn;
  }

  test('an expiring access token is refreshed once in place and reads continue', () async {
    var refreshes = 0;
    final signIn = await signedIn((r) async {
      final path = r.url.path;
      // The first access token is issued already expiring (1 s lifetime).
      if (path.endsWith('/auth/exchange') || path.endsWith('/auth/session')) return json(reply('a', 1));
      if (path.endsWith('/auth/refresh')) {
        refreshes++;
        expect(jsonDecode(r.body), {'client_id': 'openvietgis-mobile', 'refresh_token': token('ovg_mr_', 'a')});
        return json(reply('b', 600));
      }
      expect(path.endsWith('/layers'), true, reason: path);
      expect(r.headers['authorization'], 'Bearer ${token('ovg_ma_', 'b')}');
      return json({'items': []});
    });
    expect(signIn.signedIn, false);
    expect(signIn.catalogReady, true);
    await Future.wait([signIn.readLayers(), signIn.readLayers()]);
    expect(refreshes, 1, reason: 'concurrent reads share one rotation');
    expect(signIn.signedIn, true);
  });

  test('a refused refresh ends the session and revokes it by the old refresh token', () async {
    final revoked = <Object?>[];
    final signIn = await signedIn((r) async {
      final path = r.url.path;
      if (path.endsWith('/auth/exchange') || path.endsWith('/auth/session')) return json(reply('a', 1));
      if (path.endsWith('/auth/refresh')) return json({'detail': 'invalid'}, status: 401);
      expect(path.endsWith('/auth/revoke'), true, reason: path);
      expect(r.headers.containsKey('authorization'), false);
      revoked.add(jsonDecode(r.body));
      return json({'revoked': true});
    });
    await expectLater(signIn.readLayers(), throwsA(isA<StateError>()));
    expect(revoked, [
      {'client_id': 'openvietgis-mobile', 'refresh_token': token('ovg_mr_', 'a')}
    ]);
    expect(signIn.identityScope, isNull);
    expect(signIn.catalogReady, false);
  });
}
