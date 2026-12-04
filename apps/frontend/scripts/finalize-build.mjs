import {readFile} from "node:fs/promises";
import {resolve} from "node:path";
import {spawnSync} from "node:child_process";
import {fileURLToPath} from "node:url";
const dist=resolve(process.argv[2]??"dist");
const manifest=resolve(dist,".vite/manifest.json");
await readFile(manifest);
function run(script,args){
 const result=spawnSync(process.execPath,[fileURLToPath(new URL(script,import.meta.url)),...args],{stdio:"inherit"});
 if(result.error)throw result.error;
 if(result.status!==0)throw Error("Build finalization failed: "+script);
}
run("./assert-single-workbench.mjs",[manifest]);
// A Preview shares the public HTTPS origin; it must not install a worker
// replacing the production offline shell. Desktop uses native storage.
if(process.env.VITE_OVG_PREVIEW!=="1"&&process.env.VITE_OVG_DESKTOP!=="1")run("../../web-next/scripts/build-offline-shell.mjs",[dist]);
