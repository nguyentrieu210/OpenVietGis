import assert from "node:assert/strict";
import test from "node:test";
import {ApiClient} from "../../../../../packages/client-sdk/src/http.ts";
import {commitEditSet,reconcileSourceEdits} from "./commit-edit-set.ts";

const scope={account:"u",org:"org",project:"proj"},source="s";
const layer={id:"l",organization_id:"org",project_id:"proj",source_id:source,lifecycle:"active",
  source:{id:source,organization_id:"org",project_id:"proj",content_revision:"c",schema_revision:"v",stored_crs:{authority:"EPSG",code:4326}},
  capabilities:[{name:"edit",available:true,actor_authorized:true}]};
const ops=[{op_type:"update",feature_id:"A",properties:{n:8}},{op_type:"create",feature_id:"B",properties:{n:8}}];
function fixture(options={}){
  const records=new Map();
  globalThis.localStorage={get length(){return records.size},key:i=>[...records.keys()][i],getItem:k=>records.get(k)??null,
    setItem:(k,v)=>records.set(k,v),removeItem:k=>records.delete(k)};
  const log=[];let receipt;
  const client=new ApiClient({baseUrl:"https://fixture.invalid",fetchImpl:async(url,init)=>{
    const path=new URL(url).pathname,body=init.body?JSON.parse(init.body):null;
    log.push({path,body});
    let result;
    if(path==="/me")result={id:"u",status:"active"};
    else if(path.endsWith("/effective-permissions"))result={permissions:["project.read","project.edit"]};
    else if(path.endsWith("/access/mine"))result={restricted:!!options.restricted};
    else if(path.endsWith("/layers/l"))result=layer;
    else if(path.endsWith("/editing/capabilities"))result={lease_token:true,feature_revision_preconditions:true,
      feature_set_lease:{max_features_per_request:100},limits:{max_operations_per_commit:100,max_feature_versions_per_request:100}};
    else if(path.endsWith("/auth/csrf"))result={token:"test-token"};
    else{
      if(body)assert.equal(new Headers(init.headers).get("x-openvietgis-csrf"),"test-token");
      if(path.endsWith("/edit-locks/batch")){
        assert.deepEqual(body.feature_ids,["A"]);
        result={items:[{feature_id:"A",source_id:source,actor_id:"u",expires_at:new Date(Date.now()+45000).toISOString()}]};
      }else if(path.endsWith("/feature-versions"))result={source_id:source,content_revision:options.stale?"old":"c",schema_revision:"v",
        items:body.feature_ids.map(id=>({feature_id:id,exists:id==="A",tombstone:false,feature_revision:id==="A"?"r":null}))};
      else if(path.endsWith("/edit-locks/batch/release"))result={released:true,count:1};
      else if(path.endsWith("/changesets") && body){
        assert.ok(body.lease_token);assert.deepEqual(body.operations.map(o=>o.expected_feature_revision),["r",null]);
        receipt={id:"receipt",actor_id:"u",status:"committed",source_id:source,operation_id:body.operation_id,
          base_content_revision:"c",resulting_content_revision:"c2",operation_count:2};
        if(options.unknown)throw Error("lost response");
        result=receipt;
      }else if(path.endsWith("/changesets"))result={items:receipt?[receipt]:[]};
      else throw Error("Unexpected request "+path);
    }
    return Response.json(result);
  }});
  return {client,log,records};
}
test("SDK sends a mixed atomic changeset and releases only existing FIDs",async()=>{
  const {client,log,records}=fixture();
  assert.equal((await commitEditSet(client,scope,layer,ops,"split",()=>true)).id,"receipt");
  assert.equal(records.size,0);assert.ok(log.at(-1).path.endsWith("/batch/release"));
});
test("stale source after lease and restricted account both fail closed",async()=>{
  for(const options of [{stale:true},{restricted:true}]){
    const {client,log,records}=fixture(options);
    await assert.rejects(commitEditSet(client,scope,layer,ops,"split",()=>true));
    assert.ok(!log.some(r=>r.path.endsWith("/changesets")));assert.equal(records.size,0);
    if(options.stale)assert.ok(log.at(-1).path.endsWith("/batch/release"));
  }
});
test("lost commit response prevents a replacement until matching server receipt",async()=>{
  const {client,log,records}=fixture({unknown:true});
  await assert.rejects(commitEditSet(client,scope,layer,ops,"split",()=>true));
  assert.equal(records.size,1);
  await assert.rejects(commitEditSet(client,scope,layer,ops,"split",()=>true));
  assert.equal(log.filter(r=>r.path.endsWith("/changesets")&&r.body).length,1);
  assert.equal(await reconcileSourceEdits(client,scope,source),0);assert.equal(records.size,0);
});
