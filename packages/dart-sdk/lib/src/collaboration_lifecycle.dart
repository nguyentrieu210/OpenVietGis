import 'dart:async';
import 'dart:convert';
import 'package:http/http.dart' as http;
import 'managed.dart';
import 'scope.dart';

// SPEC 085 sections 04A, 06A, 06B and 07 callers (project publish, clone and lineage,
// data branches and review, feature versions, regions). Wire shapes mirror
// contracts/openapi/collaboration-scope-api.yaml and packages/client-sdk. UNVERIFIED.
//
// ONLINE ONLY. Every call needs a live server answer: there is no queue, no cache, no
// offline write path and no automatic retry (a retry is the caller's explicit decision with
// the same operation_id). The client never creates credentials.
//
// BLOCKER (see docs/integration/spec085-attribute-rebase.md): the server accepts these
// routes only from a web session cookie plus the CSRF header, or a service key. The
// reviewed mobile transport (ScopedMobileTransport) carries neither on purpose, so no
// production Flutter transport can send them yet; a host that can must be explicitly
// qualified and must supply a HumanTransport whose scope matches. Do not relax the mobile
// transport allow-list to make this work.

/// A refused call with the server's stable code (PROJECT_SLUG_EXISTS, RATE_LIMITED,
/// LIFECYCLE_BUSY, LIFECYCLE_TIMEOUT, PUBLICATION_INVENTORY_MISMATCH, ...). The message is
/// server text and is never parsed for decisions.
final class LifecycleError implements Exception {
  final int status;
  final String code;
  final String message;
  final int? retryAfterSeconds;
  const LifecycleError(this.status, this.code, this.message, [this.retryAfterSeconds]);

  /// Safe to repeat the same request (same operation_id): nothing was changed.
  bool get retryable =>
      status == 429 || status == 503 || code == 'LIFECYCLE_BUSY' || code == 'LIFECYCLE_TIMEOUT';

  @override
  String toString() => 'LifecycleError($status,$code)';
}

final class PublishManifestLayer {
  final String localLayerId, name, idsSha256;
  final int featureCount;
  /// CRS the layer is stored in; commit answers 409 PUBLICATION_CRS_MISMATCH when it differs.
  final int storedCrs;
  const PublishManifestLayer({
    required this.localLayerId,
    required this.name,
    required this.featureCount,
    required this.storedCrs,
    required this.idsSha256,
  });
  Json toJson() => {
        'local_layer_id': localLayerId,
        'name': name,
        'feature_count': featureCount,
        'stored_crs': storedCrs,
        'ids_sha256': idsSha256,
      };
}

final class LayerBinding {
  final String localLayerId, layerId;
  const LayerBinding(this.localLayerId, this.layerId);
  Json toJson() => {'local_layer_id': localLayerId, 'layer_id': layerId};
}

final class Publication {
  final String id, projectId, operationId, originRef, status;
  final DateTime expiresAt;
  final Json manifest;
  final List<Json>? layerMap;
  const Publication({
    required this.id,
    required this.projectId,
    required this.operationId,
    required this.originRef,
    required this.status,
    required this.expiresAt,
    required this.manifest,
    required this.layerMap,
  });
  factory Publication.fromJson(Json j) => Publication(
        id: _str(j, 'id'),
        projectId: _str(j, 'project_id'),
        operationId: _str(j, 'operation_id'),
        originRef: _str(j, 'origin_ref'),
        status: _str(j, 'status'),
        expiresAt: DateTime.parse(_str(j, 'expires_at')),
        manifest: (j['manifest'] as Map).cast<String, dynamic>(),
        layerMap: (j['layer_map'] as List?)?.map((e) => (e as Map).cast<String, dynamic>()).toList(),
      );
}

final class ProjectLineage {
  final String projectId, relation, originKind, operationId, featureIdPolicy;
  final String? originRef, originProjectId, originRevision;
  final bool originVisible;
  final Json completeness;
  const ProjectLineage({
    required this.projectId,
    required this.relation,
    required this.originKind,
    required this.operationId,
    required this.featureIdPolicy,
    required this.originRef,
    required this.originProjectId,
    required this.originRevision,
    required this.originVisible,
    required this.completeness,
  });
  factory ProjectLineage.fromJson(Json j) => ProjectLineage(
        projectId: _str(j, 'project_id'),
        relation: _str(j, 'relation'),
        originKind: _str(j, 'origin_kind'),
        operationId: _str(j, 'operation_id'),
        featureIdPolicy: _str(j, 'feature_id_policy'),
        originRef: j['origin_ref'] as String?,
        originProjectId: j['origin_project_id'] as String?,
        originRevision: j['origin_revision'] as String?,
        originVisible: j['origin_visible'] == true,
        completeness: (j['completeness'] as Map).cast<String, dynamic>(),
      );
}

