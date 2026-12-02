#!/usr/bin/env node
// Native (Rust) development and E2E runtime launcher. SPEC 085 §02/§10. UNVERIFIED: written without running it.
// Only the Rust API binary and the Rust `ovg-migrate` runner are executed.
//
//   node tools/native-dev-runtime.mjs migrate [--environment test|development]
//   node tools/native-dev-runtime.mjs reset   [--environment test|development]
//   node tools/native-dev-runtime.mjs api [--environment E] [--port N] [--migrate] [--seed-e2e] [--uninitialized]
//
// Database URLs come from the environment (a SQLAlchemy `+psycopg` suffix is accepted). The owner URL is
// OPENVIETGIS_MIGRATION_DATABASE_URL (else OPENVIETGIS_DATABASE_URL); the runtime URL is
// OPENVIETGIS_RUNTIME_DATABASE_URL (else OPENVIETGIS_DATABASE_URL). Only loopback development/test databases
// are touched; anything else is refused before a connection is made. A database is accepted only on its dev
// compose port (openvietgis 54329, openvietgis_test 54330), and `reset` (a downgrade) additionally needs
// OVG_ALLOW_DESTRUCTIVE_RESET=<database>@<port> naming exactly that target. Children run with an allow-listed
// environment (no inherited PG* variables) and receive only the validated owner URL.
// The identity provider is Rauthy, configured through OPENVIETGIS_OIDC_PROVIDERS (infra/dev/RAUTHY.md).
// Binaries: target/debug/ovg-migrate and target/debug/openvietgis-api-rust are used when present (CI downloads
// the latter); override with OVG_MIGRATE_BIN / OPENVIETGIS_RUST_TEST_BINARY, else `cargo run --locked`.
import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const TEST_DATABASE = "postgresql://openvietgis:openvietgis@localhost:54330/openvietgis_test";
const RUNTIME_ROLE = "openvietgis_runtime";
const RUNTIME_PASSWORD = "openvietgis-runtime-dev";
// Database name -> the one port the dev compose publishes it on (infra/dev/compose.yaml: postgres 54329,
// postgres-test 54330). `openvietgis` is also the production default name, so the port is what makes a
// target "the dev compose cluster": an SSH tunnel to a real server on another port is refused.
const DATABASE_PORTS = new Map([
  ["openvietgis", "54329"],
  ["openvietgis_dev", "54329"],
  ["openvietgis_test", "54330"],
]);
const LOCAL_HOSTS = new Set(["localhost", "127.0.0.1"]);
// Child processes get only these variables: no inherited PG* (PGHOST, PGHOSTADDR, PGPORT, PGSERVICE,
// PGSERVICEFILE, PGPASSFILE, PGSSLMODE, ...) and no unrelated database URLs.
const ENV_KEYS = new Set([
  "PATH", "Path", "PATHEXT", "SystemRoot", "SYSTEMROOT", "windir", "COMSPEC", "HOME", "USERPROFILE", "HOMEDRIVE",
  "HOMEPATH", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "TMPDIR", "LANG", "TERM", "SSL_CERT_FILE", "SSL_CERT_DIR",
]);
const ENV_PREFIXES = ["OPENVIETGIS_", "OVG_", "CARGO_", "RUSTUP_", "RUST_", "DOCKER_", "COMPOSE_", "LC_"];
const DATABASE_URL_KEYS = [
  "OPENVIETGIS_DATABASE_URL", "OPENVIETGIS_RUNTIME_DATABASE_URL", "OPENVIETGIS_MIGRATION_DATABASE_URL",
  "OPENVIETGIS_TEST_DATABASE_URL",
];

class Refusal extends Error {}

function fail(message) {
  throw new Refusal(message);
}

