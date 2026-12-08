/** Workbench surface taxonomy (SPEC 084, Wave 8/9). One owner for what a surface *is* and how it behaves:
 * blocking, backdrop, focus trap, Escape scope, stacking layer and persistence. Primitives (WorkbenchWindow,
 * HostedDialog, the Dockview Workbench) read these contracts instead of each feature deciding its own. */
export type SurfaceKind='activity-bar'|'sidebar'|'panel'|'dock'|'inspector'|'modal'|'modeless'|'drawer'|'popover'|'context-menu'|'workspace-tab'|'toolbar'|'status-bar';
/** Stacking bands; each maps to a --ovg-z-* design token. Order is the contract, not the numbers:
 * base < floating < modal < confirm < popover (a popup sits above the surface that opened it). */
export type SurfaceLayer='base'|'floating'|'popover'|'modal'|'confirm';
export type SurfaceContract={
 /** Blocks pointer and keyboard interaction with the map and workbench behind it. */
 blocking:boolean;backdrop:boolean;trapFocus:boolean;
 /** close: Escape closes it wherever focus is (topmost blocking surface only).
  * close-when-focused: Escape closes it only while focus is inside it. none: Escape is not its concern. */
 escape:'close'|'close-when-focused'|'none';
 layer:SurfaceLayer;
 /** layout: Dockview layout JSON; size: per-surface size/position preference; none: transient. */
 persist:'layout'|'size'|'none';
};
const fixed=(layer:SurfaceLayer,persist:SurfaceContract['persist']):SurfaceContract=>({blocking:false,backdrop:false,trapFocus:false,escape:'none',layer,persist});
export const SURFACE_CONTRACTS:Readonly<Record<SurfaceKind,SurfaceContract>>={
 'activity-bar':fixed('base','none'),
 'toolbar':fixed('base','layout'),
 'status-bar':fixed('base','none'),
 'workspace-tab':fixed('base','layout'),
 'sidebar':fixed('base','layout'),
 'panel':fixed('base','layout'),
 'dock':fixed('base','layout'),
 'inspector':fixed('base','layout'),
 // Floating tool window: the map stays usable, Escape only while it has focus, no trap.
 'modeless':{blocking:false,backdrop:false,trapFocus:false,escape:'close-when-focused',layer:'floating',persist:'size'},
 // Phone/tablet drawer over the map; dismissable, not a decision.
 'drawer':{blocking:false,backdrop:false,trapFocus:false,escape:'close-when-focused',layer:'floating',persist:'layout'},
 'popover':{blocking:false,backdrop:false,trapFocus:false,escape:'close-when-focused',layer:'popover',persist:'none'},
 'context-menu':{blocking:false,backdrop:false,trapFocus:false,escape:'close-when-focused',layer:'popover',persist:'none'},
 // A decision, confirmation, destructive operation or transaction: backdrop, trap, Escape cancels.
 'modal':{blocking:true,backdrop:true,trapFocus:true,escape:'close',layer:'modal',persist:'none'},
};
export const surfaceLayerToken=(layer:SurfaceLayer)=>'var(--ovg-z-'+layer+')';

export type OpenSurface={readonly id:string;readonly kind:SurfaceKind;readonly element:HTMLElement};
type Entry=OpenSurface&{order:number;slot:number};
const open=new Map<string,Entry>(),listeners=new Set<()=>void>();
let sequence=0;
const notify=()=>{for(const l of listeners)l()};
/** Floating surfaces stack inside their own band by activation order: z = band + rank, never escalating. */
function restack(){
 const floating=[...open.values()].filter(x=>SURFACE_CONTRACTS[x.kind].layer==='floating').sort((a,b)=>a.order-b.order);
 floating.forEach((x,rank)=>{x.element.style.zIndex='calc(var(--ovg-z-floating) + '+rank+')';x.element.dataset.surfaceRank=String(rank)});
 const top=floating.at(-1);for(const x of floating)x.element.toggleAttribute('data-surface-active',x===top);
}
/** Registers an open surface under a stable id. A second live surface with the same id is a caller bug:
 * it is kept under a suffixed id so neither loses its lifecycle, and reported once. */
export function registerSurface(id:string,kind:SurfaceKind,element:HTMLElement):()=>void{
 let key=id;
 if(open.has(key)){let n=2;while(open.has(id+'#'+n))n++;key=id+'#'+n;console.warn('[ovg] surface id already open:',id)}
 // Cascade a new floating window into the first free slot so none lands on another's title bar.
 let slot=-1;
 if(SURFACE_CONTRACTS[kind].layer==='floating'){const used=new Set([...open.values()].map(x=>x.slot));slot=0;while(used.has(slot))slot++;element.style.setProperty('--ovg-surface-offset',slot*28+'px')}
 open.set(key,{id:key,kind,element,order:++sequence,slot});
 element.dataset.surface=kind;element.dataset.surfaceId=key;
 restack();notify();
 return()=>{
  if(open.get(key)?.element!==element)return;open.delete(key);
  // React may reuse this node for another surface kind (a modeless slot that becomes a modal): leave no stacking behind.
  element.style.removeProperty('z-index');element.style.removeProperty('--ovg-surface-offset');element.removeAttribute('data-surface-active');delete element.dataset.surfaceRank;
  restack();notify();
 };
}
/** Brings a floating surface to the front of its band (pointer or focus inside it). */
export function activateSurface(id:string){
 const x=open.get(id);if(!x)return;
 const top=Math.max(0,...[...open.values()].map(e=>e.order));
 if(x.order===top)return;x.order=++sequence;restack();notify();
}
/** Open surfaces, oldest first. */
export function openSurfaces():readonly OpenSurface[]{return [...open.values()].sort((a,b)=>a.order-b.order).map(({id,kind,element})=>({id,kind,element}))}
export function isSurfaceOpen(id:string){return open.has(id)}
/** True while a blocking surface is open: global map shortcuts must not act behind it. */
export function blockingSurfaceOpen(){return [...open.values()].some(x=>SURFACE_CONTRACTS[x.kind].blocking&&x.element.isConnected)}
export function subscribeSurfaces(listener:()=>void){listeners.add(listener);return()=>{listeners.delete(listener)}}
/** Workbench/map shortcuts act on the workbench, not on a floating window, drawer or popup that has focus:
 * a key aimed at one of those (Delete on a window's button, a letter in its list) must not edit the map. */
export function shortcutTargetsSurface(target:EventTarget|null){
 return target instanceof Element&&!!target.closest('[data-surface=modeless],[data-surface=drawer],[data-surface=popover],[data-surface=context-menu]');
}

/* Disclosure popovers (<details data-surface="popover">: layout presets, window menu, display options…)
 * follow the popover contract everywhere: a pointer outside closes them, Escape inside closes the one with
 * focus and gives focus back to its summary. One listener for every host instead of one per menu. */
if(typeof document!=='undefined'){
 const openPopovers=()=>document.querySelectorAll<HTMLDetailsElement>('details[data-surface=popover][open]');
 document.addEventListener('pointerdown',e=>{for(const d of openPopovers())if(!(e.target instanceof Node&&d.contains(e.target)))d.open=false},true);
 document.addEventListener('keydown',e=>{
  if(e.key!=='Escape'||e.defaultPrevented||e.isComposing||!(e.target instanceof Element))return;
  const d=e.target.closest<HTMLDetailsElement>('details[data-surface=popover][open]');if(!d)return;
  e.preventDefault();e.stopPropagation();d.open=false;d.querySelector<HTMLElement>(':scope>summary')?.focus();
 });
}
