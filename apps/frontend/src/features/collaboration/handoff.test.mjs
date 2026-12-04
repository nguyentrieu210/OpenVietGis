import assert from "node:assert/strict";
import test from "node:test";
import {handoffRoute, handoffReturn, isInvitationFragment, readWorkspace} from "../../workspace-route.ts";

const org = "ea55abc0-2222-4555-8888-000000000001";
const project = "ea55abc0-2222-4555-8888-000000000002";
const challenge = "a".repeat(43);
const native = "/desktop/authorize?client_id=openvietgis-desktop&code_challenge_method=S256&device_id="+org+"&code_challenge="+challenge+"&state="+challenge;

test("only exact canonical entry paths can resume after login", () => {
  for (const url of ["/app?qgis_connect=1", "/app?invitation=1", native, "/offline-field/"+org+"/"+project]) {
    assert.equal(handoffReturn(url), url);
  }
  for (const url of ["//other/app?qgis_connect=1","https://other/workbench","/app?qgis_connect=1&next=//other",
    native+"&client_id=other", "/desktop/callback#code=hidden", "/offline-field/"+org+"/bad", "/app?qgis_connect=1#secret=x",
    "/workbench?next=//other", native.replace("openvietgis-desktop","openvietgis-mobile")]) {
    assert.equal(handoffReturn(url), null, url);
  }
  assert.equal(readWorkspace("/workbench").org, "");
  assert.equal(handoffRoute("/workbench?qgis_connect=1"), null);
  assert.equal(handoffRoute("/app?qgis_connect=1&next=bad").kind, "invalid");
  assert.equal(handoffRoute("/desktop/callback").kind, "callback");
});

test("mail handoffs consume only invitation fragments on recognized entry paths", () => {
  const hash = "#organization_id="+org+"&invitation_id="+project+"&secret="+"s".repeat(40);
  for (const path of ["/app","/","/rewrite/","/workbench"]) assert.ok(isInvitationFragment(path, hash));
  for (const path of ["/login","/desktop/callback","/mobile/authorize"]) assert.equal(isInvitationFragment(path, hash), false);
  assert.equal(isInvitationFragment("/app", "#state=abc&port=9999"), false);
});