function parseArgs(argv) {
  const out = { command: argv[0], environment: process.env.OPENVIETGIS_ENVIRONMENT ?? "development", port: 8000 };
  for (let i = 1; i < argv.length; i += 1) {
    const flag = argv[i];
    if (flag === "--migrate") out.migrate = true;
    else if (flag === "--seed-e2e") out.seed = true;
    else if (flag === "--uninitialized") out.uninitialized = true;
    else if (flag === "--environment") out.environment = argv[++i];
    else if (flag === "--port") out.port = Number(argv[++i]);
    else fail(`unknown option ${flag}`);
  }
  if (!["development", "test"].includes(out.environment)) fail("refusing outside development/test environment");
  if (!Number.isInteger(out.port) || out.port < 1024 || out.port > 65535) fail("--port must be an unprivileged port");
  if (out.uninitialized && !out.seed) fail("--uninitialized needs --seed-e2e");
  return out;
}

/** Normalise and vet one database URL. */
export function safeTarget(raw, label) {
  if (!raw) fail(`${label} is not configured`);
  let url;
  try {
    url = new URL(raw.replace(/^postgresql\+psycopg:/, "postgresql:"));
  } catch {
    return fail(`${label} is not a valid URL`);
  }
  if (url.protocol !== "postgresql:" || url.search) fail(`refusing unsupported driver or query parameters in ${label}`);
  if (!LOCAL_HOSTS.has(url.hostname)) fail(`refusing non-local database host in ${label}`);
  const database = url.pathname.slice(1);
  if (!DATABASE_PORTS.has(database)) fail(`refusing unexpected database name in ${label}`);
  if (url.port !== DATABASE_PORTS.get(database)) {
    fail(`refusing ${label}: ${database} is only accepted on the dev compose port ${DATABASE_PORTS.get(database)}`);
  }
  if (["PGHOSTADDR", "PGSERVICE", "PGSERVICEFILE"].some((key) => process.env[key])) {
    fail("refusing libpq destination overrides");
  }
  return url;
}

/** Downgrading drops data: the caller must name the exact target, `<database>@<port>`, in the environment. */
export function assertDestructive(owner, env = process.env) {
  const target = `${owner.pathname.slice(1)}@${owner.port}`;
  if (env.OVG_ALLOW_DESTRUCTIVE_RESET !== target) {
    fail(`refusing to downgrade ${target}: set OVG_ALLOW_DESTRUCTIVE_RESET=${target} to confirm`);
  }
}

/** Child environment built from an allow-list; the validated values are set explicitly by the caller. */
export function childEnv(extra = {}, source = process.env) {
  const env = {};
  for (const [key, value] of Object.entries(source)) {
    if (value !== undefined && (ENV_KEYS.has(key) || ENV_PREFIXES.some((prefix) => key.startsWith(prefix)))) env[key] = value;
  }
  for (const key of DATABASE_URL_KEYS) delete env[key];
  return { ...env, ...extra };
}

/** The owner URL is only needed to migrate or seed; the runtime URL only to serve. */
export function targets(args, { owner: needOwner = true, runtime: needRuntime = true } = {}) {
  const test = args.environment === "test";
  const owner = needOwner || test
    ? safeTarget(
        process.env.OPENVIETGIS_MIGRATION_DATABASE_URL ??
          (test ? (process.env.OPENVIETGIS_TEST_DATABASE_URL ?? TEST_DATABASE) : process.env.OPENVIETGIS_DATABASE_URL),
        "migration database URL",
      )
    : undefined;
  let runtime;
  if (needRuntime) {
    if (test) {
      runtime = new URL(owner.href);
      runtime.username = RUNTIME_ROLE;
      runtime.password = RUNTIME_PASSWORD;
    } else {
      runtime = safeTarget(process.env.OPENVIETGIS_RUNTIME_DATABASE_URL ?? process.env.OPENVIETGIS_DATABASE_URL, "runtime database URL");
    }
  }
  if (owner) {
    if (test && owner.pathname !== "/openvietgis_test") fail("refusing tests outside the dedicated openvietgis_test database");
    if (!owner.username) fail("refusing a migration URL without a role");
  }
  if (owner && runtime) {
    const place = (url) => [url.hostname, url.port || "5432", url.pathname].join();
    if (place(owner) !== place(runtime)) fail("refusing different migration and runtime database targets");
    if (needOwner && owner.username === runtime.username) fail("refusing a migration role equal to the runtime role");
  }
  return { owner, runtime };
}

