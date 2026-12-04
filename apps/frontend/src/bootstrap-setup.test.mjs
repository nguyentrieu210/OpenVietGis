import assert from "node:assert/strict";
import test from "node:test";
import {ApiClient} from "../../../packages/client-sdk/src/http.ts";
import {createWorkspaceOrganization} from "./bootstrap-setup.ts";

function fixture(t, {initialized=true,actor="a",writeStatus=201,ownerRole="owner",readBackFailure=false}={}) {
  const writes=[];
  Object.defineProperty(globalThis,"location",{configurable:true,value:{origin:"https://dev.example.invalid"}});
  const fetcher=t.mock.method(globalThis,"fetch",async(url,init)=>{
    writes.push({url,init});
    const result=initialized?{organization:{id:"org-1"},owner_membership:{role:"owner"}}:{organization_id:"org-1",owner_membership_id:"membership-1"};
    return Response.json(writeStatus===201?result:{detail:"denied"},{status:writeStatus});
  });
  t.after(()=>{delete globalThis.location;fetcher.mock.restore();});
  const parent=new ApiClient({baseUrl:"/api/v1",fetchImpl:async url=>{
    if(url.endsWith("/me"))return Response.json({id:actor,status:"active"});
    if(url.endsWith("/auth/csrf"))return Response.json({token:"fixture-csrf"});
    if(url.endsWith("/bootstrap/status"))return Response.json({initialized});
    if(url.endsWith("/me/organizations"))return readBackFailure?new Response(null,{status:403}):Response.json([{id:"org-1",name:"Fixture",status:"active",role:ownerRole}]);
    throw Error("unexpected request");
  }});
  return {writes,run:()=>createWorkspaceOrganization(parent,"a","Fixture",new AbortController().signal)};
}
test("ordinary creation never transmits bootstrap authority",async t=>{
 const f=fixture(t);const result=await f.run();assert.equal(result.owner.id,"org-1");assert.equal(f.writes.length,1);
 const {url,init}=f.writes[0];assert.equal(url,"/api/v1/organizations");
 assert.equal(init.headers.has("authorization"),false);
 assert.equal(init.headers.get("x-openvietgis-csrf"),"fixture-csrf");
 assert.equal(init.redirect,"error");assert.equal(JSON.parse(init.body).name,"Fixture");
});
test("changed actor cannot create",async t=>{const f=fixture(t,{actor:"other"});await assert.rejects(f.run(),{status:403});assert.equal(f.writes.length,0);});
test("backend rejection is never reported as success",async t=>{const f=fixture(t,{writeStatus:403});await assert.rejects(f.run(),{status:403});assert.equal(f.writes.length,1);});
test("unconfirmed owner cannot proceed",async t=>{const f=fixture(t,{ownerRole:"member"});await assert.rejects(f.run(),/REQUIRES_RECONCILIATION/);assert.equal(f.writes.length,1);});
test("readback failure after successful mutation requires reconciliation",async t=>{const f=fixture(t,{readBackFailure:true});await assert.rejects(f.run(),/REQUIRES_RECONCILIATION/);assert.equal(f.writes.length,1);});
