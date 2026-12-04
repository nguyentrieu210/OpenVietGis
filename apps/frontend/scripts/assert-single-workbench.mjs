import {readFile} from "node:fs/promises";
import assert from "node:assert/strict";
const manifest=JSON.parse(await readFile(process.argv[2]??new URL("../dist/.vite/manifest.json",import.meta.url),"utf8"));
const keys=Object.keys(manifest);
assert.ok(keys.some(k=>k.endsWith("/LiveApp.tsx")||k==="src/LiveApp.tsx"),"Canonical GIS entry missing");
const forbidden=keys.filter(k=>/(?:ProjectDesk|ProjectCanvas)\.tsx$|ui-react\/src\/experimental\//.test(k));
assert.deepEqual(forbidden,[],"Experimental shell must not be published");
console.log("PASS canonical GIS entry, no experimental Workbench entry in build manifest");
