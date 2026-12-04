import assert from "node:assert/strict";
import test from "node:test";
import {photoProviders} from "./PhotoCapabilities.ts";

test("reject an unknown IPC protocol or a response from a non-native window", () => {
  assert.throws(() => photoProviders({protocol_version: 2, native_window: true}));
  assert.throws(() => photoProviders({protocol_version: 1, native_window: false}));
});

test("provider readiness requires an explicit boolean and no native refusal", () => {
  const caps = photoProviders({protocol_version: 1, native_window: true, photo_sparse: true,
    photo_sparse_reason: "sandbox unavailable", photo_sparse_import: true, photo_dense: "true"});
  assert.deepEqual(caps.sparse, {available: false, reason: "sandbox unavailable"});
  assert.equal(caps.dense.available, false);
  assert.equal(caps.importSparse, true);
  assert.equal(photoProviders({protocol_version: 1, native_window: true,
    photo_sparse: true, photo_sparse_reason: null}).sparse.available, true);
});
