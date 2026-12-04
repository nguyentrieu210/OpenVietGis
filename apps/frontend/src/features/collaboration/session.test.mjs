import assert from "node:assert/strict";
import test from "node:test";
import {ApiClient} from "../../../../../packages/client-sdk/src/http.ts";
import {actorClient} from "./session.ts";

const origin = "https://dev.example.invalid";
function fixture(t, actor = "a") {
  let current = actor;
  const writes = [];
  const lifetime = new AbortController();
  const fetcher = t.mock.method(globalThis, "fetch", async (url, init) => {
    writes.push({url,init});
    return new Response(null, {status:403});
  });
  Object.defineProperty(globalThis, "location", {configurable:true,value:{origin}});
  t.after(() => { delete globalThis.location; fetcher.mock.restore(); });
  let reads = 0;
  const parent = new ApiClient({baseUrl:"/api/v1", fetchImpl:async (url) => {
    if (url.endsWith("/me")) return Response.json({id:current,status:"active"});
    if (url.endsWith("/auth/csrf")) return Response.json({token:"fresh"});
    reads++;
    return Response.json({protected:true});
  }});
  return {client:actorClient(parent,"a",lifetime.signal),writes,lifetime,setActor:(id)=>{current=id;},reads:()=>reads};
}
test("a changed actor cannot read /me as the previous actor or issue project requests", async t => {
  const f = fixture(t,"b");
  await assert.rejects(f.client.request("/me"), {status:403});
  await assert.rejects(f.client.request("/organizations/o/projects/p"), {status:403});
  assert.equal(f.reads(),0);
  await assert.rejects(f.client.request("/mutate",{method:"POST"}),{status:403});
  assert.equal(f.writes.length,0);
});
test("a denied mutation is sent once even when the SDK has a stale token", async t => {
  const f = fixture(t);
  f.client.setCsrfToken("stale");
  await assert.rejects(f.client.request("/mutate",{method:"POST"}),{status:403});
  assert.equal(f.writes.length,1);
  assert.equal(f.writes[0].init.headers.get("x-openvietgis-csrf"),"fresh");
  assert.equal(f.writes[0].init.redirect,"error");
});
test("closing or changing panel scope cancels subsequent reads and writes", async t => {
  const f = fixture(t);
  f.lifetime.abort();
  await assert.rejects(f.client.request("/mutate",{method:"POST"}), {name:"AbortError"});
  assert.equal(f.writes.length,0);
});
test("a session change after a successful write leaves its result unconfirmed and never replays it", async t => {
  const f = fixture(t);
  let writes = 0;
  globalThis.fetch.mock.mockImplementation(async () => {
    writes++; f.setActor("b"); return Response.json({id:"receipt"});
  });
  await assert.rejects(f.client.request("/mutate",{method:"POST"}), /REQUIRES_RECONCILIATION/);
  assert.equal(writes,1);
});
