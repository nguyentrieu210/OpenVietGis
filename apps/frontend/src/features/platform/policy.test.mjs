import assert from "node:assert/strict";
import test from "node:test";
import {moduleReady, projectRights, verifiedMcp} from "./policy.ts";

test("protected panels require an explicit unrestricted read", () => {
  for (const restricted of [true, undefined, null]) {
    assert.equal(projectRights(["project.read", "project.manage"], restricted), null);
  }
  assert.equal(projectRights(["project.edit"], false), null);
  assert.equal(projectRights(["project.read"], false).has("project.edit"), false);
});

test("only the project's active matching module version can open its tools", () => {
  const pin = {extension_key:"house_numbering", status:"active", manifest_version:"2.0.0", runtime_compatible:true};
  const ready = value => moduleReady(value, "house_numbering", "2.0.0");
  assert.ok(ready(pin));
  for (const change of [{status:"disabled"}, {manifest_version:"1"}, {extension_key:"land_asset"}, {runtime_compatible:false}]) {
    assert.equal(ready({...pin, ...change}), false);
  }
});

test("MCP discovery cannot substitute a different origin or issuer", () => {
  const origin = "https://dev.openvietgis.cloud";
  const metadata = {resource:origin+"/mcp", authorization_servers:[origin+"/auth/v1/"]};
  assert.ok(verifiedMcp(metadata, origin));
  assert.equal(verifiedMcp({...metadata, resource:"https://openvietgis.cloud/mcp"}, origin), false);
  assert.equal(verifiedMcp({...metadata, authorization_servers:["https://foreign.example/auth/v1/"]}, origin), false);
});
