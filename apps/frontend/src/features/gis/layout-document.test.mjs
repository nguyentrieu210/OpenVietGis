import assert from "node:assert/strict";
import test from "node:test";
import {parseLayoutDocument,parseLayoutCatalog,sameLayoutDocument} from "./layout-document.ts";

const frame={id:"76360b3b-2464-4850-8ebf-d2a52de48e49",kind:"map",x:5,y:15,w:180,h:140,
  text:"",font_size:4,color:"#111111",grid:false,border:true,locked:true,map_id:null,
  camera:{lng:105,lat:16,zoom:10,bearing:0,reference_width:900}};
const doc={version:1,paper:"A4",landscape:true,dpi:150,items:[frame]};
test("round-trips designer documents without passing map style, feature data or unknown camera properties",()=>{
  assert.deepEqual(parseLayoutDocument(doc),doc);
  assert.throws(()=>parseLayoutDocument({...doc,sources:{private:true}}));
  assert.throws(()=>parseLayoutDocument({...doc,items:[{...frame,camera:{...frame.camera,source:"draft"}}]}));
  assert.throws(()=>parseLayoutDocument({...doc,items:[{...frame,text:{type:"FeatureCollection"}}]}));
  assert.throws(()=>parseLayoutDocument({...doc,items:[frame,frame]}));
});
test("checks the entire returned layout, tolerating reordered JSONB fields and a defaulted lock",()=>{
  const a={...doc,items:[{...frame,locked:false}]};
  const {locked,...unlocked}=a.items[0];
  assert.equal(sameLayoutDocument(a,{...doc,items:[Object.fromEntries(Object.entries(unlocked).reverse())]}),true);
  assert.equal(sameLayoutDocument(a,{...doc,items:[{...unlocked,camera:{...frame.camera,lng:100}}]}),false);
  assert.equal(sameLayoutDocument(a,{...doc,items:[{...unlocked,grid:true}]}),false);
  assert.equal(sameLayoutDocument(a,doc),false);
});
test("rejects overlapping catalog identities and stale/malformed revision receipts",()=>{
  const saved={id:frame.id,name:"Thuỷ hệ",document:doc,revision:1};
  assert.deepEqual(parseLayoutCatalog({items:[saved]}),[saved]);
  assert.throws(()=>parseLayoutCatalog({items:[saved,saved]}));
  assert.throws(()=>parseLayoutCatalog({items:[{...saved,revision:0}]}));
});
