import test from "node:test";
import assert from "node:assert/strict";
import {versionOperations} from "./edit-set.ts";

const layer={source_id:"s",source:{content_revision:"c",schema_revision:"v"}};
const op={op_type:"update",feature_id:"f",properties:{price:20}};
const versions={source_id:"s",content_revision:"c",schema_revision:"v",items:[
  {feature_id:"f",exists:true,tombstone:false,feature_revision:"r"}
]};
test("one authoritative feature revision per operation with matching source and pins",()=>{
  assert.deepEqual(versionOperations(layer,[op],versions),[{...op,expected_feature_revision:"r"}]);
  for(const response of [{...versions,content_revision:"old"},{...versions,items:[]},
    {...versions,items:[{...versions.items[0],tombstone:true}]},{...versions,items:[{...versions.items[0],feature_id:"another"}]}])
    assert.throws(()=>versionOperations(layer,[op],response));
  assert.throws(()=>versionOperations(layer,[op,op],versions));
});
test("a new FID must be absent with no tombstone",()=>{
  const create={op_type:"create",feature_id:"f",properties:{}};
  assert.throws(()=>versionOperations(layer,[create],versions));
  const absent={...versions.items[0],exists:false,feature_revision:null};
  assert.deepEqual(versionOperations(layer,[create],{...versions,items:[absent]}),[{...create,expected_feature_revision:null}]);
  assert.throws(()=>versionOperations(layer,[create],{...versions,items:[{...absent,tombstone:true}]}));
});
