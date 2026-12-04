import test from "node:test";
import assert from "node:assert/strict";
import {captureQgisRequest, consumeQgisRequest, parseHandoff, isCurrentRequest, matchesPairingScope} from "./handoff-protocol.ts";

const state = "a".repeat(43);
test("only a plugin loopback port and a single 32-byte state are accepted", () => {
  const request = parseHandoff("#port=49152&state=" + state, 100);
  assert.deepEqual(request, {port: 49152, state, expires: 300100});
  for (const fragment of ["#port=80", "#port=65536", "#port=1e4", "#port=49152&port=49153",
    "#port=49152&target=https://other", "#port=49152&state=duplicate"]) {
    assert.equal(parseHandoff(fragment + "&state=" + state, 100), null);
  }
  assert.equal(isCurrentRequest(request, 300100), false);
  assert.equal(isCurrentRequest({...request, expires: 99999999}, 100), false);
});

test("guest login and StrictMode can resume the same one-use tab request", t => {
  const replace = (key, value) => {
    const before = Object.getOwnPropertyDescriptor(globalThis, key);
    Object.defineProperty(globalThis, key, {value, configurable:true});
    t.after(() => before ? Object.defineProperty(globalThis, key, before) : Reflect.deleteProperty(globalThis, key));
  };
  const store = new Map();
  const here = {protocol:"https:", pathname:"/app", search:"?qgis_connect=1", hash:"#port=18555&state=" + state};
  replace("location", here);
  replace("history", {state:null, replaceState(){ here.hash = ""; }});
  replace("sessionStorage", {getItem:key => store.get(key) ?? null, setItem:(key,value) => store.set(key,value), removeItem:key => store.delete(key)});
  const captured = captureQgisRequest();
  assert.equal(here.hash, "");
  assert.equal(captured.port, 18555);
  assert.deepEqual(captureQgisRequest(), captured);
  assert.equal(consumeQgisRequest({...captured, port:10000}), false);
  assert.equal(consumeQgisRequest(captured), true);
  assert.equal(consumeQgisRequest(captured), false);
  here.hash = "#port=18555&state=" + state;
  here.protocol = "http:";
  assert.equal(captureQgisRequest(), null);
  assert.equal(store.size, 0);
});

test("the credential bundle must match the issuing origin and explicit selection", () => {
  const scope = {organization_id:"o",project_id:"p",binding_id:"b",layer_id:"l",external_dataset_ref:"d"};
  const code = (patch = {}) => "ovg-pair-v1:" + Buffer.from(JSON.stringify({
    ...scope, server_url:"https://dev.example", v:1, bearer_token:"secret", ...patch
  })).toString("base64url");
  assert.equal(matchesPairingScope(code(), scope, "https://dev.example"), true);
  for (const patch of [{project_id:"other"}, {layer_id:"other"}, {binding_id:"other"},
    {server_url:"http://dev.example"}, {v:2}, {bearer_token:""}]) {
    assert.equal(matchesPairingScope(code(patch), scope, "https://dev.example"), false);
  }
});
