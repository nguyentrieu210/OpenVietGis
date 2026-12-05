import {test} from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {cspCompatibleCesium,CESIUM_RUNTIME_VERSION} from "./cesium-csp-runtime.mjs";
test("the locked Cesium runtime gets only the reviewed no-eval global lookup",()=>{
 const bytes=readFileSync(new URL("../../../packages/spatial-workspace/node_modules/cesium/Build/Cesium/index.js",import.meta.url));
 const source=bytes.toString("utf8"),old='this||(0,eval)("this")';
 assert.equal(source.split(old).length,2);
 const patched=cspCompatibleCesium(bytes,CESIUM_RUNTIME_VERSION).toString("utf8");
 assert.equal(patched,source.replace(old,"this||globalThis"));
 assert.throws(()=>cspCompatibleCesium(bytes,"unreviewed"));
 assert.throws(()=>cspCompatibleCesium(Buffer.concat([bytes,Buffer.from(" ")]),CESIUM_RUNTIME_VERSION));
});