final class CloneResult {
  final Json project;
  final ProjectLineage lineage;
  /// True when the server answered a retried operation with the original result.
  final bool replayed;
  const CloneResult(this.project, this.lineage, this.replayed);
  factory CloneResult.fromJson(Json j) => CloneResult(
        (j['project'] as Map).cast<String, dynamic>(),
        ProjectLineage.fromJson((j['lineage'] as Map).cast<String, dynamic>()),
        j['replayed'] == true,
      );
}

final class FeatureVersion {
  final String featureId;
  final bool exists, tombstone;
  final String? featureRevision, lastOp, contentRevisionAtChange;
  final int createdGeneration;
  const FeatureVersion({
    required this.featureId,
    required this.exists,
    required this.tombstone,
    required this.featureRevision,
    required this.lastOp,
    required this.contentRevisionAtChange,
    required this.createdGeneration,
  });
  factory FeatureVersion.fromJson(Json j) => FeatureVersion(
        featureId: _str(j, 'feature_id'),
        exists: j['exists'] == true,
        tombstone: j['tombstone'] == true,
        featureRevision: j['feature_revision'] as String?,
        lastOp: j['last_op'] as String?,
        contentRevisionAtChange: j['content_revision_at_change'] as String?,
        createdGeneration: (j['created_generation'] as num).toInt(),
      );
}

final class FeatureVersions {
  final String sourceId, contentRevision, schemaRevision;
  final List<FeatureVersion> items;
  const FeatureVersions(this.sourceId, this.contentRevision, this.schemaRevision, this.items);
  factory FeatureVersions.fromJson(Json j) => FeatureVersions(
        _str(j, 'source_id'),
        _str(j, 'content_revision'),
        _str(j, 'schema_revision'),
        (j['items'] as List).map((e) => FeatureVersion.fromJson((e as Map).cast<String, dynamic>())).toList(),
      );
}

final class DataBranch {
  final String id, sourceId, name, status, reviewStatus;
  final int draftRevision;
  final String? reviewerUserId;
  /// Source CRS recorded when the branch was created (the create and get responses carry it; a list summary may
  /// not). Merge and re-pin are refused with 409 BRANCH_CRS_CHANGED if the source CRS differs. Null = not reported.
  final int? storedCrs;
  const DataBranch({
    required this.id,
    required this.sourceId,
    required this.name,
    required this.status,
    required this.reviewStatus,
    required this.draftRevision,
    required this.reviewerUserId,
    this.storedCrs,
  });
  factory DataBranch.fromJson(Json j) => DataBranch(
        id: _str(j, 'id'),
        sourceId: _str(j, 'source_id'),
        name: _str(j, 'name'),
        status: _str(j, 'status'),
        reviewStatus: (j['review_status'] as String?) ?? 'none',
        draftRevision: (j['draft_revision'] as num).toInt(),
        reviewerUserId: j['reviewer_user_id'] as String?,
        storedCrs: (j['stored_crs'] as num?)?.toInt(),
      );
}

/// The server's feature-set lease limits (the `feature_set_lease` capability is an object, not a flag).
final class FeatureSetLeaseLimits {
  final int maxFeaturesPerRequest, maxActiveLeasesPerActor;
  const FeatureSetLeaseLimits(this.maxFeaturesPerRequest, this.maxActiveLeasesPerActor);
}

