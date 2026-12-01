import type {ManagedWorkspaceState} from "./transport";

// One coalescing writer. No browser storage, no automatic replay after an
// uncertain native response. All revisions are native CAS receipts.
export type CheckpointStatus="empty"|"saving"|"saved"|"failed";
export class ManagedCheckpointWriter {
 private latest:ManagedWorkspaceState|null=null;
 private revision=0;
 private version=0;
 private persisted=0;
 private running:Promise<void>|null=null;
 private failure:unknown=null;
 constructor(private write:(state:ManagedWorkspaceState,expected:number)=>Promise<number>,
   private notify:(status:CheckpointStatus,error?:unknown)=>void){}
 attach(state:ManagedWorkspaceState|null,revision:number){
  if(this.running)throw Error("WORKBENCH_WRITE_IN_PROGRESS");
  this.latest=state;this.revision=revision;this.version=0;this.persisted=0;this.failure=null;
  this.notify(state?"saved":"empty");
 }
 update(state:ManagedWorkspaceState){
  this.latest=state;this.version++;
  if(this.failure!==null)return; // Retain the unsaved input; never silently retry.
  if(!this.running){
   this.notify("saving");
   this.running=this.drain().catch(error=>{this.failure=error;this.notify("failed",error)})
    .finally(()=>{this.running=null;if(this.failure===null){if(this.persisted!==this.version)this.update(this.latest!);else this.notify("saved")}});
  }
 }
 private async drain(){
  while(this.persisted!==this.version){
   const latest=this.latest,version=this.version,expected=this.revision;
   if(!latest)throw Error("WORKBENCH_STATE_MISSING");
   const next=await this.write(latest,expected);
   if(!Number.isSafeInteger(next)||next!==expected+1)throw Error("WORKBENCH_RECEIPT_INVALID");
   this.revision=next;this.persisted=version;
  }
 }
 async flush(){
  while(this.running)await this.running;
  if(this.failure!==null)throw this.failure;
  if(this.version!==this.persisted)throw Error("WORKBENCH_NOT_SAVED");
  return this.revision;
 }
 pending(){return this.failure!==null||this.running!==null||this.version!==this.persisted}
}
