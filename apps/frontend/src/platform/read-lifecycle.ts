/** A read is bound to the exact caller and invalidated before stale results
 * can be published. This is a read fence, not a write retry or ACL mechanism. */
export class ReadLifetime {
 private readonly aborter=new AbortController();
 get signal(){return this.aborter.signal}
 get active(){return !this.signal.aborted}
 close(){this.aborter.abort()}
 async read<T>(operation:(signal:AbortSignal)=>Promise<T>):Promise<T>{
  this.signal.throwIfAborted();
  const result=await operation(this.signal);
  this.signal.throwIfAborted();
  return result;
 }
}
