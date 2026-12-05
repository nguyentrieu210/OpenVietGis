/** Serialize cache invalidation across refresh, expiry, and sign-out. */
export function sessionTransition(cleanup:(previous:string|null,next:string|null)=>Promise<void>){
 let actor:string|null=null;
 let transition=Promise.resolve();
 return (next:string|null)=>{
   transition=transition.catch(()=>{}).then(async()=>{
     await cleanup(actor,next);
     actor=next;
   });
   return transition;
 };
}
