import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {createRequire} from 'node:module';
const repo=fileURLToPath(new URL('../../',import.meta.url));
const require=createRequire(path.join(repo,'apps/web-next/package.json'));
const postcss=createRequire(require.resolve('vite'))('postcss');
const roots=['apps/web-next/src','apps/frontend/src','apps/frontend-lab/src','packages/ui-react/src','packages/spatial-workspace/src','modules'];
const excluded=new Set(['node_modules','dist','target','.git']);
const list=d=>fs.readdirSync(path.join(repo,d),{withFileTypes:true}).flatMap(e=>e.isDirectory()&&!excluded.has(e.name)?list(d+'/'+e.name):e.isFile()&&e.name.endsWith('.css')?[d+'/'+e.name]:[]);
const properties=/^(?:color|background(?:-color|-image)?|border(?:-[a-z-]+)?|outline(?:-color)?|box-shadow|text-shadow|accent-color|caret-color|fill|stroke|scrollbar-color|text-decoration-color|--)/;
const raw=/#(?:[0-9a-f]{3}|[0-9a-f]{4}|[0-9a-f]{6}|[0-9a-f]{8})\b|\b(?:rgba?|hsla?)\(\s*\d[^()]*\)/i;
const privateAlias=/^--(?:ovg-ui-|ovg-wb-|ovg-primary(?:-|$)|ovg-surface(?:-|$)|ovg-text(?:-|$)|ovg-border(?:-|$)|q-(?:line|bg|ink|green|select)(?:-|$))/;
const files=roots.flatMap(d=>fs.existsSync(path.join(repo,d))?list(d):[]).sort();
const allow=JSON.parse(fs.readFileSync(new URL('./workbench-color-exceptions.json',import.meta.url),'utf8'));
const key=x=>JSON.stringify([x.file,x.selector,x.property,x.value]);
const allowed=new Set(allow.map(key));
const used=new Set(),violations=[];
for(const file of files){
 const root=postcss.parse(fs.readFileSync(path.join(repo,file),'utf8'),{from:file});
 root.walkDecls(d=>{
  const x={file,selector:d.parent.selector??'',property:d.prop,value:d.value};
  if(privateAlias.test(d.prop)){
   violations.push({...x,reason:'private semantic token declaration'});return;
  }
  if(!properties.test(d.prop)||!raw.test(d.value.replace(/url\([^)]*\)/gi,'')))return;
  const k=key(x);
  if(allowed.has(k)){used.add(k);return;}
  violations.push({...x,reason:'literal color outside reviewed artwork/data exceptions'});
 });
}
console.log(JSON.stringify({scannedFiles:files.length,approvedLiteralDeclarations:used.size,violations},null,2));
if(violations.length)process.exitCode=1;
