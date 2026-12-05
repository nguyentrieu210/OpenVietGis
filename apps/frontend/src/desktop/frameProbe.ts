// CPU render-event cadence, not GPU execution time. Only consecutive moving
// events are sampled; idle gaps and hidden-document intervals reset the segment.
export class FrameProbe{
 private last:number|undefined;private samples:number[]=[];
 push(now:number,moving:boolean,visible:boolean){
  if(!Number.isFinite(now)||!moving||!visible){this.last=undefined;return}
  if(this.last!==undefined&&now>this.last&&this.samples.length<1200)this.samples.push(now-this.last);
  this.last=now;
 }
 report(){
  const sorted=[...this.samples].sort((a,b)=>a-b),n=sorted.length;
  if(n<30)return {samples:n,qualified:false as const};
  const pct=(p:number)=>sorted[Math.ceil(p*n)-1]!;
  return {samples:n,qualified:true as const,p50Ms:pct(.5),p95Ms:pct(.95),p99Ms:pct(.99),medianEventHz:1000/pct(.5),over25Ms:sorted.filter(v=>v>25).length};
 }
}
