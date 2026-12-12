import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { execFileSync } from "node:child_process";

const read = file => readFileSync(new URL("../" + file, import.meta.url), "utf8");

test("only API and MCP applications are shipped", () => {
  const apps = readdirSync(new URL("../apps/", import.meta.url), { withFileTypes: true })
    .filter(entry => entry.isDirectory()).map(entry => entry.name).sort();
  assert.deepEqual(apps, ["api", "api-rust", "mcp", "mcp-rust"]);
  for (const path of ["packages/spatial-workspace", "packages/design-tokens", "packages/ui-react",
    "packages/ui-flutter", "packages/flutter-plugin-sdk/renderer", "modules/house_numbering/frontend",
    "modules/house_numbering/mobile", "apps/mcp/plugin", "infra/cad-relay/relay.html"]) {
    assert.equal(existsSync(new URL("../" + path, import.meta.url)), false, path);
  }
});

test("applications and modules contain no bundled client views", () => {
  const options = { cwd: new URL("../", import.meta.url), encoding: "utf8" };
  const paths = execFileSync("git", ["ls-files", "-z", "--", "apps", "modules", "packages"], options)
    .split("\0").filter(Boolean);
  assert.deepEqual(paths.filter(path => /\.(tsx|jsx|css|html|vue|svelte)$/.test(path)), []);
  for (const file of paths.filter(path => path.endsWith(".dart"))) {
    assert.doesNotMatch(read(file), /package:flutter\//, file);
  }
});

test("the API ingress preserves private metrics and never falls back to a client", () => {
  const nginx = read("infra/prod/nginx.conf");
  assert.match(nginx, /location = \/api\/v1\/ops\/metrics\s*{\s*return 404;/);
  assert.match(nginx, /location \^~ \/api\/\s*{\s*proxy_pass http:\/\/api:8000\/api\/;/);
  assert.match(nginx, /location \/\s*{\s*return 404;/);
  assert.doesNotMatch(nginx, /try_files|index\.html|\/assets\/|\/usr\/share\/nginx\/html/);
  assert.match(nginx, /proxy_set_header X-Forwarded-Proto \$ovg_forwarded_proto;/);
  assert.match(nginx, /proxy_set_header X-Forwarded-For \$ovg_forwarded_for;/);
  assert.match(nginx, /access_log \/var\/log\/nginx\/access.log ovg_redacted;/);
});

test("both image and deployment readiness go through the API", () => {
  const image = read("infra/prod/Dockerfile.web");
  assert.doesNotMatch(image, /node:|pnpm|frontend|\/dist/);
  for (const source of [image, read("infra/release/docker-compose.rust.yml")]) {
    assert.ok(source.includes("http://127.0.0.1/api/v1/ops/health/ready"));
    assert.doesNotMatch(source, /index\.html/);
  }
});
