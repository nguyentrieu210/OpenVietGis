import 'dart:convert';
import 'package:http/http.dart' as http;
import 'package:test/test.dart';
import 'package:openvietgis_sdk/openvietgis_sdk.dart';

const uid = '12345678-1234-1234-1234-123456789abc';
const other = '22345678-1234-1234-1234-123456789abc';
Scope scope() => Scope(
    origin: 'https://gis.example.invalid', issuer: 'instance', subject: uid,
    organization: uid, project: uid, session: uid);

class FixtureTransport implements HumanTransport {
  @override
  final Scope scope;
  final List<http.Request> sent = [];
  int status = 200;
  Object? body = <String, dynamic>{};
  Map<String, String> headers = {'content-type': 'application/json'};
  FixtureTransport(this.scope);
  @override
  Future<http.StreamedResponse> send(http.Request request) async {
    sent.add(request);
    final bytes = status == 204 ? <int>[] : utf8.encode(jsonEncode(body));
    return http.StreamedResponse(Stream.value(bytes), status, headers: headers);
  }

  @override
  void close() {}
}

Map<String, dynamic> publication(String status) => {
      'id': uid, 'project_id': other, 'operation_id': uid, 'origin_ref': 'local-1', 'status': status,
      'expires_at': '2026-12-03T00:00:00Z', 'manifest': {'layers': []}, 'layer_map': null,
    };

Map<String, dynamic> lineage() => {
      'project_id': other, 'relation': 'clone', 'origin_kind': 'project', 'operation_id': uid,
      'feature_id_policy': 'preserve', 'origin_ref': null, 'origin_project_id': null,
      'origin_revision': null, 'origin_visible': false, 'completeness': {'features': 3},
    };

