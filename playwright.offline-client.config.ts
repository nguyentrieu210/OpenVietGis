import { defineConfig } from "@playwright/test";
import { execPath } from "node:process";
import {mkdtempSync,readFileSync} from "node:fs";
import {tmpdir} from "node:os";
import {join} from "node:path";
import {execFileSync} from "node:child_process";
import {X509Certificate,createHash} from "node:crypto";

// Trust only this ephemeral loopback test certificate in the test browser.
// Neither a system CA nor a global certificate-error bypass is installed.
if(!process.env.OVG_OFFLINE_TEST_SPKI){
 const dir=mkdtempSync(join(tmpdir(),"ovg-offline-tls-"));
 execFileSync("openssl",["req","-x509","-newkey","rsa:2048","-nodes","-days","1","-subj","/CN=127.0.0.1","-addext","subjectAltName=IP:127.0.0.1","-keyout",join(dir,"key.pem"),"-out",join(dir,"cert.pem")],{stdio:"ignore"});
 process.env.OVG_OFFLINE_TEST_TLS=dir;
 const cert=new X509Certificate(readFileSync(join(dir,"cert.pem")));
 process.env.OVG_OFFLINE_TEST_SPKI=createHash("sha256").update(cert.publicKey.export({type:"spki",format:"der"})).digest("base64");
}

// Independent client test: a strict loopback server supplies synthetic responses.
// No live DB, identity provider, production endpoint or customer data.
export default defineConfig({
  testDir: "./tests/offline-client",
  workers: 1,
  timeout: 60_000,
  reporter: [["list"], ["json", {outputFile:"dist/remediation-r013/offline-browser.json"}]],
  use: {baseURL:"https://127.0.0.1:5184", serviceWorkers:"allow", ignoreHTTPSErrors:true, launchOptions:{args:["--ignore-certificate-errors-spki-list="+process.env.OVG_OFFLINE_TEST_SPKI]}, trace:"off"},
  webServer: {
    command: `"${execPath}" tests/offline-client/static-server.mjs`,
    url:"https://127.0.0.1:5184/index.html", reuseExistingServer:false,ignoreHTTPSErrors:true,timeout:20_000
  }
});
