// UNVERIFIED against a database: `node --test tools/native-dev-runtime.test.mjs` (no process or network is started).
import assert from "node:assert/strict";
import { mkdtempSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { assertDestructive, childEnv, loopbackUrl, main, newerSource, safeTarget, seed, targets } from "./native-dev-runtime.mjs";

const test_url = "postgresql+psycopg://openvietgis:openvietgis@localhost:54330/openvietgis_test";
const dev_url = "postgresql://openvietgis:openvietgis@localhost:54329/openvietgis";

function withEnv(values, body) {
  const saved = {};
  for (const [key, value] of Object.entries(values)) {
    saved[key] = process.env[key];
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  try {
    return body();
  } finally {
    for (const [key, value] of Object.entries(saved)) {
      if (value === undefined) delete process.env[key];
      else process.env[key] = value;
    }
  }
}

test("refuses non-local hosts, unexpected databases and query parameters", () => {
  assert.throws(() => safeTarget("postgresql://u:p@db.example.com:54329/openvietgis", "x"), /non-local/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost:54329/production", "x"), /database name/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost:54329/openvietgis?sslmode=disable", "x"), /query/);
  assert.equal(safeTarget(test_url, "x").protocol, "postgresql:");
});

test("a database is accepted only on its dev compose port", () => {
  assert.throws(() => safeTarget("postgresql://u:p@localhost/openvietgis", "x"), /dev compose port 54329/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost:5432/openvietgis", "x"), /dev compose port/);
  assert.throws(() => safeTarget("postgresql://u:p@localhost:54329/openvietgis_test", "x"), /dev compose port 54330/);
  assert.equal(safeTarget(dev_url, "x").port, "54329");
});

test("reset through an SSH tunnel to localhost:5433 is refused even with a confirmation", () => {
  const tunnel = "postgresql://openvietgis:secret@localhost:5433/openvietgis";
  withEnv(
    { OPENVIETGIS_ENVIRONMENT: "development", OPENVIETGIS_MIGRATION_DATABASE_URL: tunnel, OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis@5433" },
    () => assert.throws(() => main(["reset"]), /dev compose port 54329/),
  );
});

test("reset needs a confirmation that exactly equals database@port", () => {
  const owner = safeTarget(dev_url, "x");
  assert.throws(() => assertDestructive(owner, {}), /OVG_ALLOW_DESTRUCTIVE_RESET=openvietgis@54329/);
  assert.throws(() => assertDestructive(owner, { OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis@54330" }), /refusing to downgrade/);
  assert.throws(() => assertDestructive(owner, { OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis" }), /refusing to downgrade/);
  assert.throws(() => assertDestructive(owner, { OVG_ALLOW_DESTRUCTIVE_RESET: "1" }), /refusing to downgrade/);
  // main() refuses before any process is spawned when the confirmation is wrong.
  withEnv(
    { OPENVIETGIS_ENVIRONMENT: "development", OPENVIETGIS_MIGRATION_DATABASE_URL: dev_url, OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis@5433" },
    () => assert.throws(() => main(["reset"]), /refusing to downgrade openvietgis@54329/),
  );
});

test("a matching confirmation on the dev port is accepted", () => {
  const owner = safeTarget(dev_url, "x");
  assert.doesNotThrow(() => assertDestructive(owner, { OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis@54329" }));
  assert.doesNotThrow(() => assertDestructive(safeTarget(test_url, "x"), { OVG_ALLOW_DESTRUCTIVE_RESET: "openvietgis_test@54330" }));
});

test("test environment derives a distinct restricted runtime role on the same database", () => {
  withEnv({ OPENVIETGIS_MIGRATION_DATABASE_URL: test_url }, () => {
    const { owner, runtime } = targets({ environment: "test" });
    assert.equal(owner.username, "openvietgis");
    assert.equal(runtime.username, "openvietgis_runtime");
    assert.equal(runtime.pathname, owner.pathname);
  });
  withEnv({ OPENVIETGIS_MIGRATION_DATABASE_URL: dev_url }, () => {
    assert.throws(() => targets({ environment: "test" }), /openvietgis_test/);
  });
});

test("the E2E seed never reaches a database other than the compose test cluster", () => {
  const other = (url) => safeTarget(url, "x");
  assert.throws(() => seed(other(dev_url), false), /dedicated compose test database/);
  assert.throws(() => seed(other("postgresql://other:x@localhost:54330/openvietgis_test"), true), /dedicated compose test database/);
});

test("keycloak URLs must be loopback with an explicit port, no userinfo and no wildcard", () => {
  assert.equal(loopbackUrl("http://127.0.0.1:5178", "x"), "http://127.0.0.1:5178");
  assert.equal(loopbackUrl("http://[::1]:8019/api/v1/auth/callback/keycloak", "x"), "http://[::1]:8019/api/v1/auth/callback/keycloak");
  assert.throws(() => loopbackUrl("http://admin:pw@127.0.0.1:8019/cb", "redirect"), /userinfo/);
  assert.throws(() => loopbackUrl("http://:pw@localhost:8019/cb", "redirect"), /userinfo/);
  assert.throws(() => loopbackUrl("http://127.0.0.1:8019/*", "redirect"), /wildcard/);
  assert.throws(() => loopbackUrl("http://127.0.0.1:8019/%2A", "redirect"), /wildcard/);
  assert.throws(() => loopbackUrl("http://127.0.0.1/cb", "redirect"), /explicit port/);
  assert.throws(() => loopbackUrl("http://evil.example.com:8019/cb", "redirect"), /loopback/);
  assert.throws(() => loopbackUrl("http://127.0.0.1.evil.com:8019/cb", "redirect"), /loopback/);
  assert.throws(() => loopbackUrl("https://127.0.0.1:8019/cb", "redirect"), /http loopback/);
  assert.throws(() => loopbackUrl("not a url", "redirect"), /not a valid URL/);
});

test("child environments are allow-listed: inherited PG* and foreign database URLs are stripped", () => {
  const source = {
    PATH: "/bin", HOME: "/h", PGHOST: "prod.example.com", PGHOSTADDR: "10.0.0.5", PGPORT: "5432", PGSERVICE: "prod",
    PGSERVICEFILE: "/x", PGPASSFILE: "/y", PGSSLMODE: "disable", PGDATABASE: "prod", DATABASE_URL: "postgresql://prod/db",
    OPENVIETGIS_DATABASE_URL: "postgresql://prod/db", OPENVIETGIS_MIGRATION_DATABASE_URL: "postgresql://prod/db",
    OPENVIETGIS_WEB_BASE_URL: "http://127.0.0.1:5178", SECRET_TOKEN: "x",
  };
  const env = childEnv({ OPENVIETGIS_MIGRATION_DATABASE_URL: dev_url, OPENVIETGIS_ENVIRONMENT: "development" }, source);
  assert.deepEqual(Object.keys(env).filter((key) => key.startsWith("PG")), []);
  assert.equal(env.DATABASE_URL, undefined);
  assert.equal(env.SECRET_TOKEN, undefined);
  assert.equal(env.OPENVIETGIS_DATABASE_URL, undefined);
  assert.equal(env.OPENVIETGIS_MIGRATION_DATABASE_URL, dev_url);
  assert.equal(env.OPENVIETGIS_ENVIRONMENT, "development");
  assert.equal(env.OPENVIETGIS_WEB_BASE_URL, "http://127.0.0.1:5178");
  assert.equal(env.PATH, "/bin");
});

test("a prebuilt binary older than its sources is reported", () => {
  const dir = mkdtempSync(join(tmpdir(), "ovg-stale-"));
  const binary = join(dir, "bin");
  const source = join(dir, "lib.rs");
  writeFileSync(binary, "x");
  writeFileSync(source, "x");
  utimesSync(binary, 1000, 1000);
  utimesSync(source, 2000, 2000);
  assert.equal(newerSource(binary, [dir]), source);
  utimesSync(binary, 3000, 3000);
  assert.equal(newerSource(binary, [dir]), null);
});
