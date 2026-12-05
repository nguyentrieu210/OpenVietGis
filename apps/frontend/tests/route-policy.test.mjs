import assert from "node:assert/strict";
import test from "node:test";
import {legacyDevPath,loginEndpoint, loginPath, publicCanonical, safeReturnPath} from "../src/compat/route-policy.ts";
import {sessionTransition} from "../src/compat/session-transition.ts";

test("Rauthy sign-in preserves scoped workbench links through the session callback", () => {
  const path = "/app/organizations/org/projects/project/spatial?feature=42#selection";
  const login = new URL(loginEndpoint(path), "https://ovg.test");
  assert.equal(login.pathname, "/api/v1/auth/login/rauthy");
  assert.equal(login.searchParams.get("prompt"), "login");
  const callback = new URL(login.searchParams.get("return_to"), login);
  assert.equal(callback.pathname, "/auth/callback");
  assert.equal(callback.searchParams.get("return_to"), path);
  assert.equal(callback.searchParams.get("auth_complete"), "1");
});

test("a failed account switch retries cleanup for the last confirmed actor before queued sign-out", async () => {
  const calls=[];
  const reconcile=sessionTransition(async(previous,next)=>{
    calls.push([previous,next]);
    if(next==="bob")throw Error("locked cache");
  });
  await reconcile("anne");
  const failed=reconcile("bob");
  const signedOut=reconcile(null);
  await assert.rejects(failed,/locked cache/);
  await signedOut;
  assert.deepEqual(calls,[[null,"anne"],["anne","bob"],["anne",null]]);
});

test("session redirects strip callback-only parameters and reject external destinations", () => {
  for (const path of ["https://other.test", "//other.test/app", "/app/%2fother", "/account", "/app/../api/me"]) {
    assert.equal(safeReturnPath(path), "/app");
  }
  assert.equal(safeReturnPath("/app/account?auth_complete=1&auth_popup=old&tab=profile"), "/app/account?tab=profile");
  assert.equal(loginPath("/app/organizations/o/projects/p/cad"), "/login?return_to=%2Fapp%2Forganizations%2Fo%2Fprojects%2Fp%2Fcad");
});

test("indexable links belong to public release pages on the canonical HTTPS origin",()=>{
  const origin="https://openvietgis.cloud";
  assert.equal(publicCanonical(origin,"/features",true,true),origin+"/features");
  for(const path of ["/login","/app","/app/account","/offline-field/o/p"])assert.equal(publicCanonical(origin,path,true,true),null);
  for(const host of ["https://dev.openvietgis.cloud","http://127.0.0.1:8080","https://tauri.localhost"])assert.equal(publicCanonical(host,"/",true,true),null);
  assert.equal(publicCanonical(origin,"/docs",false,true),null);
  assert.equal(publicCanonical(origin,"/",true,false),null);
});

test("legacy base links preserve only same-origin application navigation",()=>{
  assert.equal(legacyDevPath("/devui/app/organizations/o/projects/p","?tab=map","#selection"),"/app/organizations/o/projects/p?tab=map#selection");
  assert.equal(legacyDevPath("/devui//external.test","",""),"/");
});
