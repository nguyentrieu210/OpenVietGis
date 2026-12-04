import test from "node:test";
import assert from "node:assert/strict";
import {cadScopeKey, cadIntent, reserveCadIntent, readCadIntents, retireCadIntent, appendReceiptInHistory, cadCreateCandidates} from "./CadPending.ts";

function memoryStorage() {
  const data = new Map();
  return {get length() {return data.size;}, key(i) {return [...data.keys()][i] ?? null;},
    getItem(k) {return data.get(k) ?? null;}, setItem(k,v) {data.set(k,v);}, removeItem(k) {data.delete(k);}};
}
const scope = {account:"actor-a", org:"org-a", project:"project-a"};
const parent = {id:"ce1ec377-73ec-4c50-88f3-55fd5de1b374",filename:"drawing.dxf",format:"dxf",version:1,byte_size:3,sha256:"a".repeat(64),created_at:"2026-12-04T00:00:00Z"};
const expected = {...parent,version:2,sha256:"b".repeat(64)};
const input = {name:"drawing.dxf",size:3};
test("CAD pending metadata survives panel remount and fences only matching submissions", () => {
  const storage = memoryStorage(), key = cadScopeKey(scope);
  const intent = cadIntent(scope,input,expected.sha256,parent);
  reserveCadIntent(storage,key,intent);
  assert.deepEqual(readCadIntents(storage,key),[intent]);
  assert.throws(() => reserveCadIntent(storage,key,cadIntent(scope,input,expected.sha256,expected)));
  assert.throws(() => reserveCadIntent(storage,key,cadIntent(scope,input,"c".repeat(64),parent)));
  reserveCadIntent(storage,key,cadIntent(scope,input,"c".repeat(64),expected));
  for (const field of ["account","org","project"]) assert.deepEqual(readCadIntents(storage,cadScopeKey({...scope,[field]:"other"})),[]);
  assert.throws(() => reserveCadIntent(storage,cadScopeKey({...scope,account:"other"}),intent));
  retireCadIntent(storage,key,intent);
  assert.equal(readCadIntents(storage,key).length,1);
});
test("immutable parent and immediate successor must match all pins", () => {
  const intent = cadIntent(scope,input,expected.sha256,parent);
  assert.equal(appendReceiptInHistory(intent,[parent,expected]),expected);
  for (const rev of [[expected], [parent], [{...parent,sha256:"c".repeat(64)},expected],
    [parent,{...expected,version:3}], [parent,{...expected,id:crypto.randomUUID()}]]) {
    assert.equal(appendReceiptInHistory(intent,rev),undefined);
  }
});
test("unknown create yields candidate IDs, stays pending, allows different files", () => {
  const storage=memoryStorage(), key=cadScopeKey(scope), intent=cadIntent(scope,input,expected.sha256);
  reserveCadIntent(storage,key,intent);
  assert.throws(() => reserveCadIntent(storage,key,cadIntent(scope,input,expected.sha256)));
  reserveCadIntent(storage,key,cadIntent(scope,input,"d".repeat(64)));
  const first={...expected,version:1}, other={...first,id:crypto.randomUUID()};
  assert.deepEqual(cadCreateCandidates(intent,[first,other,expected]),[first,other]);
  assert.equal(appendReceiptInHistory(intent,[first]),undefined);
  assert.equal(readCadIntents(storage,key).length,2);
});
