// SPEC078 shared capability registry -> bilingual README tables.
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=fileURLToPath(new URL('../',import.meta.url));
const read=p=>fs.readFileSync(path.join(root,p),'utf8').replace(/\r\n/g,'\n');
const content=JSON.parse(read('apps/frontend/src/public-site/content.json'));
const check=process.argv.includes('--check');

function validateCapabilityEvidence(evidence) {
 if (!/^[a-z][a-z\d+.-]*:\/\//i.test(evidence)) {
  if (!fs.existsSync(path.join(root,evidence))) throw new Error('Missing capability evidence '+evidence);
  return;
 }

 const archive=/^https:\/\/github\.com\/nguyentrieu210\/OpenVietGis\/(tree|blob)\/([a-f0-9]{40})\/([a-zA-Z0-9_.-]+(?:\/[a-zA-Z0-9_.-]+)*)(\/?)$/.exec(evidence);
 if (!archive) throw new Error('Expected an immutable OpenVietGIS archive URL: '+evidence);
 const [,kind,commit,archivePath,trailingSlash]=archive;
 if (archivePath.split('/').some(segment=>segment==='.'||segment==='..') || (kind==='blob'&&trailingSlash)) {
  throw new Error('Invalid path in OpenVietGIS archive URL: '+evidence);
 }

 const expectedType=kind==='blob'?'blob':'tree';
 const result=spawnSync('git',['--no-replace-objects','cat-file','--batch-check=%(objecttype)'],{
  cwd:root,
  encoding:'utf8',
  env:{...process.env,GIT_NO_LAZY_FETCH:'1'},
  input:`${commit}\n${commit}:${archivePath}\n`,
 });
 if (result.error || result.status!==0) throw new Error('Git could not check archived capability evidence: '+evidence);
 const [commitType,actualType]=result.stdout.trim().split(/\r?\n/);
 if (commitType!=='commit'||actualType!==expectedType) {
  throw new Error(`Expected a local Git commit with an archived ${expectedType} at ${evidence}`);
 }
}

for (const capability of content.capabilities) validateCapabilityEvidence(capability.evidence);
for(const lang of ['en','vi']){
 const file=lang==='en'?'README.md':'README.vi.md',original=read(file);
 const table=['<!-- spec078:capabilities:start -->','| '+(lang==='en'?'Capability | Scope | Evidence':'Tính năng | Phạm vi | Tài liệu')+' |','| --- | --- | --- |',...content.capabilities.map(c=>{
 return '| '+c.title[lang]+' | '+c.summary[lang]+' | [SPEC]('+c.evidence+') |';
 }),'<!-- spec078:capabilities:end -->'].join('\n');
 const pattern=/<!-- spec078:capabilities:start -->[\s\S]*?<!-- spec078:capabilities:end -->/;
 if(!pattern.test(original))throw new Error('Missing generated block '+file);
 const next=original.replace(pattern,table);
 if(check&&next!==original)throw new Error('Outdated generated table '+file);
 if(!check)fs.writeFileSync(path.join(root,file),next);
 for(const match of next.matchAll(/\]\((?!https?:|#|mailto:)([^)]+)\)/g)){
  const rel=match[1].split('#')[0];
  if(rel&&!fs.existsSync(path.join(root,rel)))throw new Error('Broken link '+file+': '+rel);
 }
}
console.log('PASS bilingual README capability tables and local links');
