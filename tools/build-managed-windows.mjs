#!/usr/bin/env node
/**
 * Paired Windows Studio/managed-host candidate build, not a release installer.
 * Requires Rust 1.100.1 MSVC, an existing resolved Tauri Cargo.lock, a prepared
 * node_modules tree and an explicit local deployment profile with PUBLIC key.
 * The default release build remains unchanged and does not register a scheme.
 */
import {spawnSync} from "node:child_process";
import {createHash} from "node:crypto";
import {copyFileSync,existsSync,lstatSync,mkdirSync,readFileSync,readdirSync,realpathSync,statSync,writeFileSync} from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import assert from "node:assert/strict";
const root=realpathSync(fileURLToPath(new URL("..",import.meta.url)));
const desktop=path.join(root,"apps","desktop","src-tauri");
const hostManifest=path.join(root,"apps","desktop","managed-host","Cargo.toml");
const tauriManifest=path.join(desktop,"Cargo.toml");
const web=path.join(root,"apps","web-next");
const maxOutput=32*1024*1024;
const env={...process.env};
for(const key of Object.keys(env))if(key.startsWith("OVG_MANAGED_")||key==="TAURI_CONFIG")delete env[key];
const sha=value=>createHash("sha256").update(value).digest("hex");
const hashFile=file=>sha(readFileSync(file));
function run(exe,args,{cwd=root,extra={},capture=false,timeout=30*60_000}={}){
 const result=spawnSync(exe,args,{cwd,env:{...env,...extra},encoding:capture?"utf8":undefined,
  stdio:capture?["ignore","pipe","pipe"]:"inherit",windowsHide:true,timeout,maxBuffer:maxOutput});
 if(result.error||result.status!==0)throw Error("Command failed: "+path.basename(exe)+" "+args.slice(0,3).join(" ")+" (exit "+result.status+")"+(capture?"\n"+(result.stderr||"").slice(-3500):""));
 return result.stdout;
}
function validateProfile(value){
 if(!value||typeof value!=="object"||Array.isArray(value))throw Error("Invalid profile");
 const keys=["origin","key_id","public_key_hex","organization_id","project_id","layers","allow_edit"];
 if(Object.keys(value).some(k=>![...keys,"qa_namespace","qa_loopback"].includes(k))||keys.some(k=>!Object.hasOwn(value,k)))throw Error("Profile must contain only public pinned deployment fields");
 const uuid=v=>typeof v==="string"&&/^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(v)&&!/^0{8}-0{4}-0{4}-0{4}-0{12}$/.test(v);
 const url=new URL(value.origin);
 if(typeof value.origin!=="string"||value.origin.length>512||url.protocol!=="https:"||url.origin!==value.origin||url.port||url.username||url.password||
    typeof value.key_id!=="string"||!/^[A-Za-z0-9_.:-]{1,128}$/.test(value.key_id)||
    typeof value.public_key_hex!=="string"||!/^[0-9a-f]{64}$/.test(value.public_key_hex)||/^0+$/.test(value.public_key_hex)||
    !uuid(value.organization_id)||!uuid(value.project_id)||!Array.isArray(value.layers)||value.layers.length<1||value.layers.length>8||
    value.layers.some(v=>!uuid(v))||new Set(value.layers).size!==value.layers.length||typeof value.allow_edit!=="boolean")
    throw Error("Invalid issuer, public key or project/layers");
 if(value.qa_namespace!==undefined){
   if(typeof value.qa_namespace!=="string"||!/^[0-9a-f]{32}$/.test(value.qa_namespace)||/^0+$/.test(value.qa_namespace)||!url.hostname.endsWith(".invalid"))
     throw Error("QA requires a distinct namespace and reserved .invalid issuer");
 }else if(url.hostname.endsWith(".invalid"))throw Error("Reserved .invalid fixture must be isolated");
 if(value.qa_loopback!==undefined){
  const q=value.qa_loopback,fields=["port","ca_pem_base64","leaf_spki_sha256","browser_exe","browser_sha256"];
  if(!value.qa_namespace||!q||Object.keys(q).length!==fields.length||fields.some(k=>!Object.hasOwn(q,k))||
     !Number.isInteger(q.port)||q.port<1024||q.port>65535||
     typeof q.ca_pem_base64!=="string"||q.ca_pem_base64.length>16384||
     typeof q.leaf_spki_sha256!=="string"||Buffer.from(q.leaf_spki_sha256,"base64").length!==32||
     typeof q.browser_exe!=="string"||!path.isAbsolute(q.browser_exe)||!existsSync(q.browser_exe)||
     typeof q.browser_sha256!=="string"||hashFile(q.browser_exe)!==q.browser_sha256)throw Error("Invalid isolated QA loopback profile");
 }
 return {...value,layers:[...value.layers].sort()};
}
function profileEnvironment(p){
 return {OVG_MANAGED_SERVER_ORIGIN:p.origin,OVG_MANAGED_SERVER_KEY_ID:p.key_id,OVG_MANAGED_SERVER_PUBLIC_KEY_HEX:p.public_key_hex,
  OVG_MANAGED_ORGANIZATION_ID:p.organization_id,OVG_MANAGED_PROJECT_ID:p.project_id,OVG_MANAGED_LAYER_IDS:p.layers.join(","),
  OVG_MANAGED_ALLOW_EDIT:p.allow_edit?"1":"0",...(p.qa_namespace?{OVG_MANAGED_QA_NAMESPACE:p.qa_namespace}:{}),...(p.qa_loopback?{OVG_MANAGED_QA_LOOPBACK:JSON.stringify(p.qa_loopback)}:{})};
}
function manifestForWeb(dir){
 const rows=[];
 const visit=(folder,relative="")=>{
  for(const e of readdirSync(folder,{withFileTypes:true})){
   if(e.isSymbolicLink())throw Error("Unexpected symlink in frontend output");
   const file=path.join(folder,e.name),rel=relative+e.name;
   if(e.isDirectory())visit(file,rel+"/");
   else if(e.isFile())rows.push([rel,statSync(file).size,hashFile(file)]);
   else throw Error("Unexpected frontend output");
  }
 };
 visit(dir);
 rows.sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0);
 return {files:rows.length,bytes:rows.reduce((n,r)=>n+r[1],0),sha256:sha(JSON.stringify(rows))};
}
function safeOutput(out){
 if(!path.isAbsolute(out)||existsSync(out))throw Error("Output must be an absolute new directory");
 const parent=realpathSync(path.dirname(out)),final=path.join(parent,path.basename(out));
 const rel=path.relative(root,final);
 if(!rel.startsWith(".."+path.sep)&&rel!==".." || final===parent)throw Error("Output must be outside the repository");
 mkdirSync(final);return final;
}
function preflight(exe){
 const raw=run(exe,["--managed-package-check"],{capture:true,timeout:20000});
 const data=JSON.parse(raw.trim());
 assert.equal(data.kind,"managed-package-preflight");
 assert.equal(data.release_qualified,false);
 assert.deepEqual(data.parent,data.child);
 assert.match(data.parent.profile_fingerprint,/^[0-9a-f]{64}$/);
 return data;
}
const [profileFile,output,...flags]=process.argv.slice(2);
if(!profileFile||!path.isAbsolute(profileFile)||!output||flags.some(f=>!["--qa-smoke","--qa-online"].includes(f))||flags.length>1)throw Error("Usage: node tools/build-managed-windows.mjs ABSOLUTE_PUBLIC_PROFILE.json NEW_OUTPUT_DIRECTORY [--qa-smoke|--qa-online]");
if(process.platform!=="win32"||process.arch!=="x64")throw Error("Run on Windows x64/MSVC");
const profile=validateProfile(JSON.parse(readFileSync(profileFile,"utf8")));
const qa=!!profile.qa_namespace;
if(flags.includes("--qa-smoke")&&!qa)throw Error("UI fixture never runs with a normal profile");
if(!!profile.qa_loopback!==flags.includes("--qa-online"))throw Error("Online loopback pins are permitted only for an explicit --qa-online test build");
const fixtureDir=process.env.OVG_MANAGED_QA_TLS_FIXTURE;
if(profile.qa_loopback&&(!fixtureDir||!path.isAbsolute(fixtureDir)||!existsSync(path.join(fixtureDir,"leaf.key"))))throw Error("Disposable TLS fixture required for online QA");