/// Profiles and limits to negotiate before editing (static values, readable by scoped members). The new capabilities
/// are optional because older servers do not send them: null = not advertised, never "false".
/// [featureSetLease] is the limits object; the other three are booleans.
final class EditingCapabilities {
  final List<String> rebaseProfiles;
  final Map<String, int> limits;
  final FeatureSetLeaseLimits? featureSetLease;
  final bool? featureRevisionPreconditions, leaseToken, branchCrsAcknowledgement;
  const EditingCapabilities({
    required this.rebaseProfiles,
    required this.limits,
    this.featureRevisionPreconditions,
    this.featureSetLease,
    this.leaseToken,
    this.branchCrsAcknowledgement,
  });
  static bool? _flag(Json j, String key) => j[key] is bool ? j[key] as bool : null;
  static FeatureSetLeaseLimits? _leaseLimits(Object? v) {
    if (v is! Map) return null;
    final features = v['max_features_per_request'], leases = v['max_active_leases_per_actor'];
    return features is num && leases is num ? FeatureSetLeaseLimits(features.toInt(), leases.toInt()) : null;
  }
  factory EditingCapabilities.fromJson(Json j) {
    final profiles = j['rebase_profiles'];
    final limits = j['limits'];
    if (profiles is! List || profiles.any((e) => e is! String) || limits is! Map) {
      throw const FormatException('INVALID_RESPONSE');
    }
    return EditingCapabilities(
      rebaseProfiles: profiles.cast<String>().toList(),
      limits: {
        for (final e in limits.entries)
          if (e.key is String && e.value is num) e.key as String: (e.value as num).toInt(),
      },
      featureRevisionPreconditions: _flag(j, 'feature_revision_preconditions'),
      featureSetLease: _leaseLimits(j['feature_set_lease']),
      leaseToken: _flag(j, 'lease_token'),
      branchCrsAcknowledgement: _flag(j, 'branch_crs_acknowledgement'),
    );
  }
}

/// One feature held by an all-or-nothing set lease.
final class FeatureLease {
  final String sourceId, featureId, actorId, actorName;
  final DateTime expiresAt;
  const FeatureLease({
    required this.sourceId,
    required this.featureId,
    required this.actorId,
    required this.actorName,
    required this.expiresAt,
  });
  factory FeatureLease.fromJson(Json j) => FeatureLease(
        sourceId: _str(j, 'source_id'),
        featureId: _str(j, 'feature_id'),
        actorId: _str(j, 'actor_id'),
        actorName: _str(j, 'actor_name'),
        expiresAt: DateTime.parse(_str(j, 'expires_at')),
      );
}

String _str(Json j, String key) {
  final v = j[key];
  if (v is! String) throw const FormatException('INVALID_RESPONSE');
  return v;
}

/// Typed, online-only client for the routes above over an injected [HumanTransport].
final class CollaborationLifecycleClient {
  final HumanTransport _transport;
  final Scope scope;
  final String? Function() _csrf;
  bool _closed = false;

  /// [csrfToken] supplies the current CSRF header value for write calls; a write without
  /// one is refused locally and never sent.
  CollaborationLifecycleClient(this.scope, this._transport, {required String? Function() csrfToken})
      : _csrf = csrfToken {
    if (!scope.same(_transport.scope)) throw ArgumentError('Scope mismatch');
  }

  void close() {
    _closed = true;
    _transport.close();
  }

  // ---- paths: only this client's organization and project are ever addressed ----

  Uri _uri(List<String> segments, [Map<String, String>? query]) => scope.origin.replace(
      pathSegments: ['api', 'v1', 'organizations', scope.organization, ...segments],
      queryParameters: query);
  List<String> get _project => ['projects', scope.project];
  List<String> get _branches => [..._project, 'editing', 'branches'];
  List<String> get _regions => [..._project, 'access', 'regions'];
  static void _id(String id) {
    if (!Scope.isUuid(id)) throw ArgumentError('Invalid UUID');
  }

  Future<Object?> _call(String method, Uri uri, {Object? body, bool write = false}) async {
    if (_closed || !scope.same(_transport.scope)) throw StateError('SCOPE_CLOSED');
    final request = http.Request(method, uri)
      ..followRedirects = false
      ..headers['accept'] = 'application/json';
    if (write) {
      final token = _csrf();
      if (token == null || token.isEmpty || token.length > 256) throw StateError('CSRF_REQUIRED');
      request.headers['x-openvietgis-csrf'] = token;
    }
    if (body != null) {
      final bytes = utf8.encode(jsonEncode(body));
      if (bytes.length > 1024 * 1024) throw StateError('PAYLOAD_LIMIT');
      request.headers['content-type'] = 'application/json';
      request.bodyBytes = bytes;
    }
    // No automatic retry, including 429 and 503: the caller decides, with the same operation_id.
    final response = await _transport.send(request).timeout(const Duration(seconds: 130));
    final data = <int>[];
    await for (final chunk in response.stream.timeout(const Duration(seconds: 30))) {
      if (data.length + chunk.length > 4 * 1024 * 1024) throw StateError('RESPONSE_LIMIT');
      data.addAll(chunk);
    }
    final status = response.statusCode;
    if (status >= 300 && status < 400) throw const ProtocolError(403, 'REDIRECT_DENIED');
    if (status == 204) return null;
    final text = utf8.decode(data);
    final decoded = text.isEmpty ? null : jsonDecode(text);
    if (status < 200 || status >= 300) throw _refusal(status, decoded, response.headers);
    return decoded;
  }

