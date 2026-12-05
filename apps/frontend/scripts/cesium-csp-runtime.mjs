// Cesium 1.147.0 bundles Knockout 3.5.1's legacy global lookup:
//   this || (0,eval)("this")
// ESM always needs a global fallback. In a locked-down Desktop WebView,
// indirect eval is forbidden even during module import. Replace exactly
// that reviewed lookup with globalThis; do not enable unsafe-eval.
import {createHash} from "node:crypto";
export const CESIUM_RUNTIME_VERSION="1.147.0";
export const CESIUM_RUNTIME_SHA256="e2dbf902fae929fccc8b1b13d65a67a1dcb3954221ac2e112b8c753984dcc271";
const old='this||(0,eval)("this")';
export function cspCompatibleCesium(bytes,version){
if(version!==CESIUM_RUNTIME_VERSION||createHash("sha256").update(bytes).digest("hex")!==CESIUM_RUNTIME_SHA256){
 throw Error("Unreviewed Cesium runtime; review CSP compatibility before packaging.");
}
const source=Buffer.from(bytes).toString("utf8");
const at=source.indexOf(old);
if(at<0||source.indexOf(old,at+old.length)>=0)throw Error("Unexpected Cesium global lookup");
// Keep licenses and every other vendor byte. This does not grant eval to
// other code paths: unsupported runtime features still fail closed.
return Buffer.from(source.slice(0,at)+"this||globalThis"+source.slice(at+old.length),"utf8");
}
