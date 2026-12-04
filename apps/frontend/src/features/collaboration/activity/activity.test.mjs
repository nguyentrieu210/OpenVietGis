import test from "node:test";
import assert from "node:assert/strict";
import { messagesFor, taskTransition, activeLeases, presenceRoster } from "./rules.ts";
test("presence camera and cursor reject out-of-domain coordinates and bound the roster",()=>{
  const user={id:"other",actor:"u",name:"An",cursor:[106,16],view:[106,16,12,0,20],color:"#174abc"};
  const packet={type:"presence",self_id:"me",users:[user]};
  assert.deepEqual(presenceRoster(packet)[0].cursor,[106,16]);
  assert.equal(presenceRoster(packet)[0].camera.zoom,12);
  assert.equal(presenceRoster({...packet,users:[{...user,view:[181,16,20,0,20],cursor:[106,92]}]})[0].camera,undefined);
  assert.equal(presenceRoster({...packet,users:Array(2049).fill(user)}),null);
});

test("private project messages stay within the selected conversation", () => {
  const rows = [
    {id:"a",author_id:"me",recipient_id:null}, {id:"b",author_id:"them",recipient_id:"me"},
    {id:"c",author_id:"me",recipient_id:"other"}, {id:"d",author_id:"me",recipient_id:"them"},
    {id:"e",author_id:"me",recipient_id:null,source_id:"private-layer",feature_id:"private-feature"}
  ];
  assert.deepEqual(messagesFor(rows,"me","them").map(row => row.id), ["b","d"]);
  assert.deepEqual(messagesFor(rows,"me","").map(row => row.id), ["a"]);
});

test("a task transition sends the exact observed revision and requires the task actor", () => {
  const task = {revision:7,creator_id:"creator",assignee_id:"owner",status:"todo"};
  assert.deepEqual(taskTransition(task, "owner", "done"), {status:"done",revision:7});
  assert.equal(taskTransition({...task,revision:8}, "owner", "done",7),null);
  for (const [actor,status] of [["other","done"],["creator","bad"],["owner","todo"]]) {
    assert.equal(taskTransition(task,actor,status),null);
  }
});

test("expired leases never render as active and malformed presence cannot retain old peers", () => {
  const now = Date.parse("2026-12-04T03:00:00Z");
  const rows = ["2026-12-04T03:00:00Z","invalid","2026-12-04T03:00:01Z"].map(expires_at=>({expires_at}));
  assert.deepEqual(activeLeases(rows,now),[rows[2]]);
  assert.equal(presenceRoster({type:"presence",users:[{}]}),null);
  const packet = {type:"presence",self_id:"1",users:[{id:"1",actor:"u1",name:"Mai"},{id:"2",actor:"u2",name:"An"}]};
  assert.deepEqual(presenceRoster(packet), [{id:"1",name:"Mai",self:true},{id:"2",name:"An",self:false}]);
});

test("a private message is sent once with the original abort signal and verified against its recipient", async () => {
  const {postProjectMessage}=await import("./requests.ts");
  const calls=[];
  const signal=new AbortController().signal;
  const client={request:async(path,init)=>{
    calls.push({path,init});
    return {id:"message",author_id:"me",body:"hi",recipient_id:"wrong"};
  }};
  await assert.rejects(postProjectMessage(client,"/scope/collaboration","me",{body:"hi",recipient_id:"peer"},signal), /receipt/);
  assert.equal(calls.length,1);
  assert.equal(calls[0].path,"/scope/collaboration/messages");
  assert.equal(calls[0].init.method,"POST");
  assert.deepEqual(JSON.parse(calls[0].init.body),{body:"hi",recipient_id:"peer"});
  assert.equal(calls[0].init.signal,signal);
});

test("a feature comment cannot accept a matching body from a different source", async () => {
  const {postProjectMessage}=await import("./requests.ts");
  const body={body:"hi",source_id:"s",feature_id:"f",mention_ids:["peer"]};
  const client={request:async(path,init)=>{
    assert.equal(path,"/scope/comments");
    assert.deepEqual(JSON.parse(init.body),body);
    return {id:"comment",author_id:"me",body:"hi",source_id:"other",feature_id:"f",recipient_id:null};
  }};
  await assert.rejects(postProjectMessage(client,"/scope","me",body,new AbortController().signal),/receipt/);
});

test("a matching receipt completes and an already closed scope sends nothing", async () => {
  const {postProjectMessage}=await import("./requests.ts");
  let sends=0;
  const client={request:async()=>{
    sends++;
    return {id:"ack",author_id:"me",body:"hi",recipient_id:null,source_id:null,feature_id:null};
  }};
  await postProjectMessage(client,"/scope","me",{body:"hi"},new AbortController().signal);
  await assert.rejects(postProjectMessage(client,"/scope","me",{body:"hi"},AbortSignal.abort()),{name:"AbortError"});
  assert.equal(sends,1);
});