  static LifecycleError _refusal(int status, Object? body, Map<String, String> headers) {
    var code = 'REQUEST_REJECTED', message = '';
    if (body is Map) {
      if (body['code'] is String) code = body['code'] as String;
      final m = body['message'] ?? body['detail'];
      if (m is String) message = m.length > 500 ? m.substring(0, 500) : m;
    }
    if (status == 429 && code == 'REQUEST_REJECTED') code = 'RATE_LIMITED';
    return LifecycleError(status, code, message, int.tryParse(headers['retry-after'] ?? ''));
  }

  Future<Json> _object(String method, Uri uri, {Object? body, bool write = false}) async {
    final v = await _call(method, uri, body: body, write: write);
    if (v is! Map) throw const ProtocolError(502, 'INVALID_RESPONSE');
    return v.cast<String, dynamic>();
  }

  // ---- 04A project publish, clone, lineage ----

  Future<Publication> stagePublication({
    required String operationId,
    required String name,
    required String slug,
    required String originRef,
    required List<PublishManifestLayer> layers,
    String? workspaceId,
    String? originRevision,
  }) async {
    _id(operationId);
    if (workspaceId != null) _id(workspaceId);
    if (layers.isEmpty || layers.length > 200) throw ArgumentError('Invalid manifest');
    return Publication.fromJson(await _object('POST', _uri(['project-publications']), write: true, body: {
      'operation_id': operationId,
      if (workspaceId != null) 'workspace_id': workspaceId,
      'name': name,
      'slug': slug,
      'origin_ref': originRef,
      if (originRevision != null) 'origin_revision': originRevision,
      'manifest': {'layers': layers.map((l) => l.toJson()).toList()},
    }));
  }

  Future<List<Publication>> listPublications({String? status}) async {
    if (status != null && !['staged', 'committed', 'aborted'].contains(status)) {
      throw ArgumentError('Invalid status');
    }
    final v = await _call('GET', _uri(['project-publications'], {if (status != null) 'status': status}));
    if (v is! List) throw const ProtocolError(502, 'INVALID_RESPONSE');
    return v.map((e) => Publication.fromJson((e as Map).cast<String, dynamic>())).toList();
  }

  Future<Publication> getPublication(String id) async {
    _id(id);
    return Publication.fromJson(await _object('GET', _uri(['project-publications', id])));
  }

  Future<Publication> commitPublication(String id, List<LayerBinding> layers) async {
    _id(id);
    if (layers.isEmpty || layers.length > 200) throw ArgumentError('Invalid bindings');
    for (final l in layers) {
      _id(l.layerId);
    }
    return Publication.fromJson(await _object('POST', _uri(['project-publications', id, 'commit']),
        write: true, body: {'layers': layers.map((l) => l.toJson()).toList()}));
  }

  Future<Publication> abortPublication(String id) async {
    _id(id);
    return Publication.fromJson(await _object('POST', _uri(['project-publications', id, 'abort']), write: true));
  }

  /// Clones THIS client's project. Scoped (GIS-restricted) members are refused by the server.
  Future<CloneResult> cloneProject({
    required String operationId,
    required String name,
    required String slug,
    String? workspaceId,
    bool fork = false,
  }) async {
    _id(operationId);
    if (workspaceId != null) _id(workspaceId);
    return CloneResult.fromJson(await _object('POST', _uri([..._project, 'clone']), write: true, body: {
      'operation_id': operationId,
      if (fork) 'relation': 'fork',
      if (workspaceId != null) 'workspace_id': workspaceId,
      'name': name,
      'slug': slug,
    }));
  }

  /// Null for a project created natively on the server.
  Future<ProjectLineage?> lineage() async {
    final v = await _call('GET', _uri([..._project, 'lineage']));
    return v == null ? null : ProjectLineage.fromJson((v as Map).cast<String, dynamic>());
  }

  // ---- editing negotiation ----

