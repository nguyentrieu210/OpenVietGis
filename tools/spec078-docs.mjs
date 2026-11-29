// SPEC078 shared capability registry -> bilingual README tables.
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
const root=fileURLToPath(new URL('../',import.meta.url));
const read=p=>fs.readFileSync(path.join(root,p),'utf8').replace(/\r\n/g,'\n');
const content=JSON.parse(read('apps/web-next/src/public-site/content.json'));
const check=process.argv.includes('--check');
for(const lang of ['en','vi']){
 const file=lang==='en'?'README.md':'README.vi.md',original=read(file);
 const table=['<!-- spec078:capabilities:start -->','| '+(lang==='en'?'Capability | Scope | Evidence':'Tính năng | Phạm vi | Tài liệu')+' |','| --- | --- | --- |',...content.capabilities.map(c=>{
 if(!fs.existsSync(path.join(root,c.evidence)))throw new Error('Missing capability evidence '+c.evidence);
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