/** A binary already built by CI or the developer (target/debug) is used as is; otherwise cargo builds and runs it. */
function nativeCommand(pkg, bin, extra, override, sourceDirs = []) {
  const exe = process.platform === "win32" ? `${bin}.exe` : bin;
  const prebuilt = override ? resolve(root, override) : join(root, "target", "debug", exe);
  if (existsSync(prebuilt)) {
    const newer = override ? null : newerSource(prebuilt, [...sourceDirs.map((dir) => join(root, dir)), join(root, "Cargo.lock")]);
    if (newer) {
      const message = `${prebuilt} is older than ${newer}; rebuild it (cargo build -p ${pkg} --bin ${bin})`;
      if (process.env.OVG_REFUSE_STALE_BINARY === "1") fail(message);
      console.warn(`native-dev-runtime: warning: ${message}`);
    }
    return [prebuilt, extra];
  }
  if (override) fail(`${override} does not exist`);
  return ["cargo", ["run", "--locked", "-q", "-p", pkg, "--bin", bin, "--", ...extra]];
}

/** Path of a source file (.rs, .toml, .sql, .lock) under the given files/directories newer than `binary`, else null. */
export function newerSource(binary, dirs) {
  const built = statSync(binary).mtimeMs;
  const stack = [...dirs];
  while (stack.length > 0) {
    const path = stack.pop();
    if (!existsSync(path)) continue;
    const stat = statSync(path);
    if (stat.isDirectory()) {
      for (const entry of readdirSync(path)) {
        if (entry !== "target" && entry !== "node_modules" && entry !== ".git") stack.push(join(path, entry));
      }
    } else if (/\.(rs|toml|sql|lock)$/.test(path) && stat.mtimeMs > built) {
      return path;
    }
  }
  return null;
}

function run(command, argv, env, input) {
  const result = spawnSync(command, argv, { cwd: root, env, stdio: input ? ["pipe", "inherit", "inherit"] : "inherit", input });
  if (result.error) fail(`cannot start ${command}: ${result.error.message}`);
  if (result.status !== 0) fail(`${command} exited with ${result.status}`);
}

/** Core history first, then every official module with pinned SQL revisions. */
function migrationPlan(target) {
  const plan = [[...target, "--dir", "apps/api/migrations/sql", "--version-table", "alembic_version"]];
  const modules = join(root, "modules");
  for (const name of readdirSync(modules, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name).sort()) {
    const manifest = join(modules, name, "manifest.json");
    const sql = join(modules, name, "migrations", "sql");
    if (!existsSync(manifest) || !existsSync(join(sql, "revisions.lock.json"))) continue;
    if (JSON.parse(readFileSync(manifest, "utf8")).extension_key !== name) fail(`module ${name} does not match its manifest extension_key`);
    // The module command owns the public ledger and its Core prerequisite.
    plan.push(["modules", ...target, "--only", name]);
  }
  return plan;
}

function migrate(owner, direction, environment) {
  if (direction === "down") assertDestructive(owner);
  // The only database ovg-migrate can reach is the validated owner URL.
  const env = childEnv({ OPENVIETGIS_MIGRATION_DATABASE_URL: owner.href, OPENVIETGIS_ENVIRONMENT: environment });
  const target = direction === "down" ? ["downgrade", "--target", "base"] : ["upgrade", "--target", "head"];
  const plan = migrationPlan(target);
  const ordered = direction === "down" ? [...plan].reverse() : plan;
  for (const args of ordered) {
    const [cmd, argv] = nativeCommand("ovg-storage", "ovg-migrate", [...args, "--apply"], process.env.OVG_MIGRATE_BIN, ["crates"]);
    run(cmd, argv, env);
  }
}

