// Explicit isolated-fixture test: generic browser changeset route must not
// bypass a retired native operation namespace, even with the same actor.
import assert from "node:assert/strict";
import {readFileSync,statSync} from "node:fs";
const file=process.env.OVG_DESKTOP_NATIVE_FIXTURE;
assert.ok(file&&(statSync(file).mode&0o077)===0);
const f=JSON.parse(readFileSync(file,"utf8"));
assert.equal(f.origin,"https://desktop-acceptance.example.invalid");
assert.equal(f.api_base_url,"http://127.0.0.1:18583");
const commit=JSON.parse(readFileSync(0,"utf8"));
assert.match(commit.operation_id,/^desktop-[0-9a-f-]{73}$/);
assert.equal(commit.source_id,f.source_id);
const actor=f.actors[0];
const req=async(method,path,body,csrf)=>{
 const response=await fetch(new URL(path,f.api_base_url),{method,
  headers:{Cookie:"ovg_session="+actor.session_cookie,...(csrf?{"x-openvietgis-csrf":csrf,"content-type":"application/json"}:{})},
  ...(body?{body:JSON.stringify(body)}:{}),redirect:"manual",signal:AbortSignal.timeout(15000)});
 return {status:response.status,body:await response.json().catch(()=>null)};
};
const me=await req("GET","/api/v1/me");assert.equal(me.status,200);assert.equal(me.body.id,actor.id);
const csrf=await req("GET","/api/v1/auth/csrf");assert.equal(csrf.status,200);assert.equal(typeof csrf.body.token,"string");
const denied=await req("POST", "/api/v1/organizations/"+f.organization_id+"/projects/"+f.project_id+"/sources/"+f.source_id+"/changesets",{
 operation_id:commit.operation_id,base_content_revision:commit.base_content_revision,base_schema_revision:commit.base_schema_revision,
 summary:"Desktop managed edit",operations:commit.operations
},csrf.body.token);
assert.equal(denied.status,403);
console.log("WEB_NAMESPACE_FENCE_PASS");
