import {freshHistory,recordDraft,undoDraft,redoDraft,type DraftHistory} from "./sketch-history";

/** Transient draft state owned by the editor, never storage or authorization.
 * Each mounted document creates its own controller. Hosts still own permission,
 * revision, lease, persistence, and outcome reconciliation. */
export type GeometryEditState<M,V>={
 readonly mode:M|null;
 readonly history:DraftHistory<V>;
 readonly complete:boolean;
 readonly locked:boolean;
};
export class GeometryEditController<M,V>{
 private state:GeometryEditState<M,V>;
 private readonly listeners=new Set<()=>void>();
 constructor(initial:V,private readonly equal:(a:V,b:V)=>boolean=Object.is,private readonly limit=80){
  this.state={mode:null,history:freshHistory(initial),complete:false,locked:false};
  const owner=this;this.valueRef={get current(){return owner.state.history.present}};this.modeRef={get current(){return owner.state.complete?null:owner.state.mode}};
 }
 getSnapshot=()=>this.state;
 subscribe=(listener:()=>void)=>{this.listeners.add(listener);return()=>{this.listeners.delete(listener)}};
 private publish(next:GeometryEditState<M,V>){if(next===this.state)return;this.state=next;for(const listener of this.listeners)listener()}
 readonly valueRef:Readonly<{current:V}>;
 readonly modeRef:Readonly<{current:M|null}>;
 setMode=(mode:M|null)=>{const s=this.state;if(s.locked||s.mode===mode)return false;this.publish({...s,mode,complete:false});return true};
 setComplete=(complete:boolean)=>{const s=this.state;if(s.locked||s.complete===complete)return false;this.publish({...s,complete});return true};
 // Only the host which owns the transaction may release its write fence.
 setLocked=(locked:boolean)=>{const s=this.state;if(s.locked!==locked)this.publish({...s,locked})};
 reset=(value:V,mode:M|null=this.state.mode)=>{const s=this.state;if(s.locked)return false;this.publish({...s,mode,history:freshHistory(value),complete:false});return true};
 record=(value:V)=>{const s=this.state;if(s.locked||this.equal(s.history.present,value))return false;this.publish({...s,history:recordDraft(s.history,value,this.limit),complete:false});return true};
 change=(fn:(value:V)=>V)=>{if(this.state.locked)return false;return this.record(fn(this.state.history.present))};
 undo=()=>{const s=this.state;if(s.locked)return false;const history=undoDraft(s.history);if(history===s.history)return false;this.publish({...s,history,complete:false});return true};
 redo=()=>{const s=this.state;if(s.locked)return false;const history=redoDraft(s.history);if(history===s.history)return false;this.publish({...s,history,complete:false});return true};
}