// Installation marker for the isolated E2E identity fixture.
const SEED_SQL = `UPDATE platform.installation_state
SET initialized_at = CASE WHEN :uninitialized THEN NULL ELSE COALESCE(initialized_at, now()) END,
    initial_organization_id = CASE WHEN :uninitialized THEN NULL ELSE initial_organization_id END,
    initialized_by_user_id = CASE WHEN :uninitialized THEN NULL ELSE initialized_by_user_id END,
    updated_at = now()
WHERE singleton_key = 'installation';
`;

export function seed(owner, uninitialized) {
  // Only the compose test cluster is reachable this way: fixed port, database and container superuser.
  if (owner.port !== "54330" || owner.pathname !== "/openvietgis_test" || owner.username !== "openvietgis") {
    fail("refusing identity E2E seed outside the dedicated compose test database");
  }
  run(
    "docker",
    ["compose", "-f", "infra/dev/compose.yaml", "exec", "-T", "postgres-test", "psql", "-X", "-v", "ON_ERROR_STOP=1",
      "-v", `uninitialized=${uninitialized ? "true" : "false"}`, "-U", "openvietgis", "-d", "openvietgis_test"],
    childEnv(),
    SEED_SQL,
  );
  console.log(`E2E installation marker ${uninitialized ? "uninitialized" : "initialized"} (dedicated test database only).`);
}

function serve(args, runtime) {
  const test = args.environment === "test";
  const artifacts = test ? mkdtempSync(join(tmpdir(), "ovg-native-e2e-")) : resolve(root, "dist", "dev-artifacts");
  mkdirSync(artifacts, { recursive: true });
  const env = {
    ...(test
      ? {
          OPENVIETGIS_APPLICATION_SESSION_SECRET: "openvietgis-test-session-secret",
          OPENVIETGIS_CSRF_SECRET: "openvietgis-test-csrf-secret",
          OPENVIETGIS_BOOTSTRAP_SECRET: "openvietgis-test-bootstrap-secret",
        }
      : {}),
    ...childEnv(),
    OPENVIETGIS_ENVIRONMENT: args.environment,
    OPENVIETGIS_BIND_ADDR: process.env.OPENVIETGIS_BIND_ADDR ?? `127.0.0.1:${args.port}`,
    OPENVIETGIS_DATABASE_URL: runtime.href,
    OPENVIETGIS_ARTIFACT_STORE_DIR: process.env.OPENVIETGIS_ARTIFACT_STORE_DIR ?? artifacts,
  };
  const [cmd, argv] = nativeCommand("openvietgis-api-rust", "openvietgis-api-rust", [], process.env.OPENVIETGIS_RUST_TEST_BINARY, ["apps/api-rust", "crates"]);
  const child = spawn(cmd, argv, { cwd: root, env, stdio: "inherit" });
  for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => child.kill(signal));
  child.on("error", (error) => {
    console.error(`native-dev-runtime: cannot start the Rust API: ${error.message}`);
    process.exit(1);
  });
  child.on("exit", (code, signal) => process.exit(code ?? (signal ? 1 : 0)));
}

export function main(argv) {
  const args = parseArgs(argv);
  const writes = args.command !== "api" || args.migrate || args.seed;
  const { owner, runtime } = targets(args, { owner: writes, runtime: args.command === "api" });
  if (args.command === "migrate") migrate(owner, "up", args.environment);
  else if (args.command === "reset") {
    assertDestructive(owner);
    migrate(owner, "down", args.environment);
    migrate(owner, "up", args.environment);
    console.log("Development foundation data reset and migrations reapplied.");
  } else if (args.command === "api") {
    if (args.migrate) migrate(owner, "up", args.environment);
    if (args.seed) {
      if (args.environment !== "test") fail("refusing identity E2E seed outside test environment");
      seed(owner, Boolean(args.uninitialized));
    }
    serve(args, runtime);
  } else fail("usage: native-dev-runtime.mjs migrate|reset|api [options]");
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    await main(process.argv.slice(2));
  } catch (error) {
    if (!(error instanceof Refusal)) throw error;
    console.error(`native-dev-runtime: ${error.message}`);
    process.exit(1);
  }
}
