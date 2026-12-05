// Revision-scoped, byte-bounded render cache. Every subscriber has its own
// cancellation; only the last cancelled subscriber aborts the shared read.
type Subscriber={resolve:(b:ArrayBuffer)=>void;reject:(e:unknown)=>void;cleanup:()=>void};
type Job={key:string;scope:string;load:(signal:AbortSignal)=>Promise<ArrayBuffer>;controller:AbortController;subs:Set<Subscriber>;running:boolean;priority:number};
const abortError=()=>new DOMException("Aborted","AbortError");
export class RenderScheduler{
 private scope="";private active=0;private jobs=new Map<string,Job>();private queue:Job[]=[];
 private cache=new Map<string,ArrayBuffer>();private bytes=0;
 private hits=0;private misses=0;private joined=0;private burst=0;private cancelled=0;private completed=0;
 constructor(private readonly budget=64*1024*1024,private readonly concurrency=4,private readonly pending=64,private readonly maxBytes=4*1024*1024){}
 activate(scope:string){
  if(scope===this.scope)return;
  this.scope=scope;this.cache.clear();this.bytes=0;this.burst=0;
  for(const j of [...this.jobs.values()])this.cancel(j);
  this.queue=[];
 }
 stats(){return {bytes:this.bytes,entries:this.cache.size,active:this.active,pending:this.queue.length,hits:this.hits,misses:this.misses,joined:this.joined,cancelled:this.cancelled,completed:this.completed}}
 private cancel(j:Job){
  if(!j.controller.signal.aborted)this.cancelled++;j.controller.abort();if(this.jobs.get(j.key)===j)this.jobs.delete(j.key);
  for(const s of j.subs){s.cleanup();s.reject(abortError())}j.subs.clear();
  this.queue=this.queue.filter(x=>x!==j);
 }
 read(scope:string,key:string,signal:AbortSignal,load:Job["load"],priority=1):Promise<ArrayBuffer>{
  if(!Number.isInteger(priority)||priority<0||priority>3||key.length>1024)return Promise.reject(Error("INVALID_RESOURCE_PRIORITY"));
  if(!scope||scope!==this.scope||signal.aborted)return Promise.reject(abortError());
  const hit=this.cache.get(key);
  if(hit){this.hits++;this.cache.delete(key);this.cache.set(key,hit);return Promise.resolve(hit.slice(0))}
  let j=this.jobs.get(key);
  if(!j){
   if(this.jobs.size>=this.pending)return Promise.reject(Error("RESOURCE_BUSY"));
   this.misses++;j={key,scope,load,controller:new AbortController(),subs:new Set(),running:false,priority};this.jobs.set(key,j);this.queue.push(j);
  }else{if(j.subs.size>=16)return Promise.reject(Error("RESOURCE_BUSY"));this.joined++;j.priority=Math.max(j.priority,priority)}
  const job=j;
  const result=new Promise<ArrayBuffer>((resolve,reject)=>{
   const sub:Subscriber={resolve,reject,cleanup:()=>signal.removeEventListener("abort",onAbort)};
   const onAbort=()=>{sub.cleanup();job.subs.delete(sub);reject(abortError());if(!job.subs.size)this.cancel(job)};
   job.subs.add(sub);signal.addEventListener("abort",onAbort,{once:true});if(signal.aborted)onAbort();
  });
  this.pump();return result;
 }
 private pump(){
  while(this.active<this.concurrency&&this.queue.length){
   // Prefer visible/near-centre requests; service oldest every eighth
   // dispatch so a sustained interactive stream cannot starve old work.
   let idx=0;
   if(this.burst<7){for(let i=1;i<this.queue.length;i++)if(this.queue[i]!.priority>this.queue[idx]!.priority)idx=i;this.burst++}else this.burst=0;
   const j=this.queue.splice(idx,1)[0]!;if(j.controller.signal.aborted||!j.subs.size)continue;
   j.running=true;this.active++;
   void Promise.resolve().then(()=>j.load(j.controller.signal)).then(b=>{
    if(j.controller.signal.aborted||j.scope!==this.scope)throw abortError();
    if(b.byteLength>this.maxBytes)throw Error("RESOURCE_LIMIT");
    if(b.byteLength<=this.budget){
     while((this.bytes+b.byteLength>this.budget||this.cache.size>=2048)&&this.cache.size){const [k,v]=this.cache.entries().next().value!;this.cache.delete(k);this.bytes-=v.byteLength}
     this.cache.set(j.key,b.slice(0));this.bytes+=b.byteLength;
    }
    this.completed++;for(const s of j.subs){s.cleanup();s.resolve(b.slice(0))}
   }).catch(e=>{for(const s of j.subs){s.cleanup();s.reject(e)}}).finally(()=>{
    j.subs.clear();if(this.jobs.get(j.key)===j)this.jobs.delete(j.key);this.active--;this.pump()
   });
  }
 }
}
const UUID="[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
const path=new RegExp("^ovgwork://v1/("+UUID+")/revisions/(0|[1-9][0-9]{0,19})/(vector|raster|tiff)/("+UUID+")/([0-9]{1,2})/([0-9]{1,7})/([0-9]{1,7})\\.(mvt|mlt|png)$");
export function parseTile(url:string){
 const m=path.exec(url);if(!m||m[3]==="vector"&&m[8]!=="mvt"&&m[8]!=="mlt"||m[3]!=="vector"&&m[8]!=="png")throw Error("INVALID_TILE_URI");
 const [,handle,revision,kind,id,zs,xs,ys,format]=m;const z=Number(zs),x=Number(xs),y=Number(ys);
 if(z>22||x>=2**z||y>=2**z||String(z)!==zs||String(x)!==xs||String(y)!==ys||BigInt(revision!)>18446744073709551615n)throw Error("INVALID_TILE_URI");
 return {handle:handle!,revision:revision!,kind:kind!,id:id!,z,x,y,format:format as "mvt"|"mlt"|"png"};
}