if(run("git",["status","--porcelain","--untracked-files=no"],{capture:true}).trim())throw Error("Commit all intended tracked changes first; never build unknown source");
const commit=run("git",["rev-parse","HEAD"],{capture:true}).trim();
const tree=run("git",["rev-parse","HEAD^{tree}"],{capture:true}).trim();
const out=safeOutput(output);
const cargo="cargo";
env.RUSTUP_TOOLCHAIN="1.100.1";env.CARGO_BUILD_JOBS=env.CARGO_BUILD_JOBS||"1";
env.CARGO_PROFILE_DEV_DEBUG="0";env.CARGO_PROFILE_TEST_DEBUG="0";
const pin=profileEnvironment(profile);
const target=path.resolve(JSON.parse(run(cargo,["metadata","--manifest-path",hostManifest,"--no-deps","--format-version","1","--locked"],{capture:true})).target_directory);
const tauriTarget=path.resolve(JSON.parse(run(cargo,["metadata","--manifest-path",tauriManifest,"--no-deps","--format-version","1","--locked"],{capture:true})).target_directory);
assert.ok(existsSync(path.join(desktop,"Cargo.lock")),"Prepare Tauri dependency lock");
const version=run("rustc",["--version"],{capture:true}).trim();
assert.match(version,/^rustc 1\.89\.0\b/);
const lockPaths=[hostManifest.replace(/Cargo\.toml$/,"Cargo.lock"),path.join(desktop,"Cargo.lock"),path.join(root,"pnpm-lock.yaml")];
const locks=Object.fromEntries(lockPaths.map(file=>[path.relative(root,file).split(path.sep).join("/"),hashFile(file)]));
run(process.execPath,[path.join(web,"node_modules","vite","bin","vite.js"),"build"],{cwd:web,extra:{VITE_OVG_DESKTOP:"1"}});
const frontend=manifestForWeb(path.join(web,"dist"));
run(cargo,["build","--locked","--manifest-path",hostManifest,"--bin","ovg-desktop-managed-host"],{extra:pin});
const nativeBuilt=path.join(target,"debug","ovg-desktop-managed-host.exe");
const managedDir=path.join(out,"managed");mkdirSync(managedDir);
const native=path.join(managedDir,"OpenVietGIS-ManagedHost.exe");copyFileSync(nativeBuilt,native);
const sidecarHash=hashFile(native);
const identifier=qa?"cloud.openvietgis.qa.managed."+profile.qa_namespace:"cloud.openvietgis.desktop.managedcandidate";
const config={identifier,productName:qa?"OpenVietGIS Studio Managed QA":"OpenVietGIS Studio Managed Candidate",bundle:{active:false}};
const parentEnv={...pin,OVG_MANAGED_SIDECAR_SHA256:sidecarHash,TAURI_CONFIG:JSON.stringify(config)};
run(cargo,["build","--locked","--manifest-path",tauriManifest,"--features","managed-candidate","--bin","openvietgis-desktop"],{extra:parentEnv});
const studio=path.join(out,"OpenVietGIS-Studio.exe");copyFileSync(path.join(tauriTarget,"debug","openvietgis-desktop.exe"),studio);
const receipt=preflight(studio);
assert.equal(receipt.sidecar_sha256,sidecarHash);
assert.equal(receipt.parent.qa_namespace,profile.qa_namespace??null);
assert.equal(run("git",["rev-parse","HEAD"],{capture:true}).trim(),commit);
assert.equal(run("git",["status","--porcelain","--untracked-files=no"],{capture:true}).trim(),"");
for(const file of lockPaths)assert.equal(hashFile(file),locks[path.relative(root,file).split(path.sep).join("/")],"Dependency lock changed during build");
const manifest={format:1,release_qualified:false,mode:profile.qa_loopback?"online-qa":qa?"offline-qa":"managed-candidate",signing:"not-signed",installer:"portable-only",
 commit,tree,identifier,rust:version,profile,identity:receipt.parent,frontend,lockfiles:locks,
 files:{"OpenVietGIS-Studio.exe":{bytes:statSync(studio).size,sha256:hashFile(studio)},
 "managed/OpenVietGIS-ManagedHost.exe":{bytes:statSync(native).size,sha256:sidecarHash}},
 package_preflight:receipt,protocol_registration:{scope:"current-user-only",existing_handler:"refuse",commands:qa?["--managed-protocol-register-qa","--managed-protocol-unregister-qa"]:["--managed-protocol-register","--managed-protocol-unregister"]},qa_smoke:"not-run"};
