import assert from "node:assert/strict";
import test from "node:test";
import {keepTextSession} from "./mcp-session.ts";

const session = {session_id:"00000000-0000-4000-8000-000000000001",browser_token:"test-token"};
test("a text-only session expires or rejects queued map commands without executing them",async () => {
  const calls = [], id="00000000-0000-4000-8000-000000000002";
  await keepTextSession(session, new AbortController().signal, async (path,opts) => {
    calls.push({path,opts});
    return Response.json(calls.length === 1 ? {command:{id,method:"map_navigate"}} : {accepted:true});
  });
  assert.deepEqual(calls.map(c => c.path), [
    "/ai-copilot/sessions/"+session.session_id+"/poll",
    "/ai-copilot/sessions/"+session.session_id+"/commands/"+id+"/ack"
  ]);
  assert.deepEqual(JSON.parse(calls[1].opts.body),{ok:false,result:null});
  assert.equal(calls[0].opts.redirect,"error");
  assert.equal(calls[0].opts.credentials,"same-origin");
});
test("a malformed command ID never becomes a request path",async () => {
  let calls=0;
  await assert.rejects(keepTextSession(session,new AbortController().signal,async () => {
    calls++; return Response.json({command:{id:"../something"}});
  }));
  assert.equal(calls,1);
});
