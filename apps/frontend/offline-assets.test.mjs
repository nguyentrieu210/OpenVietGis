import {test} from "node:test";
import assert from "node:assert/strict";
import {offlineAssets} from "./scripts/offline-assets.mjs";
const fixture = {
 "index.html":{isEntry:true,file:"assets/main.js",css:["assets/base.css"],imports:["_react.js"],dynamicImports:["src/offline-entry.tsx","src/LiveApp.tsx"]},
 "_react.js":{file:"assets/react.js"},
 "src/offline-entry.tsx":{file:"assets/offline.js",imports:["_react.js","_shared.js"],css:["assets/offline.css"]},
 "_shared.js":{file:"assets/shared.js",assets:["assets/icon.svg"]},
 "src/LiveApp.tsx":{file:"assets/gis.js",assets:["assets/heavy.wasm"]}
};
test("precaches entry + offline static closure, not unrelated GIS/CAD workbenches",()=>{
 assert.deepEqual(offlineAssets(fixture),["/assets/base.css","/assets/icon.svg","/assets/main.js","/assets/offline.css","/assets/offline.js","/assets/react.js","/assets/shared.js"]);
});
test("rejects noncanonical offline entry manifest keys",()=>{
 const {["src/offline-entry.tsx"]:offline,...shared}=fixture;
 const key="./src/offline-entry.tsx";
 shared["index.html"]={...shared["index.html"],dynamicImports:[key,"src/LiveApp.tsx"]};
 assert.throws(()=>offlineAssets({...shared,[key]:offline}),/offline entry/);
});
test("fails closed if offline dependency is missing or unsafe",()=>{
 assert.throws(()=>offlineAssets({...fixture,"_shared.js":undefined}),/Missing offline dependency/);
 assert.throws(()=>offlineAssets({...fixture,"_shared.js":{file:"../private"}}),/Invalid offline asset/);
 assert.throws(()=>offlineAssets({"index.html":fixture["index.html"]}),/offline entry/);
});

test("a canonical offline page is included by its actual static entry, not all lazy routes",()=>{
 const key="src/workbenches/features/offline/OfflineFieldPage.tsx";
 const canonical={...fixture,[key]:{file:"assets/field.js",imports:["_shared.js"],dynamicImports:["src/LiveApp.tsx"]},
  ["src/offline-entry.tsx"]:{...fixture["src/offline-entry.tsx"],imports:[...fixture["src/offline-entry.tsx"].imports,key]}};
 assert.ok(offlineAssets(canonical).includes("/assets/field.js"));
 assert.ok(!offlineAssets(canonical).includes("/assets/gis.js"));
});
