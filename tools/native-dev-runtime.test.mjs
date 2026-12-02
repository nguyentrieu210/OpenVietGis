// UNVERIFIED: not run. `node --test tools/native-dev-runtime.test.mjs`
import assert from "node:assert/strict";
import test from "node:test";
import { safeTarget, seed, targets } from "./native-dev-runtime.mjs";

const test_url = "postgresql+psycopg://openvietgis:openvietgis@localhost:54330/openvietgis_test";

test("refuses non-local hosts, unexpected databases and query parameters", () => {
  assert.throws(() => safeTarget("postgresql://u:p@db.example.com/openvietgis", "x"), /non-local/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost/production", "x"), /database name/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost/openvietgis?sslmode=disable", "x"), /query/);
  assert.equal(safeTarget(test_url, "x").protocol, "postgresql:");
});

test("test environment derives a distinct restricted runtime role on the same database", () => {
  process.env.OPENVIETGIS_MIGRATION_DATABASE_URL = test_url;
  const { owner, runtime } = targets({ environment: "test" });
  assert.equal(owner.username, "openvietgis");
  assert.equal(runtime.username, "openvietgis_runtime");
  assert.equal(runtime.pathname, owner.pathname);
  process.env.OPENVIETGIS_MIGRATION_DATABASE_URL = "postgresql://openvietgis:x@localhost:54329/openvietgis";
  assert.throws(() => targets({ environment: "test" }), /openvietgis_test/);
  delete process.env.OPENVIETGIS_MIGRATION_DATABASE_URL;
});

test("the E2E seed never reaches a database other than the compose test cluster", () => {
  const other = (url) => safeTarget(url, "x");
  assert.throws(() => seed(other("postgresql://openvietgis:x@localhost:54329/openvietgis"), false), /dedicated compose test database/);
  assert.throws(() => seed(other("postgresql://other:x@localhost:54330/openvietgis_test"), true), /dedicated compose test database/);
});