  /// Read before editing: rebase profiles, limits and the optional feature flags.
  Future<EditingCapabilities> capabilities() async =>
      EditingCapabilities.fromJson(await _object('GET', _uri([..._project, 'editing', 'capabilities'])));

  // ---- 06B data branches and review ----

  Future<List<DataBranch>> listBranches({String? sourceId, bool includeArchived = false}) async {
    if (sourceId != null) _id(sourceId);
    final v = await _object('GET', _uri(_branches, {
      if (sourceId != null) 'source_id': sourceId,
      if (includeArchived) 'include_archived': 'true',
    }));
    return (v['items'] as List).map((e) => DataBranch.fromJson((e as Map).cast<String, dynamic>())).toList();
  }

  Future<DataBranch> getBranch(String id) async {
    _id(id);
    return DataBranch.fromJson(await _object('GET', _uri([..._branches, id])));
  }

  /// The create response parses with [DataBranch.fromJson] (it carries stored_crs).
  Future<Json> createBranch({
    required String sourceId,
    required String name,
    String? baseContentRevision,
    bool requireReview = false,
  }) {
    _id(sourceId);
    return _object('POST', _uri(_branches), write: true, body: {
      'source_id': sourceId,
      'name': name,
      if (baseContentRevision != null) 'base_content_revision': baseContentRevision,
      if (requireReview) 'require_review': true,
    });
  }

  /// [acknowledgeNativeCrs] is the CRS the draft geometry is in: required (and equal to the layer's
  /// native EPSG) for an extended native VN-2000 source, refused for any other.
  Future<Json> saveBranchDraft(String id, int expectedDraftRevision, List<Json> operations,
      {int? acknowledgeNativeCrs}) {
    _id(id);
    return _object('PUT', _uri([..._branches, id, 'draft']), write: true, body: {
      'expected_draft_revision': expectedDraftRevision,
      'operations': operations,
      if (acknowledgeNativeCrs != null) 'acknowledge_native_crs': acknowledgeNativeCrs,
    });
  }

  Future<Json> compareBranch(String id) {
    _id(id);
    return _object('GET', _uri([..._branches, id, 'compare']));
  }

  Future<Json> rebaseBranch(String id, int expectedDraftRevision, String expectedCurrentContentRevision,
      {int? acknowledgeNativeCrs}) {
    _id(id);
    return _object('POST', _uri([..._branches, id, 'rebase']), write: true, body: {
      'expected_draft_revision': expectedDraftRevision,
      'expected_current_content_revision': expectedCurrentContentRevision,
      if (acknowledgeNativeCrs != null) 'acknowledge_native_crs': acknowledgeNativeCrs,
    });
  }

  Future<Json> requestBranchReview(String id, int expectedDraftRevision, String reviewerUserId) {
    _id(id);
    _id(reviewerUserId);
    return _object('POST', _uri([..._branches, id, 'review']),
        write: true, body: {'expected_draft_revision': expectedDraftRevision, 'reviewer_user_id': reviewerUserId});
  }

  Future<Json> decideBranchReview(String id, {required bool approve, String? note}) {
    _id(id);
    return _object('POST', _uri([..._branches, id, 'review', 'decide']), write: true, body: {
      'decision': approve ? 'approved' : 'changes_requested',
      if (note != null) 'note': note,
    });
  }

  /// [rebasePolicy] is honoured only by builds that negotiate it; null keeps the strict contract.
  Future<Json> mergeBranch(String id, int expectedDraftRevision,
      {String? summary, String? rebasePolicy, int? acknowledgeNativeCrs}) {
    _id(id);
    if (rebasePolicy != null && !['independent-attributes-v1', 'independent-features-v1'].contains(rebasePolicy)) {
      throw ArgumentError('Invalid rebase policy');
    }
    return _object('POST', _uri([..._branches, id, 'merge']), write: true, body: {
      'expected_draft_revision': expectedDraftRevision,
      if (summary != null) 'summary': summary,
      if (rebasePolicy != null) 'rebase_policy': rebasePolicy,
      if (acknowledgeNativeCrs != null) 'acknowledge_native_crs': acknowledgeNativeCrs,
    });
  }

  Future<void> _action(String id, String action, [Json? body]) async {
    _id(id);
    await _call('POST', _uri([..._branches, id, action]), write: true, body: body);
  }

  Future<void> closeBranch(String id) => _action(id, 'close');
  Future<void> rejectBranch(String id, {String? note}) => _action(id, 'reject', note == null ? null : {'note': note});
  Future<void> archiveBranch(String id) => _action(id, 'archive');

