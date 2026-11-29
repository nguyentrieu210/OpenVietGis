import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {mkdirSync,readFileSync,writeFileSync} from 'node:fs';
import {platform,arch} from 'node:os';
import {resolve} from 'node:path';
const root=resolve(import.meta.dirname,'..');
const requested=process.argv[2];
if(!['web','desktop','mobile','all'].includes(requested))throw Error('Usage: node tools/build-platform.mjs <web|desktop|mobile|all>');
const run=(cmd,args,env={})=>{const r=spawnSync(cmd,args,{cwd:root,stdio:'inherit',env:{...process.env,...env}});if(r.error)throw r.error;if(r.status!==0)throw Error(`${cmd} failed (${r.status})`)};
const output=(cmd,args)=>{const r=spawnSync(cmd,args,{cwd:root,encoding:'utf8'});return r.status===0?r.stdout.trim():''};
const which=cmd=>spawnSync(process.platform==='win32'?'where':'which',[cmd],{encoding:'utf8'}).status===0;
const sha256=file=>createHash('sha256').update(readFileSync(resolve(root,file))).digest('hex');
const identity=target=>{const pkg=JSON.parse(readFileSync(resolve(root,'package.json'),'utf8'));const commit=output('git',['rev-parse','HEAD']);const dirty=output('git',['status','--porcelain','--untracked-files=no']);const receipt={schema:1,product:'OpenVietGIS',target,host:{platform:platform(),arch:arch()},source:{commit,dirty:!!dirty},versions:{repository:pkg.version??'workspace',designTokensSha256:sha256('packages/design-tokens/tokens.json')},generatedAt:new Date().toISOString()};mkdirSync(resolve(root,'dist/artifact-identity'),{recursive:true});writeFileSync(resolve(root,`dist/artifact-identity/${target}.json`),JSON.stringify(receipt,null,2)+'\n');return receipt};
const web=()=>{run('pnpm',['--filter','@openvietgis/web-next','build']);identity('web')};
const desktop=()=>{if(!which('cargo'))throw Error('Desktop build requires Cargo on the current host');run('pnpm',['--filter','@openvietgis/web-next','build'],{VITE_OVG_DESKTOP:'1'});run('cargo',['build','--locked','--manifest-path','apps/desktop/src-tauri/Cargo.toml']);identity(`desktop-${platform()}-${arch()}`)};
// Flutter needs its package cwd; keep execution explicit instead of pretending an unsupported host succeeded.
const flutterMobile=()=>{if(!which('flutter'))throw Error('Mobile build requires Flutter on the current host');const target=process.env.OVG_MOBILE_TARGET??(platform()==='darwin'?'ios':'android');if(target==='ios'&&platform()!=='darwin')throw Error('iOS artifacts require a macOS host');if(!['ios','android'].includes(target))throw Error('OVG_MOBILE_TARGET must be android or ios');const cwd=resolve(root,'apps/mobile-flutter');const fr=(args)=>{const r=spawnSync('flutter',args,{cwd,stdio:'inherit',env:process.env});if(r.error)throw r.error;if(r.status!==0)throw Error(`flutter ${args.join(' ')} failed (${r.status})`)};fr(['pub','get']);fr(['build',target==='ios'?'ios':'apk','--debug',...(target==='ios'?['--no-codesign']:[])]);identity(`mobile-${target}-${arch()}`)};
if(requested==='web')web();else if(requested==='desktop')desktop();else if(requested==='mobile')flutterMobile();else{web();desktop();flutterMobile()}
