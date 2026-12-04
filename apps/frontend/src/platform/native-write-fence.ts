type ReplayPolicy = "exact-replay"|"no-replay";
type Request<T> = Readonly<{scope:string;payload:T;policy:ReplayPolicy}>;
type Pending = Readonly<{phase:"sending"|"unknown";scope:string}>;
export type WriteState = Readonly<{phase:"idle"}>|Pending;
const rejected=new Set([
 "INVALID_BATCH","INVALID_REVISION","INVALID_LOCAL_DATA","INVALID_GEOMETRY",
 "UNSUPPORTED_GEOMETRY","RESOURCE_LIMIT","REVISION_CONFLICT","SPATIAL_ERROR",
 "STALE_HANDLE","DESKTOP_HOST_REQUIRED","INVALID_RELATION","RELATION_CONFLICT"
]);
function errorCode(error:unknown){return typeof error==="string"?error:error instanceof Error?error.message:""}
// These are the native host's explicit, pre-commit rejection codes. Once
// a response is lost, even a later explicit rejection is not a receipt.
export function definitiveNativeRejection(error:unknown){return rejected.has(errorCode(error))}
export class NativeWriteFence<T>{
 private state:WriteState={phase:"idle"};
 private request:Request<T>|null=null;
 private listeners=new Set<()=>void>();
 getSnapshot=()=>this.state;
 subscribe=(f:()=>void)=>{this.listeners.add(f);return()=>{this.listeners.delete(f)}};
 private publish(state:WriteState){this.state=state;for(const f of this.listeners)f()}
 /**
  * 'exact-replay' is allowed only for a provider that verifies the complete
  * payload against its persisted operation digest before applying a write.
  * Legacy GeoPackage only records used IDs, so its unknown outcomes cannot
  * safely be retried via this interface.
  */
 async send<R>(scope:string,create:()=>T,execute:(payload:T)=>Promise<R>,policy:ReplayPolicy,validate?:(reply:R,payload:T)=>void):Promise<R>{
  const old=this.state;
  if(old.phase==="sending")throw Error("Giao dịch đang chạy.");
  if(old.phase==="unknown"&&(old.scope!==scope||policy!=="exact-replay"||this.request?.policy!=="exact-replay"))throw Error("Chưa xác minh giao dịch trước; không gửi lại hoặc thay thế yêu cầu.");
  const request=old.phase==="unknown"?this.request!:{scope,payload:structuredClone(create()),policy};
  this.request=request;this.publish({phase:"sending",scope});
  let replied=false;
  try{
   const reply=await execute(structuredClone(request.payload));
   replied=true;validate?.(reply,structuredClone(request.payload));
   this.request=null;this.publish({phase:"idle"});return reply;
  }catch(error){
   if(old.phase==="idle"&&!replied&&definitiveNativeRejection(error)){this.request=null;this.publish({phase:"idle"})}
   else this.publish({phase:"unknown",scope});
   throw error;
  }
 }
}