void main() {
  CollaborationLifecycleClient make(FixtureTransport t, {String? csrf = 'tok'}) =>
      CollaborationLifecycleClient(scope(), t, csrfToken: () => csrf);

  test('publish routes, methods, CSRF header and body; replay-safe typed result', () async {
    final t = FixtureTransport(scope())..body = publication('staged');
    final c = make(t);
    final layer = const PublishManifestLayer(
        localLayerId: 'roads', name: 'Roads', featureCount: 0, storedCrs: 4326, idsSha256: '0');
    final p = await c.stagePublication(
        operationId: uid, name: 'Hanoi', slug: 'hanoi', originRef: 'local-1', layers: [layer]);
    expect(p.status, 'staged');
    expect(t.sent.last.method, 'POST');
    expect(t.sent.last.url.path, '/api/v1/organizations/$uid/project-publications');
    expect(t.sent.last.headers['x-openvietgis-csrf'], 'tok');
    expect(t.sent.last.followRedirects, false);
    expect(jsonDecode(t.sent.last.body)['manifest']['layers'][0]['local_layer_id'], 'roads');
    expect(jsonDecode(t.sent.last.body)['manifest']['layers'][0]['stored_crs'], 4326);
    await c.getPublication(other);
    expect(t.sent.last.method, 'GET');
    expect(t.sent.last.headers.containsKey('x-openvietgis-csrf'), false);
    await c.commitPublication(other, [LayerBinding('roads', uid)]);
    expect(t.sent.last.url.path.endsWith('/project-publications/$other/commit'), true);
    await c.abortPublication(other);
    expect(t.sent.last.url.path.endsWith('/abort'), true);
  });

  test('list, clone and lineage address this client\'s own project only', () async {
    final t = FixtureTransport(scope())..body = [publication('committed')];
    final c = make(t);
    expect((await c.listPublications(status: 'committed')).single.status, 'committed');
    expect(t.sent.last.url.queryParameters, {'status': 'committed'});
    t.body = {'project': {'id': other}, 'lineage': lineage(), 'replayed': true};
    final clone = await c.cloneProject(operationId: uid, name: 'Copy', slug: 'copy', fork: true);
    expect(jsonDecode(t.sent.last.body)['relation'], 'fork');
    expect(clone.replayed, true);
    expect(clone.lineage.originVisible, false);
    expect(t.sent.last.url.path, '/api/v1/organizations/$uid/projects/$uid/clone');
    t.body = null;
    expect(await c.lineage(), isNull);
    expect(t.sent.last.url.path, '/api/v1/organizations/$uid/projects/$uid/lineage');
  });

  test('branch lifecycle, feature versions and regions use the Rust API paths', () async {
    final t = FixtureTransport(scope());
    final c = make(t);
    final base = '/api/v1/organizations/$uid/projects/$uid';
    await c.createBranch(sourceId: other, name: 'review', requireReview: true);
    await c.saveBranchDraft(other, 1, []);
    expect(jsonDecode(t.sent.last.body).containsKey('acknowledge_native_crs'), false);
    await c.saveBranchDraft(other, 1, [], acknowledgeNativeCrs: 9210);
    expect(jsonDecode(t.sent.last.body)['acknowledge_native_crs'], 9210);
    await c.rebaseBranch(other, 1, 'r');
    await c.requestBranchReview(other, 1, uid);
    await c.decideBranchReview(other, approve: true);
    await c.mergeBranch(other, 1, rebasePolicy: 'independent-features-v1');
    expect(jsonDecode(t.sent.last.body)['rebase_policy'], 'independent-features-v1');
    await c.reopenBranch(other);
    await c.transferBranch(other, uid);
    t.body = {'source_id': uid, 'content_revision': 'a', 'schema_revision': 'b', 'items': [
      {'feature_id': 'f1', 'exists': true, 'tombstone': false, 'feature_revision': null,
       'last_op': null, 'content_revision_at_change': null, 'created_generation': 1}]};
    final versions = await c.featureVersions(other, ['f1']);
    expect(versions.items.single.createdGeneration, 1);
    t.body = {'items': []};
    await c.listRegions();
    await c.updateRegion(other, {'expected_boundary_revision': 1, 'status': 'active'});
    await c.grantRegion(other, {'group_id': uid, 'layer_id': uid, 'actions': ['read']});
    expect(t.sent.map((r) => r.url.path).toList(), [
      '$base/editing/branches', '$base/editing/branches/$other/draft',
      '$base/editing/branches/$other/draft', '$base/editing/branches/$other/rebase',
      '$base/editing/branches/$other/review', '$base/editing/branches/$other/review/decide',
      '$base/editing/branches/$other/merge', '$base/editing/branches/$other/reopen',
      '$base/editing/branches/$other/transfer', '$base/sources/$other/feature-versions',
      '$base/access/regions', '$base/access/regions/$other', '$base/access/regions/$other/grants',
    ]);
    expect(t.sent.map((r) => r.method).toList(),
        ['POST', 'PUT', 'PUT', 'POST', 'POST', 'POST', 'POST', 'POST', 'POST', 'POST', 'GET', 'PATCH', 'POST']);
  });

  test('capabilities read optional flags as null when a server does not advertise them', () async {
    final t = FixtureTransport(scope());
    final c = make(t);
    final base = '/api/v1/organizations/$uid/projects/$uid';
    t.body = {
      'rebase_profiles': ['independent-attributes-v1'],
      'limits': {'max_operations_per_commit': 100, 'max_rebase_operations': 50},
    };
    var caps = await c.capabilities();
    expect(t.sent.single.url.path, '$base/editing/capabilities');
    expect(t.sent.single.method, 'GET');
    expect(caps.rebaseProfiles, ['independent-attributes-v1']);
    expect(caps.limits['max_operations_per_commit'], 100);
    expect([caps.featureRevisionPreconditions, caps.featureSetLease, caps.leaseToken, caps.branchCrsAcknowledgement],
        [null, null, null, null]);
    t.body = {
      'rebase_profiles': [],
      'limits': {},
      'feature_revision_preconditions': true,
      'feature_set_lease': {'max_features_per_request': 100, 'max_active_leases_per_actor': 300},
      'lease_token': false,
      'branch_crs_acknowledgement': true,
    };
    caps = await c.capabilities();
    expect([caps.featureRevisionPreconditions, caps.leaseToken, caps.branchCrsAcknowledgement], [true, false, true]);
    expect(caps.featureSetLease?.maxFeaturesPerRequest, 100);
    expect(caps.featureSetLease?.maxActiveLeasesPerActor, 300);
    // A missing, boolean or incomplete object is "not advertised", never a guess.
    for (final bad in [null, true, <String, dynamic>{'max_features_per_request': 100}]) {
      t.body = {'rebase_profiles': [], 'limits': {}, if (bad != null) 'feature_set_lease': bad};
      expect((await c.capabilities()).featureSetLease, isNull);
    }
    t.body = {'rebase_profiles': 'x', 'limits': {}};
    await expectLater(c.capabilities(), throwsFormatException);
  });

  test('set lease acquire and release use the batch routes, CSRF and an all-or-nothing body', () async {
    final t = FixtureTransport(scope());
    final c = make(t);
    final base = '/api/v1/organizations/$uid/projects/$uid';
    t.body = {'items': [
      {'source_id': other, 'feature_id': 'f1', 'actor_id': uid, 'actor_name': 'A', 'expires_at': '2026-12-03T00:00:45Z'},
    ]};
    final leases = await c.acquireFeatureSetLease(other, ['f1', 'f2'], uid);
    expect(leases.single.featureId, 'f1');
    t.body = {'released': true, 'count': 2};
    expect(await c.releaseFeatureSetLease(other, ['f1', 'f2'], uid), 2);
    expect(t.sent.map((r) => r.url.path).toList(),
        ['$base/collaboration/edit-locks/batch', '$base/collaboration/edit-locks/batch/release']);
    expect(t.sent.map((r) => r.method).toList(), ['POST', 'POST']);
    for (final r in t.sent) {
      expect(r.headers['x-openvietgis-csrf'], 'tok');
      expect(jsonDecode(r.body), {'source_id': other, 'feature_ids': ['f1', 'f2'], 'token': uid});
    }
    // A conflict keeps its code; nothing is acquired and nothing is retried.
    t.status = 409;
    t.body = {'code': 'FEATURE_LOCKED', 'message': 'held'};
    await expectLater(c.acquireFeatureSetLease(other, ['f1'], uid),
        throwsA(isA<LifecycleError>().having((e) => e.code, 'code', 'FEATURE_LOCKED')));
    expect(t.sent.length, 3);
    // Local guards send nothing.
    for (final bad in [<String>[], List.generate(101, (i) => 'f$i'), ['f1', 'f1'], ['']]) {
      await expectLater(c.acquireFeatureSetLease(other, bad, uid), throwsArgumentError);
    }
    await expectLater(c.acquireFeatureSetLease('nope', ['f1'], uid), throwsArgumentError);
    await expectLater(c.releaseFeatureSetLease(other, ['f1'], 'nope'), throwsArgumentError);
    expect(t.sent.length, 3);
    final noCsrf = make(FixtureTransport(scope()), csrf: null);
    await expectLater(noCsrf.acquireFeatureSetLease(other, ['f1'], uid), throwsStateError);
  });

  test('branch stored_crs is read from create, get and list responses and is null when absent', () async {
    final t = FixtureTransport(scope());
    final c = make(t);
    t.body = {'id': other, 'source_id': uid, 'name': 'b', 'status': 'open', 'draft_revision': 1, 'stored_crs': 9210};
    expect(DataBranch.fromJson(await c.createBranch(sourceId: uid, name: 'b')).storedCrs, 9210);
    expect((await c.getBranch(other)).storedCrs, 9210);
    t.body = {'items': [
      {'id': other, 'source_id': uid, 'name': 'b', 'status': 'open', 'draft_revision': 1},
    ]};
    expect((await c.listBranches()).single.storedCrs, isNull);
  });

  test('204 actions and DELETE carry CSRF and return nothing', () async {
    final t = FixtureTransport(scope())..status = 204;
    final c = make(t);
    await c.closeBranch(other);
    await c.rejectBranch(other, note: 'no');
    await c.archiveBranch(other);
    await c.unassignRegion(other, uid);
    expect(t.sent.last.method, 'DELETE');
    expect(t.sent.every((r) => r.headers['x-openvietgis-csrf'] == 'tok'), true);
  });

  test('coded refusals keep their code; contention and rate limit are retryable', () async {
    final t = FixtureTransport(scope());
    final c = make(t);
    t.status = 409;
    t.body = {'code': 'PROJECT_SLUG_EXISTS', 'message': 'taken'};
    var e = await c.abortPublication(uid).then<Object>((_) => 'ok', onError: (Object x) => x);
    expect((e as LifecycleError).code, 'PROJECT_SLUG_EXISTS');
    expect(e.retryable, false);
    t.status = 429;
    t.headers = {'content-type': 'application/json', 'retry-after': '60'};
    t.body = {'code': 'RATE_LIMITED', 'message': 'slow down'};
    e = await c.cloneProject(operationId: uid, name: 'a', slug: 'a').then<Object>((_) => 'ok', onError: (Object x) => x);
    expect((e as LifecycleError).retryable, true);
    expect(e.retryAfterSeconds, 60);
    t.status = 503;
    t.body = {'code': 'LIFECYCLE_BUSY', 'message': 'busy'};
    e = await c.commitPublication(uid, [LayerBinding('a', uid)]).then<Object>((_) => 'ok', onError: (Object x) => x);
    expect((e as LifecycleError).code, 'LIFECYCLE_BUSY');
    expect(e.retryable, true);
    expect(t.sent.length, 3, reason: 'no automatic retry');
  });

  test('local guards: scope, CSRF, ids and bounds; nothing is sent', () async {
    final t = FixtureTransport(scope());
    expect(() => CollaborationLifecycleClient(
        Scope(origin: 'https://other.example.invalid', issuer: 'instance', subject: uid,
            organization: uid, project: uid, session: uid), t, csrfToken: () => 'x'), throwsArgumentError);
    t.body = <dynamic>[];
    final noToken = make(t, csrf: null);
    await expectLater(noToken.abortPublication(uid), throwsStateError);
    await expectLater(noToken.listPublications(), completes);
    final c = make(t);
    expect(() => c.getBranch('not-a-uuid'), throwsArgumentError);
    expect(() => c.featureVersions(uid, []), throwsArgumentError);
    expect(() => c.mergeBranch(uid, 1, rebasePolicy: 'x'), throwsArgumentError);
    expect(() => c.listPublications(status: 'open'), throwsArgumentError);
    t.status = 302;
    await expectLater(c.getPublication(uid), throwsA(isA<ProtocolError>()));
    c.close();
    await expectLater(c.listPublications(), throwsStateError);
    expect(t.sent.length, 2);
  });
}
