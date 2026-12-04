import assert from "node:assert/strict";
import test from "node:test";
import {handoffRoute} from "../../workspace-route.ts";
import {grantForActor, nativeGrantRouteAvailable} from "./native-handoff.ts";

const actor = "95ef5336-5eb9-44a4-9077-d4a7f6304382";
const origin = "https://dev.example.invalid";
const signal = new AbortController().signal;
const token = "a".repeat(43);
const native = handoffRoute("/desktop/authorize?"+new URLSearchParams({client_id:"openvietgis-desktop",
  device_id:actor, state:token, code_challenge:token, code_challenge_method:"S256"})).request;

test("discovery requires the native grant method on the exact target route", async () => {
  for (const [status, allow, available] of [[405,"POST",true],[405,"GET",false],[200,"POST",false],[404,"",false]]) {
    assert.equal(await nativeGrantRouteAvailable("desktop",signal,async (url, init) => {
      assert.equal(url,"/api/v1/desktop/auth/grant"); assert.equal(init.method,"HEAD");
      return new Response(null,{status, headers:{allow}});
    }),available);
  }
});
test("desktop handoff delivers only the canonical custom URI after both actor checks", async () => {
  let checks=0, writes=0;
  const client={request: async () => {checks++;return {id:actor,status:"active"};}};
  const result=await grantForActor(client,actor,native,origin,signal,async (url,init) => {
    if (url.endsWith("/auth/csrf")) return Response.json({token:"bound"});
    writes++;
    assert.equal(url,"/api/v1/desktop/auth/grant"); assert.equal(init.headers["x-openvietgis-csrf"],"bound");
    assert.equal(JSON.parse(init.body).redirect_uri,origin+"/desktop/callback");
    return Response.json({iss:origin,code:"ovg_mc_"+token,expires_in:300});
  });
  assert.ok(result.url.startsWith("openvietgis-desktop://auth/callback#"));
  assert.ok(result.expires>Date.now()); assert.equal(checks,2); assert.equal(writes,1);
});
test("an account switch before consent never sends a grant", async () => {
  const client={request:async () => ({id:"other",status:"active"})};
  await assert.rejects(grantForActor(client,actor,native,origin,signal,async url => {
    assert.equal(url,"/api/v1/auth/csrf"); return Response.json({token:"bound"});
  }),{status:403});
});
