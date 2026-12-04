// SPEC 084: extract numeric foundations from the installed, pinned Arco package.
import {createRequire} from "node:module";
import {readFileSync, writeFileSync} from "node:fs";
import {dirname, join} from "node:path";
import {fileURLToPath} from "node:url";

const here=dirname(fileURLToPath(import.meta.url));
const {density}=JSON.parse(readFileSync(join(here,"tokens.json"),"utf8"));
const require=createRequire(join(here,"../ui-react/package.json"));
const pkg=dirname(require.resolve("@arco-design/web-react/package.json"));
const manifest=JSON.parse(readFileSync(join(pkg,"package.json"),"utf8"));
const global=readFileSync(join(pkg,"es/style/theme/global.less"),"utf8");
const defaults=readFileSync(join(pkg,"es/style/theme/default.less"),"utf8");
const css=readFileSync(join(pkg,"dist/css/arco.css"),"utf8");
const variables={};
for(const m of (global+"\n"+defaults).matchAll(/^@([\w-]+):\s*([^;\r\n]+);/gm))variables[m[1]]=m[2].trim();
const numeric=(pattern)=>Object.fromEntries(Object.entries(variables).filter(([k,v])=>pattern.test(k)&&!v.startsWith("@")));
const resolve=(name)=>{const v=variables[name];if(v===undefined)throw Error("Missing upstream token "+name);return v.startsWith("@")?resolve(v.slice(1)):v;};
const modes={light:{},dark:{}};
for(const m of css.matchAll(/^body(\[arco-theme=['"]dark['"]\])?\s*\{([^}]+)\}/gm)){
 const mode=m[1]?"dark":"light";
 for(const v of m[2].matchAll(/--([\w-]+):\s*([^;]+);/g))modes[mode][v[1]]=v[2].trim();
}
const palettes={light:{},dark:{}};
for(const mode of Object.keys(modes)){
 for(const [k,v] of Object.entries(modes[mode])){
  const m=k.match(/^([a-z]+)-([1-9]|10)$/);if(!m||!(/^\d+,\s*\d+,\s*\d+$/.test(v)))continue;
  (palettes[mode][m[1]]??={})[m[2]]="#"+v.split(",").map(n=>Number(n).toString(16).padStart(2,"0")).join("").toUpperCase();
 }
 if(!palettes[mode].arcoblue?.["6"])throw Error("Arco blue ramp missing: "+mode);
}
const snapshot={
 source:{package:manifest.name,version:manifest.version,license:manifest.license,files:["es/style/theme/default.less","es/style/theme/global.less","dist/css/arco.css"]},
 typography:{fontFamily:resolve("font-family"),codeFamily:resolve("code-family"),lineHeight:resolve("line-height-base"),...numeric(/^font-(size|weight)-/)},
 spacing:numeric(/^spacing-/),size:numeric(/^size-(none|\d+)$/),controls:Object.fromEntries(["mini","small","default","large"].map(n=>[n,resolve("size-"+n)])),
 radius:numeric(/^border-radius-/),border:numeric(/^border-(none|\d+)$/),motion:numeric(/^transition-duration-/),shadows:numeric(/^shadow/),palettes,
 semantic:Object.fromEntries(Object.entries(modes).map(([m,vs])=>[m,Object.fromEntries(Object.entries(vs).filter(([k])=>/^color-(text|bg|fill|border)/.test(k)))]))
};
const tokens=Object.assign({},snapshot.spacing,snapshot.size,snapshot.typography,snapshot.radius,snapshot.border,snapshot.motion,snapshot.shadows);
delete tokens.fontFamily;delete tokens.codeFamily;delete tokens.lineHeight;
const generated=["/* Generated from "+manifest.name+"@"+manifest.version+"; do not edit. */",".ovg-arco-theme {",...Object.entries(tokens).map(([k,v])=>"  --ovg-arco-"+k+": "+v+";"),
"  --ovg-ui-type-font-family: "+snapshot.typography.fontFamily+";",
"  --ovg-ui-type-mono-family: "+snapshot.typography.codeFamily+",monospace;",
"  --ovg-ui-type-body: var(--ovg-arco-font-size-body-3);",
"  --ovg-ui-type-sm: var(--ovg-arco-font-size-body-2);",
"  --ovg-ui-type-xs: var(--ovg-arco-font-size-body-1);",
"  --ovg-ui-type-heading: var(--ovg-arco-font-size-title-1);",
"  --ovg-ui-surface: var(--color-bg-2);",
"  --ovg-ui-panel: var(--color-fill-1);",
"  --ovg-ui-ink: var(--color-text-1);",
"  --ovg-ui-muted: var(--color-text-2);",
"  --ovg-ui-line: var(--color-border);",
"  --ovg-ui-line-strong: var(--color-border-4);",
"  --ovg-ui-primary: rgb(var(--primary-6));",
"  --ovg-ui-on-primary: #fff;",
"  --ovg-ui-focus: rgb(var(--primary-6));",
"  --ovg-ui-danger: rgb(var(--danger-7));",
"  --ovg-ui-warning: rgb(var(--warning-8));",
"  --ovg-ui-success: rgb(var(--success-8));",
"  --ovg-ui-radius: var(--border-radius-medium);",
"  --ovg-ui-radius-ui: var(--border-radius-medium);",
"  --ovg-ui-radius-sm: var(--border-radius-small);",
"  --ovg-ui-radius-md: var(--border-radius-medium);",
"  --ovg-ui-radius-lg: var(--border-radius-large);",
"  --ovg-ui-control-height: "+snapshot.controls.default+";",
"  --ovg-ui-field-gap: var(--ovg-arco-spacing-3);",
"  --ovg-ui-gap: var(--ovg-arco-spacing-4);",
"  --ovg-ui-inset: var(--ovg-arco-spacing-7);",
"  --ovg-ui-section-gap: var(--ovg-arco-spacing-7);",
"  --ovg-ui-toolbar-gap: var(--ovg-arco-spacing-2);",
"  --ovg-ui-touch-target: 48px;",
"  --ovg-ui-motion-fast: var(--ovg-arco-transition-duration-1);",
"  --ovg-ui-motion-normal: var(--ovg-arco-transition-duration-2);",
"  --ovg-ui-motion-slow: var(--ovg-arco-transition-duration-3);",
"  --ovg-ui-motion-reduced: 0ms;",
"}",
"body.ovg-arco-theme[arco-theme='dark'],body[arco-theme='dark'] .ovg-arco-theme { --ovg-ui-on-primary: rgb(var(--gray-1)); }",
// A nested Arco surface has its own compact defaults. Apply an explicitly
// selected host density on every such surface, including the public shell.
...["comfortable","touch"].flatMap(mode=>[
 ":root[data-ovg-density="+mode+"] .ovg-arco-theme {",
 ...Object.entries(density[mode]).map(([key,token])=>"  --ovg-ui-"+key+": "+token.$value.value+token.$value.unit+";"),
 "}",
]),
"@media(prefers-reduced-motion:reduce){.ovg-arco-theme{--ovg-ui-motion-fast:0ms;--ovg-ui-motion-normal:0ms;--ovg-ui-motion-slow:0ms;}}",
""].join("\n");
const files={"arco-foundations.json":JSON.stringify(snapshot,null,2)+"\n","arco-foundations.css":generated};
for(const [name,content] of Object.entries(files)){
 const path=join(here,"generated",name);
 if(process.argv.includes("--check")){if(readFileSync(path,"utf8").replace(/\r\n/g,"\n")!==content)throw Error(name+" is stale");}
 else writeFileSync(path,content);
}
console.log("Arco "+manifest.version+" foundations "+(process.argv.includes("--check")?"verified":"generated")+".");
