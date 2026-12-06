import type {StudioRow} from "../studio-contract";
type Ramp={gradFrom:string;gradTo:string;gradBreaks:number[];gradField:string;gradColors?:Record<string,string>};
// Spec 056 đợt 2 + SPEC 093: graduated ("theo khoảng") symbology like QGIS — equal, quantile, Jenks, standard deviation or pretty classes; colour ramp from→to.
export const numeric=(x:unknown)=>{if(typeof x!=="number"&&(typeof x!=="string"||!/^[-+]?\d+(?:[.,]\d+)?$/.test(x.trim())))return null;const n=typeof x==="number"?x:Number(x.trim().replace(",","."));return Number.isFinite(n)?n:null};
export const GRAD_MODES={quantile:"Phân vị (số đối tượng đều)",equal:"Khoảng đều",jenks:"Ngắt tự nhiên (Jenks)",stddev:"Độ lệch chuẩn",pretty:"Số tròn (pretty)"} as const;
export type GradMode=keyof typeof GRAD_MODES;
export const isGradMode=(x:unknown):x is GradMode=>typeof x==="string"&&Object.hasOwn(GRAD_MODES,x);
// Jenks is O(k·n²): classify an evenly spaced sample that keeps min and max (QGIS samples too).
const JENKS_SAMPLE=1000;
export function computeBreaks(values:readonly number[],classes:number,mode:GradMode):number[]{const v=values.filter(Number.isFinite).slice().sort((a,b)=>a-b);if(!v.length)return [];const lo=v[0]!,hi=v[v.length-1]!;if(lo===hi)return [lo,hi];const k=Number.isFinite(classes)?Math.max(2,Math.min(9,Math.round(classes))):5;const edges=mode==="equal"?Array.from({length:k+1},(_,i)=>lo+(hi-lo)*i/k):mode==="jenks"?jenks(v.length>JENKS_SAMPLE?Array.from({length:JENKS_SAMPLE},(_,i)=>v[Math.round(i*(v.length-1)/(JENKS_SAMPLE-1))]!):v,k):mode==="stddev"?stddev(v,k):mode==="pretty"?pretty(lo,hi,k):Array.from({length:k+1},(_,i)=>v[Math.min(v.length-1,Math.round((v.length-1)*i/k))]!);return edges.filter((x,i)=>i===0||x>edges[i-1]!)}
/** Fisher–Jenks natural breaks on sorted values; each break is the upper bound of its class. */
function jenks(data:readonly number[],k:number):number[]{
 const n=data.length;if(n<=k)return [...data];
 const lower=Array.from({length:n+1},()=>new Array<number>(k+1).fill(0)),cost=Array.from({length:n+1},(_,i)=>new Array<number>(k+1).fill(i>1?Infinity:0));
 for(let j=1;j<=k;j++)lower[1]![j]=1;
 for(let l=2;l<=n;l++){
  let s1=0,s2=0,w=0,variance=0;
  for(let m=1;m<=l;m++){const i3=l-m+1,x=data[i3-1]!;s1+=x;s2+=x*x;w++;variance=s2-s1*s1/w;const i4=i3-1;
   if(i4)for(let j=2;j<=k;j++)if(cost[l]![j]!>=variance+cost[i4]![j-1]!){lower[l]![j]=i3;cost[l]![j]=variance+cost[i4]![j-1]!}}
  lower[l]![1]=1;cost[l]![1]=variance;
 }
 const out=new Array<number>(k+1);out[0]=data[0]!;out[k]=data[n-1]!;
 for(let j=k,at=n;j>=2;j--){const id=lower[at]![j]!-2;out[j-1]=data[Math.max(0,id)]!;at=lower[at]![j]!-1}
 return out;
}
/** Breaks at mean + i·s·σ, using the smallest s in a fixed ladder that gives at most k classes. */
function stddev(v:readonly number[],k:number):number[]{
 const lo=v[0]!,hi=v[v.length-1]!,mean=v.reduce((a,b)=>a+b,0)/v.length,sd=Math.sqrt(v.reduce((a,b)=>a+(b-mean)**2,0)/v.length);
 if(!(sd>0))return [lo,hi];
 for(const s of [.25,.5,1,2,3,5,10]){const step=sd*s,first=Math.floor((lo-mean)/step)+1,last=Math.ceil((hi-mean)/step)-1;if(last-first+2>k)continue;
  return [lo,...Array.from({length:Math.max(0,last-first+1)},(_,i)=>mean+(first+i)*step),hi]}
 return [lo,hi];
}
/** R-style pretty breaks: a 1/2/5×10ⁿ step covering [lo, hi] in at most k classes. */
function pretty(lo:number,hi:number,k:number):number[]{
 const unit=10**Math.floor(Math.log10((hi-lo)/k));
 for(let i=0;i<12;i++){
  const step=[1,2,5][i%3]!*unit*10**Math.floor(i/3),a=Math.floor(lo/step),b=Math.ceil(hi/step);
  if(b-a>k)continue;const digits=Math.min(15,Math.max(0,-Math.floor(Math.log10(step))+1));
  return Array.from({length:b-a+1},(_,j)=>Number(((a+j)*step).toFixed(digits)));
 }
 return [lo,hi];
}
const mix=(a:string,b:string,t:number)=>"#"+[1,3,5].map(i=>Math.round(parseInt(a.slice(i,i+2),16)*(1-t)+parseInt(b.slice(i,i+2),16)*t).toString(16).padStart(2,"0")).join("");
export const NO_VALUE_COLOR="#bdbdbd";
// Values outside the breaks (rows loaded or edited after Apply) clamp to the first/last class; only non-numbers get -1.
export function gradClassIndex(x:unknown,breaks:readonly number[]){const n=numeric(x);if(n===null||!validBreaks(breaks))return -1;for(let i=1;i<breaks.length;i++)if(n<=breaks[i]!)return i-1;return breaks.length-2}
export function gradColor(i:number,view:Ramp){const k=view.gradBreaks.length-1;if(i<0||i>=k)return NO_VALUE_COLOR;const color=view.gradColors?.[String(i)];return color&&/^#[0-9a-f]{6}$/i.test(color)?color:mix(view.gradFrom,view.gradTo,k===1?1:i/(k-1))}
export function cleanGradColors(value:unknown,breaks:readonly number[]):Record<string,string>{
 const out:Record<string,string>={};if(!value||typeof value!=="object"||!validBreaks(breaks))return out;
 for(let i=0;i<breaks.length-1;i++){const c=(value as Record<string,unknown>)[String(i)];if(typeof c==="string"&&/^#[0-9a-f]{6}$/i.test(c))out[String(i)]=c.toLowerCase()}return out;
}
// Use round-trip numeric precision: two nearby breaks must not share the same legend key.
const fmt=(x:number)=>String(x).replace(".",",");
export function gradLegend(rows:StudioRow[],view:Ramp){const b=view.gradBreaks,counts=new Array(Math.max(0,b.length-1)).fill(0);let none=0;for(const r of rows){const i=gradClassIndex(r.feature.attributes[view.gradField],b);if(i<0)none++;else counts[i]++}const out=counts.map((count,i)=>({key:fmt(b[i]!)+" – "+fmt(b[i+1]!),count,color:gradColor(i,view)}));return none?[...out,{key:"(Không phải số)",count:none,color:NO_VALUE_COLOR}]:out}
export const gradKey=(x:unknown,view:Ramp)=>{const b=view.gradBreaks,i=gradClassIndex(x,b);return i<0?"(Không phải số)":fmt(b[i]!)+" – "+fmt(b[i+1]!)};
export const zoomScale=(z:number)=>"1:"+Math.round(591657550/2**z).toLocaleString("vi-VN");

export function validBreaks(b:unknown):b is number[]{
 return Array.isArray(b)&&b.length>=2&&b.length<=10&&b.every(x=>typeof x==="number"&&Number.isFinite(x))&&(b.length===2&&b[0]===b[1]||b.every((x,i)=>i===0||x>b[i-1]));
}
