// Run only synthetic browser cases against this checkout's built frontend.
import {preview} from "vite";
import {spawn} from "node:child_process";
import {fileURLToPath} from "node:url";
import {dirname} from "node:path";
const root=dirname(fileURLToPath(import.meta.url));
const server=await preview({root,preview:{host:"127.0.0.1",port:0,strictPort:true,open:false}});
try {
 const address=server.httpServer.address();
 if(!address||typeof address==="string"||address.address!=="127.0.0.1")throw Error("Expected loopback preview");
 const url="http://127.0.0.1:"+address.port+"/app";
 const fails=[];for(const script of ["ai-copilot-integration-smoke.mjs","spatial-mode-smoke.mjs","core-toolkit-smoke.mjs","qgis-parity-keyboard-smoke.mjs","qgis-parity-shell-smoke.mjs","qgis-parity-output-smoke.mjs","qgis-parity-edit01-smoke.mjs"]){
  try{await new Promise((resolve,reject)=>{
   const child=spawn(process.execPath,[script],{cwd:root,env:{...process.env,OVG_TEST_URL:url},stdio:"inherit"});
   const timer=setTimeout(()=>child.kill("SIGKILL"),100_000);
   child.on("error",error=>{clearTimeout(timer);reject(error)});
   child.on("exit",(code,signal)=>{clearTimeout(timer);code===0?resolve():reject(Error(script+" failed: "+(signal??code)))});
  });console.log("PROBE_PASS "+script)}catch(e){console.log("PROBE_FAIL "+script+" "+e.message);fails.push(script)}
 }if(fails.length)throw Error("PROBE canonical failures: "+fails.join(", "));
} finally {
 const http=server.httpServer;
 // The browser children are already closed here. Do not await Node's close
 // callback: upgraded/keep-alive preview sockets can keep that callback pending
 // after all smoke assertions have passed, which makes ESM exit with code 13.
 http.close();
 http.closeAllConnections?.();
 http.unref();
}
