import test from "node:test";
import assert from "node:assert/strict";
import {allowedEndpoint, previewMatches} from "./source-policy.ts";

test("registration is restricted to one enabled host, scheme and port", () => {
  const host = {hostname:"maps.example.org", enabled:true, allowed_ports:[443], allowed_schemes:["https"]};
  assert.ok(allowedEndpoint("https://maps.example.org/wms", host));
  for (const url of ["http://maps.example.org/wms", "https://maps.example.org:8443", "https://maps.example.org.evil.example",
    "https://@maps.example.org/", "https://user:secret@maps.example.org/", "https://maps.example.org/?key=x",
    "https://maps.example.org/#", "https://maps.example.org\\data"]) assert.equal(allowedEndpoint(url, host), false);
  assert.equal(allowedEndpoint("https://maps.example.org/", {...host, enabled:false}), false);
});

test("a returned sample is displayed only for the requested resource generation and approved profile", () => {
  const source = {id:"a", cache_generation:5, lifecycle:"active", availability:"unverified", read_only:true};
  const sample = {connection_id:"a", cache_generation:5, availability:"available", scope:"operator_approved_sample"};
  assert.ok(previewMatches(source, sample, false));
  assert.equal(previewMatches(source, sample, true), false);
  assert.equal(previewMatches(source, {...sample, connection_id:"b"}, false), false);
  assert.equal(previewMatches(source, {...sample, cache_generation:6}, false), false);
  assert.equal(previewMatches({...source, lifecycle:"revoked"}, sample, false), false);
});
