import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {cpSync,existsSync,mkdtempSync,mkdirSync,readFileSync,readdirSync,rmSync,statSync,writeFileSync} from 'node:fs';
import {platform,arch,tmpdir} from 'node:os';
import {relative,resolve} from 'node:path';
const root=resolve(import.meta.dirname,'..');
const requested=process.argv[2];
if(!['web','desktop','mobile','all'].includes(requested))throw Error('Usage: node tools/build-platform.mjs <web|desktop|mobile|all>');
const run=(cmd,args,env={},cwd=root)=>{
 const pnpmEntry=process.env.npm_execpath;
 const usePnpmEntry=cmd==='pnpm'&&/[/\\]pnpm\.[cm]?js$/.test(pnpmEntry??'');
 const executable=usePnpmEntry?process.execPath:cmd;
 const commandArgs=usePnpmEntry?[pnpmEntry,...args]:args;
 const r=spawnSync(executable,commandArgs,{cwd,stdio:'inherit',env:{...process.env,...env}});
 if(r.error)throw r.error;
 if(r.status!==0)throw Error(`${cmd} ${args.join(' ')} failed (${r.status})`);
};
const output=(cmd,args,cwd=root,env={})=>{const r=spawnSync(cmd,args,{cwd,encoding:'utf8',env:{...process.env,...env}});return r.status===0?r.stdout.trim():''};
const which=cmd=>spawnSync(process.platform==='win32'?'where':'which',[cmd],{encoding:'utf8'}).status===0;
run('node',['tools/generate-ui-commands.mjs','--check']);run('node',['packages/design-tokens/generate.mjs','--check']);
const sha256=file=>createHash('sha256').update(readFileSync(file)).digest('hex');
const digestPath=input=>{const abs=resolve(root,input);if(!existsSync(abs))throw Error(`Expected artifact missing: ${input}`);if(statSync(abs).isFile())return {path:input,sha256:sha256(abs)};const hash=createHash('sha256');const walk=dir=>{for(const name of readdirSync(dir).sort()){const path=resolve(dir,name),st=statSync(path),rel=relative(abs,path).replaceAll('\\','/');if(st.isDirectory())walk(path);else if(st.isFile()){hash.update(rel+'\0');hash.update(readFileSync(path))}}};walk(abs);return {path:input,sha256:hash.digest('hex')};};
const hashPaths=(inputs,predicate=()=>true)=>{const files=[];const visit=abs=>{const st=statSync(abs);if(st.isDirectory()){if(["target","node_modules",".git",".dart_tool","build"].includes(abs.split(/[\\/]/).at(-1)))return;for(const name of readdirSync(abs).sort())visit(resolve(abs,name));}else if(st.isFile()){const rel=relative(root,abs).replaceAll('\\','/');if(predicate(rel))files.push([rel,abs])}};for(const input of inputs){const abs=resolve(root,input);if(existsSync(abs))visit(abs)}const hash=createHash('sha256');for(const [rel,abs] of files.sort((a,b)=>a[0].localeCompare(b[0]))){hash.update(rel+'\0');hash.update(readFileSync(abs))}return hash.digest('hex')};
const compatibility=()=>({
 coreSha256:hashPaths(['Cargo.toml','Cargo.lock','crates'],rel=>!/(^|\/)(target|\.git)(\/|$)/.test(rel)&&(/\.(rs|toml|sql|wasm)$/.test(rel)||rel==='Cargo.lock')),
 apiContractsSha256:hashPaths(['contracts']),
 desktopIpcSha256:hashPaths(['apps/frontend/src/platform/desktop.ts','apps/desktop/src-tauri/src','apps/desktop/src-tauri/capabilities']),
 clientSdkSha256:hashPaths(['packages/client-sdk/package.json','packages/client-sdk/src']),
 dartSdkSha256:hashPaths(['packages/dart-sdk/pubspec.yaml','packages/dart-sdk/lib']),
 designTokensSha256:sha256(resolve(root,'packages/design-tokens/tokens.json')),
 commandCatalogSha256:sha256(resolve(root,'packages/spatial-workspace/commands.json'))
});
const identity=(target,artifacts,release)=>{const pkg=JSON.parse(readFileSync(resolve(root,'package.json'),'utf8'));const commit=output('git',['rev-parse','HEAD']);const dirty=output('git',['status','--porcelain','--untracked-files=no']);const receipt={schema:4,product:'OpenVietGIS',target,release,host:{platform:platform(),arch:arch()},source:{commit,dirty:!!dirty},versions:{repository:pkg.version??'workspace',...compatibility()},artifacts:artifacts.map(digestPath),generatedAt:new Date().toISOString()};mkdirSync(resolve(root,'dist/artifact-identity'),{recursive:true});writeFileSync(resolve(root,`dist/artifact-identity/${target}.json`),JSON.stringify(receipt,null,2)+'\n');return receipt};
const web=()=>{run('pnpm',['--filter','@openvietgis/frontend','build'],{VITE_OVG_DESKTOP:'0'});const version=JSON.parse(readFileSync(resolve(root,'apps/frontend/package.json'),'utf8')).version;const dest='dist/web';rmSync(resolve(root,dest),{recursive:true,force:true});cpSync(resolve(root,'apps/frontend/dist'),resolve(root,dest),{recursive:true});return identity('web',[dest],{productVersion:version,releaseClass:'deployment-assets',signing:'not-applicable'})};
const desktop=()=>{
 const tauriDir=resolve(root,'apps/desktop/src-tauri');
 const env={RUSTUP_TOOLCHAIN:'1.100.1'};
 if(!which('cargo'))throw Error('Desktop build requires Cargo on the current host');
 if(spawnSync('cargo',['tauri','--version'],{encoding:'utf8',env:{...process.env,...env}}).status!==0)throw Error('Desktop packaging requires cargo-tauri 2.x on the current host');
 const bundle=platform()==='win32'?'nsis':platform()==='darwin'?'dmg':platform()==='linux'?'deb':null;
 if(!bundle)throw Error(`Desktop packaging is unsupported on host ${platform()}`);
 const nativeWebGpu=process.env.VITE_OVG_NATIVE_WEBGPU==='1';
 // Opt-in GPU candidate profile, by existing cargo feature name. native-cubecl also links native-ogr (host GDAL/PROJ).
 const features=(process.env.OVG_DESKTOP_FEATURES??'').split(/[\s,]+/).filter(Boolean);
 const unknown=features.filter(name=>!['native-vello','native-cubecl','native-ogr'].includes(name));
 if(unknown.length)throw Error(`Unsupported OVG_DESKTOP_FEATURES: ${unknown.join(', ')}`);
 const configs=['--config','tauri.package.conf.json'];
 if(features.length)configs.push('--features',features.join(','));
 if(nativeWebGpu)configs.push('--config','tauri.native-webgpu.conf.json');
 run('pnpm',['--filter','@openvietgis/frontend','build'],{VITE_OVG_DESKTOP:'1',VITE_OVG_NATIVE_WEBGPU:nativeWebGpu?'1':'0'});
 run('cargo',['tauri','icon',resolve(root,'apps/frontend/public/brand/ovg-desktop-icon-512.png'),'--output',resolve(tauriDir,'icons')],env,tauriDir);
 run('cargo',['tauri','build','--ci','--bundles',bundle,...configs],env,tauriDir);
 const cargo=readFileSync(resolve(tauriDir,'Cargo.toml'),'utf8');
 const version=cargo.match(/^version\s*=\s*"([^"]+)"/m)?.[1]??'unknown';
 const metadata=JSON.parse(output('cargo',['metadata','--no-deps','--format-version','1'],tauriDir,env));
 const source=resolve(metadata.target_directory,'release','bundle',bundle);
 const dest=`dist/desktop/${platform()}-${arch()}`;
 rmSync(resolve(root,dest),{recursive:true,force:true});
 cpSync(source,resolve(root,dest),{recursive:true});
 return identity(`desktop-${platform()}-${arch()}`,[dest],{productVersion:version,releaseClass:'candidate',bundle,signing:'not-qualified-by-this-build',nativeWebGpu,cargoFeatures:features});
};
const flutterMobile=()=>{
 const target=process.env.OVG_MOBILE_TARGET??(platform()==='darwin'?'ios':'android');
 if(!['ios','android'].includes(target))throw Error('OVG_MOBILE_TARGET must be android or ios');
 if(target==='ios'&&platform()!=='darwin')throw Error('iOS artifacts require a macOS host');
 for(const cmd of ['flutter','cargo','flutter_rust_bridge_codegen','cargo-expand'])if(!which(cmd))throw Error(`Mobile build requires ${cmd} on the current host`);
 if(!/\b2\.11\.1\b/.test(output('flutter_rust_bridge_codegen',['--version'])))throw Error('Mobile build requires flutter_rust_bridge_codegen 2.11.1');
 if(!/Flutter 3\.50\.0\b/.test(output('flutter',['--version'])))throw Error('Mobile build requires Flutter 3.50.0');
 const temp=mkdtempSync(resolve(tmpdir(),'ovg-mobile-build-'));const host=resolve(temp,'openvietgis_mobile');
 const env={RUSTUP_TOOLCHAIN:'1.100.1'};
 try{
  run('flutter_rust_bridge_codegen',['create','openvietgis_mobile','--org','org.openvietgis'],env,temp);
  const source=resolve(root,'apps/mobile-flutter');const vendor=resolve(host,'vendor');mkdirSync(vendor,{recursive:true});
  for(const [from,to] of [['dart-sdk','openvietgis_sdk'],['ui-flutter','openvietgis_ui'],['flutter-plugin-sdk','flutter-plugin-sdk'],['design-tokens','design-tokens']])cpSync(resolve(root,'packages',from),resolve(vendor,to),{recursive:true});
  const spec=readFileSync(resolve(source,'pubspec.yaml'),'utf8');
  writeFileSync(resolve(host,'pubspec.yaml'),spec);cpSync(resolve(source,'lib'),resolve(host,'lib'),{recursive:true});
  // Replace only generated example tests, not checked-in product tests.
  rmSync(resolve(host,'test'),{recursive:true,force:true});cpSync(resolve(source,'test'),resolve(host,'test'),{recursive:true});
  const mobileBuild=(...args)=>run('cargo',['run','--quiet','--locked','--manifest-path',resolve(root,'infra/mobile/build-tools/Cargo.toml'),'--',...args],env,host);
  mobileBuild('vendor-pubspec',host);
  mobileBuild('prepare',root,host);
  mobileBuild('media-provider',root,host);
  mobileBuild('local-tiles',host);
  if(target==='ios')mobileBuild('ios',host);
  const fr=args=>run('flutter',args,env,host);fr(['pub','get']);run('flutter_rust_bridge_codegen',['generate'],env,host);
  if(target==='android'){
   const patch=resolve(temp,platform()==='win32'?'android-template.exe':'android-template');
   run('rustc',['--edition=2021',resolve(root,'infra/mobile/android_template.rs'),'-o',patch],env,host);
   run(patch,['compile-sdk','rust_builder/android/build.gradle'],env,host);
   run(patch,['arm64','android/app/build.gradle.kts'],env,host);
   run(patch,['survey-permissions','android/app/src/main/AndroidManifest.xml'],env,host);
   run(patch,['cargokit','rust_builder/cargokit/gradle/plugin.gradle'],env,host);
  }
  fr(['analyze','lib','test']);fr(['test']);fr(['build',target==='ios'?'ios':'apk','--debug',...(target==='ios'?['--no-codesign']:['--target-platform','android-arm64'])]);
  const artifact=target==='ios'?'Runner.app':'app-debug.apk';const from=resolve(host,target==='ios'?'build/ios/iphoneos/Runner.app':'build/app/outputs/flutter-apk/app-debug.apk');
  const dest=`dist/mobile/${target}/${artifact}`;mkdirSync(resolve(root,`dist/mobile/${target}`),{recursive:true});rmSync(resolve(root,dest),{force:true,recursive:true});cpSync(from,resolve(root,dest),{recursive:true});
  return identity(`mobile-${target}-arm64`,[dest],{productVersion:spec.match(/^version:\s*(\S+)/m)?.[1]??'unknown',releaseClass:'debug',signing:target==='ios'?'disabled':'debug-key'});
 }finally{rmSync(temp,{recursive:true,force:true});}
};
const runners={web,desktop,mobile:flutterMobile};
if(requested!=='all'){runners[requested]();}else{
 const results=[];let failed=false;
 for(const target of ['web','desktop','mobile']){try{const receipt=runners[target]();results.push({target,status:'passed',receipt:receipt.target})}catch(error){failed=true;results.push({target,status:'failed',error:error instanceof Error?error.message:String(error)})}}
 mkdirSync(resolve(root,'dist/artifact-identity'),{recursive:true});writeFileSync(resolve(root,'dist/artifact-identity/build-all.json'),JSON.stringify({schema:1,source:output('git',['rev-parse','HEAD']),results},null,2)+'\n');
 for(const result of results)console.log(`[${result.status.toUpperCase()}] ${result.target}${result.error?`: ${result.error}`:''}`);
 if(failed)throw Error('One or more platform builds failed; see dist/artifact-identity/build-all.json');
}