  Future<Json> reopenBranch(String id) {
    _id(id);
    return _object('POST', _uri([..._branches, id, 'reopen']), write: true);
  }

  Future<Json> transferBranch(String id, String ownerId) {
    _id(id);
    _id(ownerId);
    return _object('POST', _uri([..._branches, id, 'transfer']), write: true, body: {'owner_id': ownerId});
  }

  // ---- 06A feature versions (read-only; a POST only because the ID list is a body) ----

  Future<FeatureVersions> featureVersions(String sourceId, List<String> featureIds) async {
    _id(sourceId);
    if (featureIds.isEmpty || featureIds.length > 500) throw ArgumentError('Invalid feature IDs');
    return FeatureVersions.fromJson(await _object(
        'POST', _uri([..._project, 'sources', sourceId, 'feature-versions']),
        write: true, body: {'feature_ids': featureIds}));
  }

  // ---- feature-set lease: all-or-nothing, 45 s, up to 100 features (409 FEATURE_LOCKED acquires none) ----

  static void _leaseArguments(String sourceId, List<String> featureIds, String token) {
    _id(sourceId);
    _id(token);
    if (featureIds.isEmpty ||
        featureIds.length > 100 ||
        featureIds.toSet().length != featureIds.length ||
        featureIds.any((f) => f.isEmpty || f.length > 128)) {
      throw ArgumentError('Invalid feature IDs');
    }
  }

  /// [token] is a caller-generated UUID that identifies this lease holder; reuse it to release.
  Future<List<FeatureLease>> acquireFeatureSetLease(String sourceId, List<String> featureIds, String token) async {
    _leaseArguments(sourceId, featureIds, token);
    final v = await _object('POST', _uri([..._project, 'collaboration', 'edit-locks', 'batch']),
        write: true, body: {'source_id': sourceId, 'feature_ids': featureIds, 'token': token});
    final items = v['items'];
    if (items is! List) throw const ProtocolError(502, 'INVALID_RESPONSE');
    return items.map((e) => FeatureLease.fromJson((e as Map).cast<String, dynamic>())).toList();
  }

  /// Returns the number of leases released.
  Future<int> releaseFeatureSetLease(String sourceId, List<String> featureIds, String token) async {
    _leaseArguments(sourceId, featureIds, token);
    final v = await _object('POST', _uri([..._project, 'collaboration', 'edit-locks', 'batch', 'release']),
        write: true, body: {'source_id': sourceId, 'feature_ids': featureIds, 'token': token});
    final count = v['count'];
    if (v['released'] != true || count is! num) throw const ProtocolError(502, 'INVALID_RESPONSE');
    return count.toInt();
  }

  // ---- 07 regions (assignment never grants access; only an explicit grant does) ----

  Future<List<Json>> listRegions() async {
    final v = await _object('GET', _uri(_regions));
    return (v['items'] as List).map((e) => (e as Map).cast<String, dynamic>()).toList();
  }

  /// The caller's own assignments only (no boundary, grants or other assignees).
  Future<List<Json>> myRegions() async {
    final v = await _object('GET', _uri([..._regions, 'mine']));
    return (v['items'] as List).map((e) => (e as Map).cast<String, dynamic>()).toList();
  }

  /// Current state first, then the snapshot taken before each update, newest first.
  Future<List<Json>> regionHistory(String id) async {
    _id(id);
    final v = await _object('GET', _uri([..._regions, id, 'history']));
    return (v['items'] as List).map((e) => (e as Map).cast<String, dynamic>()).toList();
  }

  Future<Json> createRegion(Json body) => _object('POST', _uri(_regions), write: true, body: body);

  Future<Json> updateRegion(String id, Json body) {
    _id(id);
    return _object('PATCH', _uri([..._regions, id]), write: true, body: body);
  }

  Future<Json> assignRegion(String id, Json body) {
    _id(id);
    return _object('POST', _uri([..._regions, id, 'assignments']), write: true, body: body);
  }

  Future<void> unassignRegion(String id, String assignmentId) async {
    _id(id);
    _id(assignmentId);
    await _call('DELETE', _uri([..._regions, id, 'assignments', assignmentId]), write: true);
  }

  Future<Json> grantRegion(String id, Json body) {
    _id(id);
    return _object('POST', _uri([..._regions, id, 'grants']), write: true, body: body);
  }
}