const publish=()=>writeFileSync(path.join(out,"package-manifest.json"),JSON.stringify(manifest,null,2)+"\n");
publish();
if(flags.includes("--qa-smoke")){
 const messages=run(cargo,["test","--locked","--manifest-path",hostManifest,"--lib","--no-run","--message-format=json"],{extra:pin,capture:true});
 const executable=messages.split(/\r?\n/).filter(Boolean).map(line=>{try{return JSON.parse(line)}catch{return null}})
  .find(m=>m?.reason==="compiler-artifact"&&m.target?.name==="ovg_desktop_managed_host"&&m.profile?.test&&m.executable)?.executable;
 if(!executable)throw Error("QA Rust test executable missing");
 const testEnv={...pin,OVG_MANAGED_QA_RUNNER:path.join(web,"spec083-managed-package-smoke.mjs"),
  OVG_MANAGED_QA_EXE:studio,OVG_MANAGED_QA_NODE:process.execPath,OVG_MANAGED_QA_EVIDENCE:out};
 run(executable,["--exact","session::vault::tests::windows_packaged_qa_workbench_uses_pinned_native_child","--ignored","--test-threads=1","--nocapture"],{extra:testEnv,timeout:240000});
 manifest.qa_smoke="passed";
 publish();
}
if(flags.includes("--qa-online")){
 run(process.execPath,[path.join(web,"spec083-managed-online-smoke.mjs")],{extra:{OVG_MANAGED_QA_EXE:studio,OVG_MANAGED_QA_EVIDENCE:out,OVG_MANAGED_QA_TLS_FIXTURE:fixtureDir},timeout:240000});
 manifest.qa_smoke="passed";publish();
}
console.log(JSON.stringify({status:"candidate-built",out,commit,qa,identity:receipt.parent,qa_smoke:manifest.qa_smoke,release_qualified:false}));
