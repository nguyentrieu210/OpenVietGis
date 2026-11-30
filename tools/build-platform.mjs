import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {existsSync,mkdirSync,readFileSync,readdirSync,statSync,writeFileSync} from 'node:fs';
import {platform,arch} from 'node:os';
import {relative,resolve} from 'node:path';
const root=resolve(import.meta.dirname,'..');
const requested=process.argv[2];
if(!['web','desktop','mobile','all'].includes(requested))throw Error('Usage: node tools/build-platform.mjs <web|desktop|mobile|all>');
const run=(cmd,args,env={},cwd=root)=>{const r=spawnSync(cmd,args,{cwd,stdio:'inherit',env:{...process.env,...env}});if(r.error)throw r.error;if(r.status!==0)throw Error(`${cmd} ${args.join(' ')} failed (${r.status})`)};
const output=(cmd,args,cwd=root)=>{const r=spawnSync(cmd,args,{cwd,encoding:'utf8'});return r.status===0?r.stdout.trim():''};
const which=cmd=>spawnSync(process.platform==='win32'?'where':'which',[cmd],{encoding:'utf8'}).status===0;
run('node',['tools/generate-ui-commands.mjs','--check']);run('node',['packages/design-tokens/generate.mjs','--check']);
const sha256=file=>createHash('sha256').update(readFileSync(file)).digest('hex');
const digestPath=input=>{const abs=resolve(root,input);if(!existsSync(abs))throw Error(`Expected artifact missing: ${input}`);if(statSync(abs).isFile())return {path:input,sha256:sha256(abs)};const hash=createHash('sha256');const walk=dir=>{for(const name of readdirSync(dir).sort()){const path=resolve(dir,name),st=statSync(path),rel=relative(abs,path).replaceAll('\\','/');if(st.isDirectory())walk(path);else if(st.isFile()){hash.update(rel+'\0');hash.update(readFileSync(path))}}};walk(abs);return {path:input,sha256:hash.digest('hex')};};
const hashPaths=(inputs,predicate=()=>true)=>{const files=[];const visit=abs=>{const st=statSync(abs);if(st.isDirectory())for(const name of readdirSync(abs).sort())visit(resolve(abs,name));else if(st.isFile()){const rel=relative(root,abs).replaceAll('\\','/');if(predicate(rel))files.push([rel,abs])}};for(const input of inputs){const abs=resolve(root,input);if(existsSync(abs))visit(abs)}const hash=createHash('sha256');for(const [rel,abs] of files.sort((a,b)=>a[0].localeCompare(b[0]))){hash.update(rel+'\0');hash.update(readFileSync(abs))}return hash.digest('hex')};
const compatibility=()=>({
 coreSha256:hashPaths(['Cargo.lock','crates/ovg-core']),
 apiContractsSha256:hashPaths(['specs'],rel=>rel.includes('/contracts/')),
 desktopIpcSha256:hashPaths(['apps/web-next/src/desktop/transport.ts','apps/desktop/src-tauri/src/main.rs','apps/desktop/src-tauri/src/command_catalog.rs']),
 clientSdkSha256:hashPaths(['packages/client-sdk/package.json','packages/client-sdk/src/generated','packages/client-sdk/src/plugin-v2-contract.ts']),
 dartSdkSha256:hashPaths(['packages/dart-sdk/pubspec.yaml','packages/dart-sdk/lib']),
 designTokensSha256:sha256(resolve(root,'packages/design-tokens/tokens.json')),
 commandCatalogSha256:sha256(resolve(root,'packages/spatial-workspace/commands.json'))
});
const identity=(target,artifacts,release)=>{const pkg=JSON.parse(readFileSync(resolve(root,'package.json'),'utf8'));const commit=output('git',['rev-parse','HEAD']);const dirty=output('git',['status','--porcelain','--untracked-files=no']);const receipt={schema:4,product:'OpenVietGIS',target,release,host:{platform:platform(),arch:arch()},source:{commit,dirty:!!dirty},versions:{repository:pkg.version??'workspace',...compatibility()},artifacts:artifacts.map(digestPath),generatedAt:new Date().toISOString()};mkdirSync(resolve(root,'dist/artifact-identity'),{recursive:true});writeFileSync(resolve(root,`dist/artifact-identity/${target}.json`),JSON.stringify(receipt,null,2)+'\n');return receipt};
const web=()=>{run('pnpm',['--filter','@openvietgis/web-next','build']);const version=JSON.parse(readFileSync(resolve(root,'apps/web-next/package.json'),'utf8')).version;return identity('web',['apps/web-next/dist'],{productVersion:version,releaseClass:'deployment-assets',signing:'not-applicable'})};
const desktop=()=>{if(!which('cargo'))throw Error('Desktop build requires Cargo on the current host');if(spawnSync('cargo',['tauri','--version'],{encoding:'utf8'}).status!==0)throw Error('Desktop packaging requires cargo-tauri 2.x on the current host');const bundle=platform()==='win32'?'nsis':platform()==='darwin'?'dmg':platform()==='linux'?'deb':null;if(!bundle)throw Error(`Desktop packaging is unsupported on host ${platform()}`);run('pnpm',['--filter','@openvietgis/web-next','build'],{VITE_OVG_DESKTOP:'1'});run('cargo',['tauri','build','--ci','--bundles',bundle,'--config','tauri.package.conf.json'],{},resolve(root,'apps/desktop/src-tauri'));const cargo=readFileSync(resolve(root,'apps/desktop/src-tauri/Cargo.toml'),'utf8'),version=cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1]??'unknown';return identity(`desktop-${platform()}-${arch()}`,['apps/desktop/src-tauri/target/release/bundle'],{productVersion:version,releaseClass:'candidate',bundle,signing:'not-qualified-by-this-build'})};
const flutterMobile=()=>{if(!which('flutter'))throw Error('Mobile build requires Flutter on the current host');const target=process.env.OVG_MOBILE_TARGET??(platform()==='darwin'?'ios':'android');if(target==='ios'&&platform()!=='darwin')throw Error('iOS artifacts require a macOS host');if(!['ios','android'].includes(target))throw Error('OVG_MOBILE_TARGET must be android or ios');const cwd=resolve(root,'apps/mobile-flutter');const fr=args=>run('flutter',args,{},cwd);fr(['pub','get']);fr(['build',target==='ios'?'ios':'apk','--debug',...(target==='ios'?['--no-codesign']:[])]);const artifact=target==='ios'?'apps/mobile-flutter/build/ios/iphoneos/Runner.app':'apps/mobile-flutter/build/app/outputs/flutter-apk/app-debug.apk';const pubspec=readFileSync(resolve(root,'apps/mobile-flutter/pubspec.yaml'),'utf8'),version=pubspec.match(/^version:\s*(\S+)/m)?.[1]??'unknown';return identity(`mobile-${target}-${arch()}`,[artifact],{productVersion:version,releaseClass:'debug',signing:target==='ios'?'disabled':'debug-key'})};
const runners={web,desktop,mobile:flutterMobile};
if(requested!=='all'){runners[requested]();}else{
 const results=[];let failed=false;
 for(const target of ['web','desktop','mobile']){try{const receipt=runners[target]();results.push({target,status:'passed',receipt:receipt.target})}catch(error){failed=true;results.push({target,status:'failed',error:error instanceof Error?error.message:String(error)})}}
 mkdirSync(resolve(root,'dist/artifact-identity'),{recursive:true});writeFileSync(resolve(root,'dist/artifact-identity/build-all.json'),JSON.stringify({schema:1,source:output('git',['rev-parse','HEAD']),results},null,2)+'\n');
 for(const result of results)console.log(`[${result.status.toUpperCase()}] ${result.target}${result.error?`: ${result.error}`:''}`);
 if(failed)throw Error('One or more platform builds failed; see dist/artifact-identity/build-all.json');
}