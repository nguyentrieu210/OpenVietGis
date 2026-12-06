import {createContext,useContext,useEffect,useMemo,useRef,useState,type ReactNode,type FunctionComponent} from 'react';
import {DockviewReact,EdgeGroupModule,registerModules,type DockviewApi,type IDockviewReactProps,type DockviewReadyEvent,type IDockviewPanelProps,type IDockviewPanelHeaderProps,type SerializedDockview,type EdgeGroupPosition} from 'dockview-react';
import 'dockview-react/dist/styles/dockview.css';
import './workbench.css';
import {Button} from './arco';
import {Select} from './primitives';
import {WorkbenchPanelBoundary} from './panel-boundary';
import {Popover} from './overlays';
import {areaWorkspace} from './workbench/project-panels';
registerModules([EdgeGroupModule]);
import {createPortal} from 'react-dom';
import type {KeyboardEvent as ReactKeyboardEvent} from 'react';

type PanelPlacement='left'|'right'|'above'|'below'|'within';
export type PanelActivation={id:string;openIfMissing?:boolean;maximize?:boolean};
export type PanelSpec={id:string;title:string;layoutRole?:string;render:FunctionComponent<IDockviewPanelProps>;persistent?:boolean;placement?:PanelPlacement;fallbackPlacement?:PanelPlacement;resizeHeight?:boolean;referencePanel?:string;dockGroup?:string;outerDock?:'left'|'right';initialWidth?:number;initialHeight?:number;readOnlyPopout?:boolean;document?:boolean;hideHeaderWhenAlone?:boolean;onRequestClose?:()=>void;closeDisabled?:boolean};
const workbenchTheme={name:'ovg',className:'dockview-theme-ovg'};
const RegistryContext=createContext<ReadonlyMap<string,PanelSpec>>(new Map());
type WorkbenchLocale='en'|'vi';
const labels={
 en:{panel:'Panel',open:'Open panel',left:'Dock left',right:'Dock right',bottom:'Dock bottom',tab:'Dock tab',float:'Float panel',autoHide:'Auto-hide at edge',pin:'Pin from edge',maximize:'Maximize / restore',reset:'Reset layout',close:'Close '},
 vi:{panel:'Khung làm việc',open:'Mở khung',left:'Gắn trái',right:'Gắn phải',bottom:'Gắn dưới',tab:'Gom tab',float:'Khung nổi',autoHide:'Tự ẩn ra mép',pin:'Ghim lại khung',maximize:'Phóng to / khôi phục',reset:'Đặt lại bố cục',close:'Đóng '}
} as const;
const HeaderContext=createContext({locked:false,managed:false,locale:'en' as WorkbenchLocale});
function WorkbenchTab({api:panelApi}:IDockviewPanelHeaderProps){
 const {locked,managed,locale}=useContext(HeaderContext);
 const spec=useContext(RegistryContext).get(panelApi.id);
 const closable=!!spec&&!spec.persistent&&(!managed||!!spec.onRequestClose);
 const close=()=>{if(!closable||locked||spec.closeDisabled)return;if(managed)spec.onRequestClose?.();else panelApi.close()};
 return <span className="ovg-workbench-tab">
  <span className="ovg-workbench-tab-title" title={panelApi.title}>{panelApi.title}</span>
  {closable&&<button className="ovg-workbench-tab-close" type="button" disabled={locked||!!spec.closeDisabled}
    aria-label={labels[locale].close+panelApi.title} title={labels[locale].close+panelApi.title}
    onPointerDown={e=>e.stopPropagation()} onClick={e=>{e.stopPropagation();close()}}>×</button>}
 </span>;
}
function RegisteredPanel(props:IDockviewPanelProps){
 const spec=useContext(RegistryContext).get(props.api.id);
 const {locale}=useContext(HeaderContext);
 if(!spec)return null;
 const Render=spec.render;
 return <WorkbenchPanelBoundary renderFallback={retry=><section className="ovg-panel-failure" role="alert">
  <p>{locale==='vi'?'Không thể hiển thị bảng':'Unable to display panel'} · {spec.title}</p>
  <Button onClick={retry}>{locale==='vi'?'Thử lại':'Retry'}</Button>
 </section>}><Render {...props}/></WorkbenchPanelBoundary>;
}
export const workbenchWindowCapabilities=Object.freeze({sameWindowFloating:true,edgeAutoHide:true,browserPopout:false,nativeWindow:false});
export type Preset='qgis'|'map'|'analysis'|'studio';
export type Scope={account:string;organization?:string;project:string;workspace:string;device?:string};
type StorageLike=Pick<Storage,'getItem'|'setItem'|'removeItem'>;
const keyId=/^[a-zA-Z0-9][a-zA-Z0-9_.:-]{0,95}$/;
const object=(x:unknown):x is Record<string,unknown>=>!!x&&typeof x==='object'&&!Array.isArray(x);
const finite=(x:unknown)=>typeof x==='number'&&Number.isFinite(x)&&x>=0&&x<=100000;
export function legacyLayoutKey(scope:Scope){for(const id of [scope.account,scope.project,scope.workspace])if(!keyId.test(id))throw Error('Invalid scope');return 'ovg:workbench:v1:'+JSON.stringify([scope.account,scope.project,scope.workspace])}
export function layoutKey(scope:Scope){for(const id of Object.values(scope))if(id!==undefined&&!keyId.test(id))throw Error('Invalid scope');return 'ovg:workbench:v2:'+JSON.stringify([scope.account,scope.organization??'',scope.project,scope.workspace,scope.device??''])}
export function validateRegistry(specs:readonly PanelSpec[]){
 const ids=new Set<string>();for(const s of specs){if(!keyId.test(s.id)||ids.has(s.id)||!s.title.trim()||s.title.length>160)throw Error('Invalid panel registry');ids.add(s.id)}
 if(specs.length>64||!ids.has('map')||!specs.find(s=>s.id==='map')?.persistent)throw Error('Required map panel missing');
}
export function decodeLayout(raw:string|null,specs:readonly PanelSpec[]):SerializedDockview|null{
 if(!raw||raw.length>128000)return null;
 try{
  const e:unknown=JSON.parse(raw);if(!object(e)||e.version!==1||!object(e.layout))return null;
  const l=e.layout;if(!object(l.grid)||!object(l.panels)||!finite(l.grid.width)||!finite(l.grid.height)||!['HORIZONTAL','VERTICAL',0,1].includes(l.grid.orientation as never))return null;
  // Cross-window/edge-group payloads are not accepted by this same-window adapter.
  if(l.popoutGroups!==undefined&&(!Array.isArray(l.popoutGroups)||l.popoutGroups.length))return null;
  const registry=new Map(specs.map(s=>[s.id,s]));const panels=Object.keys(l.panels);if(panels.length>64)return null;
  for(const id of panels){const p=l.panels[id],s=registry.get(id);if(!s||!object(p)||p.id!==id||p.contentComponent!==id||(p.tabComponent!==undefined&&p.tabComponent!=='props.defaultTabComponent')||p.title!==s.title||p.renderer!=='always'||(p.params!==undefined&&(!object(p.params)||Object.keys(p.params).length)))return null;}
  if(specs.some(s=>s.persistent&&!panels.includes(s.id)))return null;
  const seen=new Set<string>(),groups=new Set<string>();let nodes=0;
  const group=(g:unknown):boolean=>{if(!object(g)||typeof g.id!=='string'||!keyId.test(g.id)||groups.has(g.id)||!Array.isArray(g.views)||g.views.length>64||g.tabGroups!==undefined)return false;groups.add(g.id);
   if(g.activeView!==undefined&&!g.views.includes(g.activeView))return false;
   for(const id of g.views){if(typeof id!=='string'||!panels.includes(id)||seen.has(id))return false;seen.add(id)}return true;};
  const node=(n:unknown,depth=0):boolean=>{if(++nodes>128||depth>16||!object(n)||(n.size!==undefined&&!finite(n.size)))return false;
   return n.type==='leaf'?group(n.data):n.type==='branch'&&Array.isArray(n.data)&&n.data.every(x=>node(x,depth+1));};
  if(!node(l.grid.root))return null;
  if(l.edgeGroups!==undefined){if(!object(l.edgeGroups)||Object.keys(l.edgeGroups).some(k=>!['top','bottom','left','right'].includes(k)))return null;for(const e of Object.values(l.edgeGroups)){if(e===undefined)continue;if(!object(e)||!finite(e.size)||typeof e.visible!=='boolean'||(e.collapsed!==undefined&&typeof e.collapsed!=='boolean')||(e.autoHide!==undefined&&typeof e.autoHide!=='boolean')||(e.autoReveal!==undefined&&typeof e.autoReveal!=='boolean')||['minimumSize','maximumSize','collapsedSize'].some(k=>e[k]!==undefined&&!finite(e[k]))||!group(e.group))return null;}}
  if(l.floatingGroups!==undefined){if(!Array.isArray(l.floatingGroups)||l.floatingGroups.length>32)return null;for(const f of l.floatingGroups){if(!object(f)||!object(f.position)||Object.values(f.position).some(x=>typeof x==='number'&&!finite(Math.abs(x))))return null;
   if(f.grid!==undefined||!group(f.data))return null;}}
  if(seen.size!==panels.length||(l.activeGroup!==undefined&&(typeof l.activeGroup!=='string'||!groups.has(l.activeGroup))))return null;
  return l as unknown as SerializedDockview;
 }catch{return null}
}
// Portable files contain only geometry and registered panel IDs, not host data.
export function portableLayout(raw:string|null,specs:readonly PanelSpec[]):string|null{
 const layout=decodeLayout(raw,specs);
 if(!layout)return null;
 try{
  const group=(g:any)=>({id:g.id,views:[...g.views],...(g.activeView!==undefined?{activeView:g.activeView}:{}),...(['top','bottom','left','right'].includes(g.headerPosition)?{headerPosition:g.headerPosition}:{})});
  const node=(n:any):any=>({type:n.type,...(n.size!==undefined?{size:n.size}:{}),data:n.type==='leaf'?group(n.data):n.data.map(node)});
  const positions=['width','height','left','right','top','bottom'];
  const result={version:1,layout:{grid:{root:node(layout.grid.root),width:layout.grid.width,height:layout.grid.height,orientation:layout.grid.orientation},
   panels:Object.fromEntries(Object.entries(layout.panels).map(([id,p])=>[id,{id,contentComponent:id,title:specs.find(s=>s.id===id)!.title,renderer:'always',...(p.tabComponent?{tabComponent:p.tabComponent}:{})}])),
   ...(layout.activeGroup?{activeGroup:layout.activeGroup}:{}),
   ...((layout as any).edgeGroups?{edgeGroups:Object.fromEntries(Object.entries((layout as any).edgeGroups).map(([position,e]:[string,any])=>[position,{size:e.size,visible:e.visible,...(e.collapsed!==undefined?{collapsed:e.collapsed}:{}),...(e.autoHide!==undefined?{autoHide:e.autoHide}:{}),...(e.autoReveal!==undefined?{autoReveal:e.autoReveal}:{}),...(e.minimumSize!==undefined?{minimumSize:e.minimumSize}:{}),...(e.maximumSize!==undefined?{maximumSize:e.maximumSize}:{}),...(e.collapsedSize!==undefined?{collapsedSize:e.collapsedSize}:{}),group:group(e.group)}]))}:{}),
   ...(layout.floatingGroups?{floatingGroups:layout.floatingGroups.map(f=>{
    const position=Object.fromEntries(Object.entries(f.position).filter(([k,v])=>positions.includes(k)&&typeof v==='number'&&Number.isFinite(v)));
    if(typeof position.width!=='number'||typeof position.height!=='number'||position.width<1||position.height<1||!('left' in position||'right' in position)||!('top' in position||'bottom' in position))throw Error('Invalid window bounds');
    return {data:group(f.data),position};
   })}:{})}};
  const safe=JSON.stringify(result);return decodeLayout(safe,specs)?safe:null;
 }catch{return null}
}
export function readLayout(storage:StorageLike,key:string,specs:readonly PanelSpec[]){try{return decodeLayout(storage.getItem(key),specs)}catch{return null}}
// A saved presentation can predate open documents and editors. Dockview only
// reuses panels listed in the incoming layout. Add current views as inactive
// tabs before restoring, so its normal restore never disposes a live renderer.
export function restoreVisibleLayout(api:DockviewApi,saved:SerializedDockview,visible:readonly string[],specs?:readonly PanelSpec[]){
 const current=api.toJSON();
 const missing=visible.filter(id=>current.panels[id]&&!saved.panels[id]);
 if(!missing.length){api.fromJSON(saved,{reuseExistingPanels:true});return}
 const layout=structuredClone(saved);
 type Node=typeof layout.grid.root;
 function findGroup(node:Node):{views:string[]}|undefined{
  if(!Array.isArray(node.data))return node.data.views.includes('map')?node.data:undefined;
  for(const child of node.data){const group=findGroup(child);if(group)return group}
 }
 const target=findGroup(layout.grid.root)
  ??layout.floatingGroups?.find(group=>group.data?.views.includes('map'))?.data
  ??Object.values(layout.edgeGroups??{}).find(edge=>edge?.group.views.includes('map'))?.group;
 if(!target)throw Error('Cannot locate the active map group');
 for(const id of missing){layout.panels[id]=current.panels[id]!;target.views.push(id)}
 api.fromJSON(layout,{reuseExistingPanels:true});
 // Stage missing live views as tabs only during restore, then put them in their
 // canonical dock. Their existing renderer survives the entire transaction.
 if(specs){
  const placed=new Set(Object.keys(saved.panels));
  for(const spec of specs){
   if(!missing.includes(spec.id))continue;
   const panel=api.getPanel(spec.id);
   if(panel)placeRegisteredPanel(api,panel,panelPosition(spec,id=>placed.has(id)&&!!api.getPanel(id),specs),spec);
   placed.add(spec.id);
  }
 }

}
type DockGridNode=SerializedDockview['grid']['root'];
type DockPanel=NonNullable<ReturnType<DockviewApi['getPanel']>>;
type DockGroup=DockPanel['group'];
type DockAxis='width'|'height';

/** Find the adjacent sibling in Dockview's own alternating-axis split tree.
 * A removed right/bottom dock returns its pixels to the preceding sibling.
 * Do not change the order, replace any renderer, or use a second layout engine. */
export function adjacentDock(layout:SerializedDockview,groupId:string){
 const ids=(node:DockGridNode):string[]=>node.visible===false?[]:Array.isArray(node.data)?node.data.flatMap(ids):[node.data.id];
 const visit=(node:DockGridNode,axis:DockAxis):{axis:DockAxis;neighbors:string[]}|undefined=>{
  if(!Array.isArray(node.data))return;
  const children=node.data;
  const index=children.findIndex(c=>!Array.isArray(c.data)&&c.data.id===groupId);
  if(index>=0){
   const before=children.slice(0,index).reverse().find(c=>ids(c).length);
   const after=children.slice(index+1).find(c=>ids(c).length);
   const target=before??after;
   if(target)return {axis,neighbors:ids(target)};
   return;
  }
  for(const child of children){const result=visit(child,axis==='width'?'height':'width');if(result)return result}
 };
 return visit(layout.grid.root,layout.grid.orientation==='HORIZONTAL'?'width':'height');
}
/** Pin only the dimensions of unaffected surviving groups for the synchronous
 * native remove. Dockview's internal Sizing.Distribute can then offer space
 * only to the adjacent split. Restore every original constraint immediately. */
export function removeDockPanelStable(api:DockviewApi,panel:DockPanel){
 const group=panel.group;
 if(group.panels.length!==1||group.api.location.type!=='grid'||!group.api.isVisible||api.groups.some(g=>g.api.isMaximized())){
  api.removePanel(panel);return;
 }
 const adjacent=adjacentDock(api.toJSON(),group.id);
 if(!adjacent){api.removePanel(panel);return}
 const affected=new Set(adjacent.neighbors);
 const pinned=api.groups.filter(g=>g!==group&&g.api.location.type==='grid'&&g.api.isVisible).map(g=>{
  const original={minimumWidth:g.minimumWidth,maximumWidth:g.maximumWidth,minimumHeight:g.minimumHeight,maximumHeight:g.maximumHeight};
  const width=g.width,height=g.height;
  const freeWidth=affected.has(g.id)&&adjacent.axis==='width';
  const freeHeight=affected.has(g.id)&&adjacent.axis==='height';
  return {g,original,limits:{...(!freeWidth&&width>0?{minimumWidth:width,maximumWidth:width}:{}),...(!freeHeight&&height>0?{minimumHeight:height,maximumHeight:height}:{})}};
 });
 try{
  for(const {g,limits} of pinned)if(Object.keys(limits).length)g.api.setConstraints(limits);
  api.removePanel(panel);
 }finally{
  for(const {g,original,limits} of pinned)if(api.getGroup(g.id)&&Object.keys(limits).length)g.api.setConstraints(original);
 }
}

export function saveLayout(storage:StorageLike,key:string,layout:SerializedDockview,specs:readonly PanelSpec[]){try{const raw=JSON.stringify({version:1,layout});if(!decodeLayout(raw,specs))return false;storage.setItem(key,raw);return true}catch{return false}}
// Keep tool groups subordinate to the document without destroying panel instances.
export function constrainWorkbench(api:DockviewApi,width:number,height:number,specs:readonly PanelSpec[],fixed=false){
 const map=api.getPanel('map');if(!map||map.api.isMaximized()||width<1||height<1)return;
 const documents=new Set(specs.filter(s=>s.document).map(s=>s.id));
 const tools=api.groups.filter(g=>g!==map.group&&g.api.location.type==='grid'&&g.api.isVisible&&!g.panels.some(p=>documents.has(p.id)));
 const side=tools.filter(g=>g.height>map.group.height*.6&&g.width<width-8);
 // Preserve the user's chosen size. Only recover an actually unusable viewport.
 const minMapWidth=Math.min(360,Math.max(120,width-120)),minMapHeight=Math.min(240,Math.max(80,height-80));
 let missing=Math.max(0,minMapWidth-map.group.width);
 for(const g of side){if(missing<=2)break;const take=Math.min(missing,Math.max(0,g.width-120));if(take>0){g.api.setSize({width:g.width-take});missing=Math.max(0,minMapWidth-map.group.width)}}
 const bottom=tools.filter(g=>!side.includes(g));
 let missingHeight=Math.max(0,minMapHeight-map.group.height);
 for(const g of bottom){if(missingHeight<=2)break;const take=Math.min(missingHeight,Math.max(0,g.height-80));if(take>0){g.api.setSize({height:g.height-take});missingHeight=Math.max(0,minMapHeight-map.group.height)}}
 // At constrained viewports, preserve the active document by tabbing secondary
 // tool groups together instead of allowing a row of narrow docks to exhaust it.
 if(fixed)return;
 let normalized=false;
 if(width<780&&map.group.width>0&&map.group.width<360&&side.length>1){const target=side[0]!;for(const source of side.slice(1).reverse()){for(const panel of [...source.panels])panel.api.moveTo({group:target,position:'center'});normalized=true;if(map.group.width>=360)break}}
 if(height<500&&map.group.height>0&&map.group.height<240&&bottom.length){const target=side[0]??map.group;for(const source of bottom.slice().reverse()){for(const panel of [...source.panels])panel.api.moveTo({group:target,position:'center'});normalized=true;if(map.group.height>=240)break}}
 if(normalized)map.api.setActive();
}
/** Below this body width a side dock cannot share the row with a usable map. */
export const NARROW_WORKBENCH_WIDTH=600;
type NarrowedDocks=Map<string,{side:'left'|'right';width:number;group:string}>;
/** An expanded phone drawer: wide enough to read, leaving a strip of map to tap back to. */
export const narrowDrawerWidth=(hostWidth:number)=>Math.max(160,Math.min(320,hostWidth-56));
/** The layout a host may save. While a phone-width Workbench shows derived edge drawers,
 * this is the wide layout it came from, so explicit saves never store the phone form. */
const wideLayouts=new WeakMap<DockviewApi,SerializedDockview>();
export const persistableLayout=(api:DockviewApi):SerializedDockview=>wideLayouts.get(api)??api.toJSON();
/** Phone-width hosts: move side tool groups into collapsed edge strips (the same
 * Dockview edge groups as "auto-hide") so the map keeps the row. Records the
 * original side and width per panel so the wide layout can be restored.
 * With `only`, moves just the groups holding those panels and opens their drawer. */
export function collapseSideDocks(api:DockviewApi,specs:readonly PanelSpec[],narrowed:NarrowedDocks,drawer=320,only?:ReadonlySet<string>,wideWidth?:(panelId:string)=>number|undefined){
 const map=api.getPanel('map');if(!map||map.api.isMaximized())return;
 const pinned=new Set(specs.filter(s=>s.document||s.persistent).map(s=>s.id));
 const m=map.group.element.getBoundingClientRect();
 // Classify against the current geometry first; each move re-lays out the grid.
 const moves=api.groups.flatMap(g=>{
  if(g===map.group||g.api.location.type!=='grid'||!g.api.isVisible||g.panels.some(p=>pinned.has(p.id)))return [];
  if(only&&!g.panels.some(p=>only.has(p.id)))return [];
  const r=g.element.getBoundingClientRect();
  const side=r.right<=m.left+1?'left' as const:r.left>=m.right-1?'right' as const:null;
  const prior=g.panels.map(p=>wideWidth?.(p.id)).find(w=>w!==undefined&&w>0);
  return side?[{g,side,width:prior??g.width}]:[];
 });
 for(const {g,side,width} of moves){
  for(const p of g.panels)narrowed.set(p.id,{side,width,group:g.id});
  api.revealEdgeGroupWithData(side,{groupId:g.id},{autoHide:false});
  const edge=api.getEdgeGroup(side);if(!edge)continue;
  // Size first: a collapsed edge keeps this as its expanded size.
  edge.setSize({width:drawer});
  if(only)edge.expand();else edge.collapse();
 }
}
/** Undo collapseSideDocks. Panels the user re-docked or closed meanwhile are left alone.
 * Each original group comes back as its own group (stacked on its side), not merged into tabs. */
export function restoreSideDocks(api:DockviewApi,narrowed:NarrowedDocks){
 type Group=NonNullable<ReturnType<DockviewApi['getPanel']>>['group'];
 const map=api.getPanel('map');const targets=new Map<string,Group>(),sides=new Map<'left'|'right',Group>(),sizes:[Group,number][]=[];
 for(const [id,{side,width,group}] of narrowed){
  const p=api.getPanel(id);
  if(!map||!p||p.group.api.location.type!=='edge')continue;
  const target=targets.get(group);
  if(target){p.api.moveTo({group:target,position:'center',skipSetActive:true});continue}
  const column=sides.get(side);
  p.api.moveTo(column?{group:column,position:'bottom',skipSetActive:true}:{group:map.group,position:side,skipSetActive:true});
  targets.set(group,p.group);
  if(!column){sides.set(side,p.group);if(width>0)sizes.push([p.group,width])}
 }
 // Inserting another column redistributes the earlier one. Restore widths after all columns exist.
 const size=()=>{for(const [g,width] of sizes)if(api.getGroup(g.id)===g&&g.api.location.type==='grid')g.api.setSize({width})};
 size();requestAnimationFrame(size);
 narrowed.clear();
}
/** Preserve the user's outer column widths when a new absolute root group is
 * inserted. Dockview otherwise distributes space over all root siblings. The
 * center document, not Browser/Layers, supplies the space for the new dock. */
function preserveOuterWidths(api:DockviewApi,specs:readonly PanelSpec[],mutate:()=>void){
 const widths=new Map<'left'|'right',{id:string;width:number}>();
 for(const spec of specs){if(!spec.outerDock||widths.has(spec.outerDock))continue;const p=api.getPanel(spec.id);if(p?.group.api.location.type==='grid'&&p.group.api.isVisible&&p.group.width>0)widths.set(spec.outerDock,{id:spec.id,width:p.group.width});}
 mutate();
 for(const {id,width} of widths.values()){const p=api.getPanel(id);if(p?.group.api.location.type==='grid'&&p.group.api.isVisible&&Math.abs(p.group.width-width)>1)p.group.api.setSize({width});}
}
/** New tools join an existing preferred tab group, without moving open panels. */
export function panelPosition(spec:PanelSpec,hasPanel:(id:string)=>boolean,specs:readonly PanelSpec[]=[],hasPeer=hasPanel){
 const peer=spec.dockGroup?specs.find(s=>s.id!==spec.id&&s.dockGroup===spec.dockGroup&&hasPeer(s.id)):undefined;
 if(peer)return {referencePanel:peer.id,direction:'within' as const};
 const reference=spec.referencePanel&&hasPanel(spec.referencePanel)?spec.referencePanel:undefined;
 // A side dock occupies the entire root height, regardless of when a center-bottom dock opens.
 if(spec.outerDock&&(!reference||spec.placement===spec.outerDock))return {direction:spec.outerDock};
 return {referencePanel:reference??'map',direction:(reference?spec.placement:spec.fallbackPlacement??spec.placement)??'within'};
}
function panelSize(initialWidth?:number,initialHeight?:number){
 return {
  ...(initialWidth!==undefined?{initialWidth}:{}),
  ...(initialHeight!==undefined?{initialHeight}:{})
 };
}
// Every panel creation path uses the same renderer, sizing and registration contract.
function addRegisteredPanel(api:DockviewApi,spec:PanelSpec,position?:{referencePanel?:string;direction:PanelPlacement},initialWidth=spec.initialWidth,initialHeight=spec.initialHeight){
 return api.addPanel({id:spec.id,component:spec.id,title:spec.title,renderer:'always',...(position?{position}:{}),...(position?.direction==='within'?{}:panelSize(initialWidth,initialHeight)),minimumWidth:120,minimumHeight:80});
}
// Reposition an already-mounted panel; never replace its renderer to change layout.
function placeRegisteredPanel(api:DockviewApi,panel:DockPanel,pos:{referencePanel?:string;direction:PanelPlacement},spec:PanelSpec){
 const positions={left:'left',right:'right',above:'top',below:'bottom',within:'center'} as const;
 const reference=pos.referencePanel?api.getPanel(pos.referencePanel):undefined;
 if(!pos.referencePanel&&(pos.direction==='left'||pos.direction==='right')){
  const group=api.addGroup({direction:pos.direction});
  panel.api.moveTo({group,position:'center',skipSetActive:true});
 }else{
  if(!reference||panel.id===reference.id)return;
  if(pos.direction!=='within'||panel.group!==reference.group)panel.api.moveTo({group:reference.group,position:positions[pos.direction],skipSetActive:true});
 }
 if(pos.direction!=='within'&&(spec.initialWidth||spec.initialHeight))panel.group.api.setSize({...spec.initialWidth?{width:spec.initialWidth}:{},...spec.initialHeight?{height:spec.initialHeight}:{}});
}
export function initPreset(api:DockviewApi,specs:readonly PanelSpec[],preset:Preset,visiblePanels?:readonly string[]){
 api.clear();
 const add=(id:string,position?:{referencePanel?:string;direction:PanelPlacement},initialWidth?:number,initialHeight?:number)=>{const s=specs.find(x=>x.id===id);if(s)addRegisteredPanel(api,s,position,initialWidth,initialHeight)};
 add('map');
 if(visiblePanels){for(const s of specs)if(s.id!=='map'&&visiblePanels.includes(s.id))add(s.id,panelPosition(s,id=>!!api.getPanel(id),specs),s.initialWidth,s.initialHeight)}
 else if(preset==='studio'){add('layers',{referencePanel:'map',direction:'left'},260);add('inspector',{referencePanel:'layers',direction:'within'},300);add('attributes',{referencePanel:'map',direction:'below'},undefined,220)}
 else {if(preset!=='map'){add('layers',{referencePanel:'map',direction:'left'},240);add('inspector',{referencePanel:'map',direction:'right'},260)}
 if(preset==='analysis')add('attributes',{referencePanel:'map',direction:'below'},undefined,220);}
 for(const s of specs)if(s.persistent&&!api.getPanel(s.id))add(s.id,panelPosition(s,id=>!!api.getPanel(id),specs),s.initialWidth,s.initialHeight);
 api.getPanel('map')?.api.setActive();
}
export function resetPresetInPlace(api:DockviewApi,specs:readonly PanelSpec[],preset:Preset,visiblePanels?:readonly string[],fixed=false){
 const wanted=new Set<string>(['map']);
 if(visiblePanels)for(const id of visiblePanels)wanted.add(id);
 else if(preset==='studio'){wanted.add('layers');wanted.add('inspector');wanted.add('attributes')}
 else if(preset!=='map'){wanted.add('layers');wanted.add('inspector');if(preset==='analysis')wanted.add('attributes')}
 for(const s of specs)if(s.persistent)wanted.add(s.id);
 const map=api.getPanel('map');if(!map)throw Error('Required map panel missing');if(api.hasMaximizedGroup())api.exitMaximizedGroup();
 // Close only optional presentation panels that are outside the target preset.
 for(const panel of [...api.panels]){const spec=specs.find(s=>s.id===panel.id);if(panel.id!=='map'&&!wanted.has(panel.id)&&!spec?.persistent)api.removePanel(panel)}
 const ensure=(id:string)=>{let panel=api.getPanel(id);const spec=specs.find(s=>s.id===id);if(!panel&&spec){addRegisteredPanel(api,spec,panelPosition(spec,id=>!!api.getPanel(id),specs));panel=api.getPanel(id)}return panel};
 const move=(id:string,reference:string|undefined,position:'left'|'right'|'top'|'bottom'|'center',width?:number,height?:number)=>{const panel=ensure(id);if(!panel)return;const ref=reference?api.getPanel(reference):undefined;if(!reference&&(position==='left'||position==='right')){const group=api.addGroup({direction:position});panel.api.moveTo({group,position:'center',skipSetActive:true});}else{if(!ref||panel.id===ref.id)return;panel.api.moveTo({group:ref.group,position,skipSetActive:true});}if(width||height)panel.group.api.setSize({...width?{width}:{},...height?{height}:{}})};
 if(visiblePanels){
  const placed=new Set(['map']);
  for(const spec of specs){
   if(spec.id==='map'||!wanted.has(spec.id))continue;
   const pos=panelPosition(spec,id=>fixed?placed.has(id):wanted.has(id),specs,id=>placed.has(id));
   const panel=ensure(spec.id);
   if(panel)placeRegisteredPanel(api,panel,pos,spec);
   placed.add(spec.id);
  }
 }
 else if(preset==='studio'){move('layers','map','left',260);move('inspector','layers','center',300);move('attributes','map','bottom',undefined,220)}
 else if(preset!=='map'){move('layers','map','left',240);move('inspector','map','right',260);if(preset==='analysis')move('attributes','map','bottom',undefined,220)}
 for(const spec of specs)if(spec.persistent&&spec.id!=='map'&&!api.getPanel(spec.id)){ensure(spec.id)}
 map.api.setActive();
}

/** Restore a scoped presentation without changing the document/session identity.
 * Saved layouts win; a missing or invalid preference falls back to the registered preset.
 * The caller supplies only the panels its current host is allowed to retain. */
export function applyWorkspaceLayout(api:DockviewApi,storage:StorageLike,key:string,specs:readonly PanelSpec[],preset:Preset,visible:readonly string[]){
 const saved=readLayout(storage,key,specs);
 if(saved)try{
  restoreVisibleLayout(api,saved,visible,specs);
  const allowed=new Set(visible);
  for(const spec of specs)if(spec.persistent)allowed.add(spec.id);
  for(const panel of [...api.panels])if(!allowed.has(panel.id))removeDockPanelStable(api,panel);
  for(const spec of specs)if(allowed.has(spec.id)&&!api.getPanel(spec.id))addRegisteredPanel(api,spec,panelPosition(spec,id=>!!api.getPanel(id),specs));
  return 'restored' as const;
 }catch{/* recover presentation in place */}
 resetPresetInPlace(api,specs,preset,visible);
 api.fromJSON(api.toJSON(),{reuseExistingPanels:true});
 return saved?'recovered' as const:'default' as const;
}
export function Workbench({scope,panels,preset='qgis',children,layoutArea,...options}:{scope:Scope;panels:readonly PanelSpec[];layoutArea?:string;preset?:Preset;children?:ReactNode;onReady?:(api:DockviewApi)=>void;onPersistence?:(saved:boolean)=>void;onSettledLayout?:(api:DockviewApi)=>void;canReset?:()=>boolean;locked?:boolean;managed?:boolean;fixedAxis?:'width'|'height';activatePanel?:PanelActivation;visiblePanels?:readonly string[];locale?:WorkbenchLocale;browserPopoutUrl?:string;onWindowBusy?:(busy:boolean)=>void;compact?:boolean;controlsHost?:HTMLElement|null;persistLayout?:boolean;fixedDockOrder?:boolean}){
 const key=layoutKey(scope),legacyKey=legacyLayoutKey(scope),layoutStorageKey=layoutKey({...scope,workspace:areaWorkspace(scope.workspace,layoutArea)});
 // Changing the scoped presentation identity remounts the isolated engine; never share old layout.
 return <ScopedWorkbench key={key} storageKey={key} legacyStorageKey={legacyKey} layoutStorageKey={layoutStorageKey} panels={panels} preset={preset} {...options}>{children}</ScopedWorkbench>
}
function ScopedWorkbench({storageKey,legacyStorageKey,layoutStorageKey,panels,preset,children,onReady,onPersistence,onSettledLayout,canReset,locked=false,managed=false,fixedAxis,activatePanel,visiblePanels,locale='en',browserPopoutUrl,onWindowBusy,compact=false,controlsHost,persistLayout=true,fixedDockOrder=false}:{storageKey:string;legacyStorageKey:string;layoutStorageKey:string;panels:readonly PanelSpec[];preset:Preset;children?:ReactNode;onReady?:(api:DockviewApi)=>void;onPersistence?:(saved:boolean)=>void;onSettledLayout?:(api:DockviewApi)=>void;canReset?:()=>boolean;locked?:boolean;managed?:boolean;fixedAxis?:'width'|'height';activatePanel?:PanelActivation;visiblePanels?:readonly string[];locale?:WorkbenchLocale;browserPopoutUrl?:string;onWindowBusy?:(busy:boolean)=>void;compact?:boolean;controlsHost?:HTMLElement|null;persistLayout?:boolean;fixedDockOrder?:boolean}){
 validateRegistry(panels);
 const bodyRef=useRef<HTMLDivElement>(null);
 const activeLayoutKey=useRef(layoutStorageKey);
 const sizing=useRef(false),dragging=useRef(false),dragAxis=useRef<'width'|'height'>('width');
 const [api,setApi]=useState<DockviewApi|null>(null),[selected,setSelected]=useState('map');const disposables=useRef<{dispose:()=>void}[]>([]),timer=useRef<ReturnType<typeof setTimeout>|undefined>(undefined);
 const [windowBusy,setWindowBusy]=useState(false),[windowNotice,setWindowNotice]=useState('');
 const [userLocked,setUserLocked]=useState(()=>{try{const current=localStorage.getItem(storageKey+':locked'),legacy=current===null?localStorage.getItem(legacyStorageKey+':locked'):null;const value=current??legacy;if(current===null&&legacy!==null){localStorage.setItem(storageKey+':locked',legacy);localStorage.removeItem(legacyStorageKey+':locked')}return value==='1'}catch{return false}});
 const windowFlight=useRef(false);
 const live=useRef({panels,layoutStorageKey,onReady,onPersistence,onWindowBusy,onSettledLayout});live.current={panels,layoutStorageKey,onReady,onPersistence,onWindowBusy,onSettledLayout};
 const reportWindow=(busy:boolean)=>{windowFlight.current=busy;setWindowBusy(busy);live.current.onWindowBusy?.(busy)};
 const effectiveLock=locked||windowBusy||(!fixedAxis&&userLocked);
 const liveLock=useRef(effectiveLock);liveLock.current=effectiveLock;
 const toggleUserLock=()=>{if(locked||windowBusy)return;setUserLocked(v=>{const next=!v;try{localStorage.setItem(storageKey+':locked',next?'1':'0')}catch{/* optional presentation preference */}return next})};
 const priorAxis=useRef(fixedAxis);
 const fixedState=useRef(fixedAxis);
 fixedState.current=fixedAxis;
 const sizeKey=(axis:'width'|'height',id:string)=>storageKey+':size:'+axis+':'+id;
 const restoreSizes=(a:DockviewApi,axis:'width'|'height')=>{
  for(const spec of live.current.panels){
   const panel=a.getPanel(spec.id);
   if(!panel||spec.document)continue;
   const dimensions: ('width'|'height')[]=axis==='width'&&spec.resizeHeight?['width','height']:[axis];
   for(const dimension of dimensions){
    let size=dimension==='width'?spec.initialWidth:spec.initialHeight;
    if(persistLayout)try{const saved=Number(localStorage.getItem(sizeKey(dimension,spec.id)));if(saved>0&&finite(saved))size=saved}catch{/* optional preference */}
    if(size)panel.group.api.setSize({[dimension]:size});
   }
  }
 };
 const registryIds=panels.map(s=>s.id).sort().join('|');
 const registry=useMemo(()=>Object.fromEntries(registryIds.split('|').map(id=>[id,RegisteredPanel])),[registryIds]);
 const specs=new Map(panels.map(s=>[s.id,s]));
 // A narrow-host layout is derived from the saved wide one; never persist it.
 // `seen`: panels present while narrow; only panels not yet seen (newly opened tools) become drawers,
 // so a user's own docking on a phone is never overridden and a closed-then-reopened tool is new again.
 const narrowed=useRef<NarrowedDocks>(new Map()),narrowMode=useRef(false),seen=useRef(new Set<string>());
 // A settled wide snapshot keeps pre-shrink widths even when Dockview has already laid out its host.
 const lastWide=useRef<{layout:SerializedDockview;widths:Map<string,number>}|null>(null);
 // A layout loaded from JSON or reset replaces the one the narrow state was derived from.
 const forgetNarrow=(a:DockviewApi)=>{lastWide.current=null;narrowMode.current=false;narrowed.current.clear();seen.current.clear();wideLayouts.delete(a)};
 const persist=(a:DockviewApi)=>{if(windowFlight.current||a.getPopouts().length||hidden.current.size||narrowMode.current||(bodyRef.current&&bodyRef.current.clientWidth<NARROW_WORKBENCH_WIDTH))return;live.current.onSettledLayout?.(a);if(!persistLayout||fixedState.current||a.hasMaximizedGroup()||activeLayoutKey.current!==live.current.layoutStorageKey)return;try{const saved=saveLayout(localStorage,activeLayoutKey.current,a.toJSON(),live.current.panels);live.current.onPersistence?.(saved)}catch{live.current.onPersistence?.(false)}};
 // Constraints and persistence run after the gesture/host resize settles, never
 // while Dockview is applying a pointer delta. A constraint cannot schedule itself.
 const settle=(a:DockviewApi)=>{clearTimeout(timer.current);timer.current=setTimeout(()=>{const host=bodyRef.current;if(!host||dragging.current||sizing.current||!host.clientWidth||!host.clientHeight)return;sizing.current=true;try{
  // Only on crossing the threshold, so a dock the user re-pins on a phone stays put.
  // A lock blocks narrowing, never the way back to the user's wide layout.
  if(!fixedState.current&&!fixedDockOrder){
   const narrow=host.clientWidth<NARROW_WORKBENCH_WIDTH,drawer=narrowDrawerWidth(host.clientWidth),free=!liveLock.current;
   if(narrow&&!wideLayouts.has(a))wideLayouts.set(a,lastWide.current?.layout??a.toJSON());
   if(!narrow){
    wideLayouts.delete(a);
    if(narrowMode.current){
     narrowMode.current=false;
     seen.current.clear();
     restoreSideDocks(a,narrowed.current);
    }
   }
   else if(free&&!narrowMode.current){narrowMode.current=true;collapseSideDocks(a,live.current.panels,narrowed.current,drawer,undefined,id=>lastWide.current?.widths.get(id));seen.current=new Set(a.panels.map(p=>p.id))}
   // A tool opened on a phone (added, or a hidden managed group shown) becomes an open drawer
   // instead of squeezing the map.
   else if(free){
    const map=a.getPanel('map')?.group;
    const opened=new Set(a.groups.filter(g=>g!==map&&g.api.location.type==='grid'&&g.api.isVisible).flatMap(g=>g.panels.map(p=>p.id)).filter(id=>!seen.current.has(id)));
    if(opened.size)collapseSideDocks(a,live.current.panels,narrowed.current,drawer,opened);
    for(const p of a.panels)seen.current.add(p.id);
   }
  }
  constrainWorkbench(a,host.clientWidth,host.clientHeight,live.current.panels,!!fixedState.current||fixedDockOrder);
  if(host.clientWidth>=NARROW_WORKBENCH_WIDTH&&!narrowMode.current&&!a.hasMaximizedGroup()&&!a.getPopouts().length&&!hidden.current.size){
   const map=a.getPanel('map')?.group,widths=new Map<string,number>();for(const g of a.groups)if(g!==map&&g.api.location.type==='grid'&&g.api.isVisible)for(const p of g.panels)widths.set(p.id,g.width);
   lastWide.current={layout:a.toJSON(),widths};
  }
 }finally{sizing.current=false}persist(a)},180)};
 // The map can occupy the whole group without a redundant tab strip. Restore
 // the native header as soon as another document joins that group.
 const syncMapHeader=(a:DockviewApi)=>{
  if(fixedState.current)return;
  const spec=live.current.panels.find(s=>s.id==='map');
  const group=a.getPanel('map')?.group;
  if(!group||spec?.hideHeaderWhenAlone===undefined)return;
  const hide=spec.hideHeaderWhenAlone&&group.api.location.type==='grid'&&group.panels.length===1;
  if(group.header.hidden!==hide)group.header.hidden=hide;
 };
 const ready=({api:a}:DockviewReadyEvent)=>{for(const d of disposables.current)d.dispose();disposables.current=[];
  let restored=false;if(!fixedAxis)try{let layout=readLayout(localStorage,activeLayoutKey.current,panels),migrated=false;if(!layout&&activeLayoutKey.current===storageKey&&legacyStorageKey!==storageKey){layout=readLayout(localStorage,legacyStorageKey,panels);migrated=!!layout}if(layout){a.fromJSON(layout);restored=true;if(migrated&&saveLayout(localStorage,storageKey,a.toJSON(),panels))localStorage.removeItem(legacyStorageKey)}}catch{/* fallback */}
  if(!restored)initPreset(a,panels,preset,visiblePanels);
  syncMapHeader(a);
  disposables.current.push(a.onDidLayoutChange(()=>{syncMapHeader(a);if(!sizing.current&&!dragging.current)settle(a)}));
  disposables.current.push(a.onDidLayoutFromJSON(()=>{forgetNarrow(a);settle(a)}));
  // A closed tool is new again when reopened; checked after the event so a move between groups is not a close.
  disposables.current.push(a.onDidRemovePanel(p=>{const id=p.id;queueMicrotask(()=>{if(!a.getPanel(id))seen.current.delete(id)})}));  disposables.current.push(a.onDidRemovePopoutGroup(()=>{if(!a.getPopouts().length){reportWindow(false);setWindowNotice('');clearTimeout(timer.current);timer.current=setTimeout(()=>persist(a),120)}}));
  setApi(a);live.current.onReady?.(a);persist(a);
 };
 // The Dockview React child applies its component options before this host effect.
 // Registry revocation is not a user layout action and must also work while locked.
 useEffect(()=>{
  if(!api)return;
  const available=new Map(panels.map(s=>[s.id,s]));let changed=false;
  for(const id of api.panels.map(p=>p.id)){
   const p=api.getPanel(id);if(!p)continue;
   const spec=available.get(id);
   if(!spec||(managed&&visiblePanels&&!spec.persistent&&!visiblePanels.includes(id))){
    changed=true;if(fixedDockOrder)preserveOuterWidths(api,panels,()=>removeDockPanelStable(api,p));else api.removePanel(p);
   }else if(p.api.title!==spec.title)p.api.setTitle(spec.title);
  }
  for(const s of panels){
   if(api.getPanel(s.id)||(!s.persistent&&!(managed&&visiblePanels?.includes(s.id))))continue;
   changed=true;{const position=panelPosition(s,id=>!!api.getPanel(id),panels);const add=()=>addRegisteredPanel(api,s,position);if(fixedDockOrder&&s.outerDock&&!position.referencePanel)preserveOuterWidths(api,panels,add);else add()};
  }
  if(fixedAxis){
   if(priorAxis.current!==fixedAxis)resetPresetInPlace(api,panels,preset,visiblePanels,true);
   priorAxis.current=fixedAxis;
   for(const group of api.groups)group.header.hidden=true;
   restoreSizes(api,fixedAxis);
   settle(api);
  }else{
   syncMapHeader(api);
   // Registry adds/removes emit no layout-change event; settle so a tool opened on a phone becomes a drawer.
   if(changed)settle(api);
  }
  let pruned=false;for(const id of hidden.current)if(!api.getGroup(id)){hidden.current.delete(id);pruned=true}if(pruned){setHiddenGroups([...hidden.current]);clearTimeout(timer.current);timer.current=setTimeout(()=>persist(api),120)}
 },[api,panels,managed,visiblePanels,fixedAxis,fixedDockOrder]);
 useEffect(()=>()=>{clearTimeout(timer.current);for(const d of disposables.current)d.dispose();disposables.current=[]},[]);
 // Dockview's renderer overlays must be laid out when the host shrinks as well as grows.
 useEffect(()=>{const host=bodyRef.current;if(!api||!host)return;let frame=0,lastWidth=-1,lastHeight=-1;
  const resize=()=>{if(frame)return;frame=requestAnimationFrame(()=>{frame=0;const w=host.clientWidth,h=host.clientHeight;if(!w||!h||(w===lastWidth&&h===lastHeight))return;if(!fixedState.current&&!fixedDockOrder&&lastWidth>=NARROW_WORKBENCH_WIDTH&&w<NARROW_WORKBENCH_WIDTH&&!wideLayouts.has(api))wideLayouts.set(api,lastWide.current?.layout??api.toJSON());lastWidth=w;lastHeight=h;api.layout(w,h);settle(api)})};
  const start=(e:PointerEvent)=>{if(e.button!==0||!(e.target instanceof Element)||!e.target.closest('.dv-sash'))return;if(liveLock.current){e.preventDefault();e.stopImmediatePropagation();return}dragging.current=true;dragAxis.current=e.target.closest('.dv-split-view-container')?.classList.contains('dv-horizontal')?'width':'height';clearTimeout(timer.current)};
  const finish=()=>{
   if(!dragging.current)return;
   dragging.current=false;
   const axis=dragAxis.current;
   if(fixedState.current&&persistLayout)try{
    for(const spec of live.current.panels){
     const panel=api.getPanel(spec.id);
     if(panel&&!spec.document&&(axis===fixedState.current||spec.resizeHeight))localStorage.setItem(sizeKey(axis,spec.id),String(panel.group[axis]));
    }
   }catch{/* optional preference */}
   settle(api);
  };
  host.addEventListener('pointerdown',start,true);window.addEventListener('pointerup',finish);window.addEventListener('pointercancel',finish);window.addEventListener('blur',finish);
  const observer=new ResizeObserver(resize);observer.observe(host);resize();return()=>{cancelAnimationFrame(frame);observer.disconnect();host.removeEventListener('pointerdown',start,true);window.removeEventListener('pointerup',finish);window.removeEventListener('pointercancel',finish);window.removeEventListener('blur',finish);dragging.current=false}
 },[api]);
 // Dockview 8.x sashes are pointer-only. Add separator semantics and route keyboard
 // resizing back through Dockview's own pointer primitive so constraints stay canonical.
 useEffect(()=>{const host=bodyRef.current;if(!api||!host)return;const cleanups=new Map<HTMLElement,()=>void>();
  const bind=(sash:HTMLElement)=>{if(cleanups.has(sash))return;const split=sash.closest<HTMLElement>(".dv-split-view-container");const horizontal=!!split?.classList.contains("dv-horizontal");sash.setAttribute("role","separator");sash.setAttribute("aria-orientation",horizontal?"vertical":"horizontal");sash.setAttribute("aria-label",locale==="vi"?"Thay đổi kích thước bảng":"Resize panel");sash.tabIndex=0;
   const key=(e:KeyboardEvent)=>{if(effectiveLock)return;const delta=horizontal?(e.key==="ArrowLeft"?-16:e.key==="ArrowRight"?16:0):(e.key==="ArrowUp"?-16:e.key==="ArrowDown"?16:0);if(!delta)return;e.preventDefault();e.stopPropagation();const b=sash.getBoundingClientRect(),x=b.left+b.width/2,y=b.top+b.height/2;const init={bubbles:true,cancelable:true,pointerId:1,pointerType:"mouse",buttons:1,clientX:x,clientY:y};sash.dispatchEvent(new PointerEvent("pointerdown",init));document.dispatchEvent(new PointerEvent("pointermove",{...init,clientX:x+(horizontal?delta:0),clientY:y+(horizontal?0:delta)}));document.dispatchEvent(new PointerEvent("pointerup",{...init,buttons:0,clientX:x+(horizontal?delta:0),clientY:y+(horizontal?0:delta)}));};
   sash.addEventListener("keydown",key);cleanups.set(sash,()=>sash.removeEventListener("keydown",key));};
  const sync=()=>host.querySelectorAll<HTMLElement>(".dv-sash").forEach(bind);sync();const mutation=new MutationObserver(sync);mutation.observe(host,{childList:true,subtree:true});return()=>{mutation.disconnect();for(const dispose of cleanups.values())dispose();cleanups.clear()};
 },[api,locale,effectiveLock]);
 const t=labels[locale];
 const options=managed&&visiblePanels?panels.filter(p=>visiblePanels.includes(p.id)):panels;
 const activeSelection=options.some(p=>p.id===selected)?selected:'map';
 const find=()=>api?.getPanel(activeSelection);
 const queuePersist=()=>{if(!api)return;clearTimeout(timer.current);timer.current=setTimeout(()=>persist(api),120)};
 const [hiddenGroups,setHiddenGroups]=useState<string[]>([]);
 const hidden=useRef(new Set<string>());
 const collapseGroup=()=>{const p=find();if(!api||effectiveLock||!p||p.group.api.location.type!=='grid'||p.group.panels.some(x=>specs.get(x.id)?.persistent))return;const id=p.group.id;hidden.current.add(id);p.group.api.setVisible(false);setHiddenGroups([...hidden.current])};
 const revealGroup=(id:string)=>{if(!api||effectiveLock)return;api.getGroup(id)?.api.setVisible(true);hidden.current.delete(id);setHiddenGroups([...hidden.current])};
 const revealAll=()=>{if(!api)return;for(const id of hidden.current)api.getGroup(id)?.api.setVisible(true);hidden.current.clear();setHiddenGroups([])};
 // One path for host commands and layout controls; managed content is authorized by its host.
 const requestPanel=(request:PanelActivation)=>{
  if(!api)return;
  const spec=specs.get(request.id);
  if(!spec||(managed&&visiblePanels&&!spec.persistent&&!visiblePanels.includes(spec.id)))return;
  let panel=api.getPanel(spec.id);
  if(!panel){
   if(!request.openIfMissing||managed||liveLock.current)return;
   const position=panelPosition(spec,id=>!!api.getPanel(id),panels);
   panel=addRegisteredPanel(api,spec,position);
  }
  if(hidden.current.has(panel.group.id)){
   if(liveLock.current)return;
   revealGroup(panel.group.id);
  }
  const location=panel.group.api.location;
  if(location.type==='edge'&&liveLock.current)return;
  if(request.maximize===false&&api.hasMaximizedGroup())api.exitMaximizedGroup();
  if(location.type==='edge')api.getEdgeGroup(location.position)?.expand();
  panel.api.setActive();
  if(request.maximize===true&&location.type==='grid'&&!panel.api.isMaximized())api.maximizeGroup(panel);
 };
 const requestRef=useRef(requestPanel);requestRef.current=requestPanel;
 // A work area is a presentation scope, not a document identity. Switch the
 // saved layout in-place so the map, edit draft, job and native view survive.
 useEffect(()=>{
  if(!api||!persistLayout||fixedAxis||effectiveLock||activeLayoutKey.current===layoutStorageKey)return;
  if(api.getPopouts().length||hidden.current.size){setWindowNotice(locale==='vi'?'Hiện các nhóm đang ẩn và gắn lại cửa sổ trước khi đổi bố cục.':'Reveal hidden groups and rejoin windows before switching layouts.');return}
  const oldKey=activeLayoutKey.current;
  const allowed=managed&&visiblePanels?visiblePanels:api.panels.filter(p=>specs.has(p.id)).map(p=>p.id);
  if(!api.hasMaximizedGroup())try{saveLayout(localStorage,oldKey,persistableLayout(api),panels)}catch{/* optional presentation storage */}
  if(api.hasMaximizedGroup())api.exitMaximizedGroup();
  activeLayoutKey.current=layoutStorageKey;
  try{
   const result=applyWorkspaceLayout(api,localStorage,layoutStorageKey,panels,preset,allowed);
   setWindowNotice(result==='recovered'?(locale==='vi'?'Đã khôi phục bố cục an toàn.':'Recovered a safe layout.'):'');
   persist(api);
   if(activatePanel)requestRef.current(activatePanel);
  }catch{
   activeLayoutKey.current=oldKey;
   setWindowNotice(locale==='vi'?'Không thể đổi bố cục.':'Unable to switch layouts.');
  }
 },[api,layoutStorageKey,effectiveLock,hiddenGroups,windowBusy,panels,managed,visiblePanels]);
 useEffect(()=>{
  if(!api||!activatePanel)return;
  requestRef.current(activatePanel);
  if(managed){
   let active=true;
   const added=api.onDidAddPanel(p=>{if(p.id===activatePanel.id)queueMicrotask(()=>{if(active&&api.getPanel(p.id)===p)requestRef.current(activatePanel)})});
   return ()=>{active=false;added.dispose()};
  }
 },[api,activatePanel,managed]);
 const open=()=>{if(!effectiveLock)requestPanel({id:activeSelection,openIfMissing:true})};
 const move=(direction:'left'|'right'|'bottom'|'center')=>{const p=find(),map=api?.getPanel('map');if(!effectiveLock&&p&&map&&p.id!==map.id){if(hidden.current.has(p.group.id))revealGroup(p.group.id);p.api.moveTo({group:map.group,position:direction})}};
 const float=()=>{const p=find();if(!effectiveLock&&p&&api&&p.id!=='map'){if(hidden.current.has(p.group.id))revealGroup(p.group.id);api.addFloatingGroup(p,{width:300,height:220,x:24,y:24})}};
 const edgeFor=(p:NonNullable<ReturnType<typeof find>>):EdgeGroupPosition=>{const spec=specs.get(p.id);return spec?.placement==='left'?'left':spec?.placement==='below'?'bottom':spec?.placement==='right'?'right':'right'};
 const autoHide=()=>{const p=find();if(!api||effectiveLock||!p||p.id==='map'||p.group.panels.some(x=>specs.get(x.id)?.persistent))return;if(hidden.current.has(p.group.id))revealGroup(p.group.id);if(p.group.api.location.type==='edge'){p.group.api.collapse();return}const edge=edgeFor(p);api.revealEdgeGroupWithData(edge,{groupId:p.group.id},{autoHide:false});api.getEdgeGroup(edge)?.collapse();queuePersist()};
 const pinEdge=()=>{const p=find(),map=api?.getPanel('map');if(!api||effectiveLock||!p||!map||p.group.api.location.type!=='edge')return;const edge=p.group.api.location.position;const position=edge==='top'?'top':edge==='bottom'?'bottom':edge==='left'?'left':'right';p.api.moveTo({group:map.group,position});p.api.setActive();queuePersist()};
 const selectedSpec=specs.get(activeSelection);
 const popout=async()=>{
  const p=find();
  if(!api||!p||!browserPopoutUrl||effectiveLock||windowFlight.current||hidden.current.size||!selectedSpec?.readOnlyPopout)return;
  if(p.group.panels.length!==1){setWindowNotice(locale==='vi'?'Gắn khung riêng trước khi tách cửa sổ.':'Dock the panel separately before detaching.');return}
  try{
   const url=new URL(browserPopoutUrl,location.href);
   if(url.origin!==location.origin||!['https:','http:'].includes(url.protocol)||url.search||url.hash)throw Error('Invalid popout origin');
   persist(api);reportWindow(true);
   const width=Math.min(560,Math.max(320,screen.availWidth)),height=Math.min(480,Math.max(240,screen.availHeight));
   const opened=await api.addPopoutGroup(p,{popoutUrl:url.href,position:{left:Math.max(0,screen.availWidth-width),top:0,width,height}});
   if(!opened){reportWindow(false);setWindowNotice(locale==='vi'?'Trình duyệt không mở được cửa sổ.':'Unable to open window.')}
  }catch{reportWindow(false);setWindowNotice(locale==='vi'?'Không thể tách cửa sổ.':'Unable to detach window.')}
 };
 const rejoin=()=>{if(api)for(const w of api.getPopouts())w.window.close()};
 const layoutControls=<><Select aria-label={t.panel} value={activeSelection} onChange={e=>setSelected(e.target.value)}>{options.map(p=><option key={p.id} value={p.id}>{p.title}</option>)}</Select>
 <Button disabled={effectiveLock} onClick={open}>{t.open}</Button>{!fixedDockOrder&&<><Button disabled={effectiveLock} onClick={()=>move('left')}>{t.left}</Button><Button disabled={effectiveLock} onClick={()=>move('right')}>{t.right}</Button><Button disabled={effectiveLock} onClick={()=>move('bottom')}>{t.bottom}</Button><Button disabled={effectiveLock} onClick={()=>move('center')}>{t.tab}</Button><Button disabled={effectiveLock} onClick={float}>{t.float}</Button><Button disabled={effectiveLock||!find()||find()?.id==='map'||!!find()?.group.panels.some(x=>specs.get(x.id)?.persistent)} onClick={autoHide}>{t.autoHide}</Button>{find()?.group.api.location.type==='edge'&&<Button disabled={effectiveLock} onClick={pinEdge}>{t.pin}</Button>}</>}
 <Button disabled={effectiveLock} onClick={()=>{const p=find();if(p)p.api.isMaximized()?p.api.exitMaximized():p.api.maximize()}}>{t.maximize}</Button>
 <Button disabled={locked||windowBusy} aria-pressed={userLocked} onClick={toggleUserLock}>{locale==='vi'?(userLocked?'Mở khóa bố cục':'Khóa bố cục'):(userLocked?'Unlock layout':'Lock layout')}</Button><Button disabled={effectiveLock||!canReset} onClick={()=>{if(!effectiveLock&&api&&canReset?.()===true){revealAll();forgetNarrow(api);resetPresetInPlace(api,panels,preset,visiblePanels,fixedDockOrder);settle(api)}}}>{t.reset}</Button>{!fixedDockOrder&&<><Button disabled={effectiveLock} onClick={collapseGroup}>{locale==='vi'?'Ẩn nhóm':'Hide group'}</Button>{hiddenGroups.length>0&&<Button disabled={effectiveLock} onClick={revealAll}>{locale==='vi'?'Hiện nhóm đã ẩn':'Show hidden groups'}</Button>}{browserPopoutUrl&&<Button disabled={effectiveLock||!selectedSpec?.readOnlyPopout} onClick={()=>void popout()}>{locale==='vi'?'Tách cửa sổ':'Detach window'}</Button>}{windowBusy&&<Button onClick={rejoin}>{locale==='vi'?'Gắn lại cửa sổ':'Rejoin window'}</Button>}</>}</>;
 const keyHandler=(e:ReactKeyboardEvent)=>{if(e.target instanceof HTMLInputElement||e.target instanceof HTMLTextAreaElement||!e.altKey||!e.shiftKey||effectiveLock||fixedDockOrder)return;const actions:Record<string,()=>void>={ArrowLeft:()=>move("left"),ArrowRight:()=>move("right"),ArrowDown:()=>move("bottom"),ArrowUp:()=>move("center")};const action=actions[e.key];if(action){e.preventDefault();e.stopPropagation();action()}};
 const toolbar=<div className="ovg-workbench-tools" role="toolbar" aria-label={locale==='vi'?'Bố cục không gian làm việc':'Workspace layout'} onKeyDown={keyHandler}>{managed&&!compact?<details data-surface="popover" className="ovg-workbench-window-menu"><summary>{locale==='vi'?'Cửa sổ':'Window'}</summary><div>{layoutControls}</div></details>:layoutControls}{windowNotice&&<small role='status'>{windowNotice}</small>}{children}</div>;
 const compactMenu=<details data-surface="popover" className="ovg-workbench-compact"><summary>{locale==='vi'?'Bố cục bảng':'Panel layout'}</summary>{toolbar}</details>;
 const controls=compact?(controlsHost?createPortal(managed?<Popover label={locale==='vi'?'Bố cục':'Layout'} title={locale==='vi'?'Cấu hình bố cục':'Layout configuration'}>{toolbar}</Popover>:compactMenu,controlsHost):compactMenu):toolbar;
 // Dockview updateOptions() performs a full layout, including restoring stale
 // split proportions. Never change option identity merely because a map renders.
 const tabMenuRef=useRef<NonNullable<IDockviewReactProps['getTabContextMenuItems']>>(()=>[]);
 tabMenuRef.current=({panel})=>{
  if(fixedAxis||effectiveLock||!api)return [];
  const map=api.getPanel('map'),spec=specs.get(panel.id);
  const items:Array<{label:string;action:()=>void}>=[];
  const add=(label:string,action:()=>void)=>items.push({label,action:()=>{
   if(!liveLock.current&&api.getPanel(panel.id)===panel)action();
  }});
  add(t.open,()=>panel.api.setActive());
  add(t.maximize,()=>panel.api.isMaximized()?panel.api.exitMaximized():panel.api.maximize());
  if(!fixedDockOrder&&map&&panel.id!=='map'){
   const location=panel.group.api.location;
   if(location.type==='edge'){
    add(t.pin,()=>panel.api.moveTo({group:map.group,position:location.position}));
   }else{
    add(t.left,()=>panel.api.moveTo({group:map.group,position:'left'}));
    add(t.right,()=>panel.api.moveTo({group:map.group,position:'right'}));
    add(t.bottom,()=>panel.api.moveTo({group:map.group,position:'bottom'}));
    add(t.tab,()=>panel.api.moveTo({group:map.group,position:'center'}));
    add(t.float,()=>api.addFloatingGroup(panel,{width:300,height:220,x:24,y:24}));
    if(!panel.group.panels.some(p=>specs.get(p.id)?.persistent))add(t.autoHide,()=>{
     const edge=edgeFor(panel);
     api.revealEdgeGroupWithData(edge,{groupId:panel.group.id},{autoHide:false});
     api.getEdgeGroup(edge)?.collapse();
     queuePersist();
    });
   }
  }
  if(spec&&!spec.persistent&&!spec.closeDisabled&&(!managed||spec.onRequestClose))add(t.close+panel.title,()=>{if(managed)spec.onRequestClose?.();else panel.api.close()});
  return items;
 };
 const stableTabMenu=useMemo<NonNullable<IDockviewReactProps['getTabContextMenuItems']>>(()=>args=>tabMenuRef.current(args),[]);
 return <RegistryContext.Provider value={specs}><HeaderContext.Provider value={{locked:effectiveLock,managed,locale}}><section className="ovg-workbench">{!fixedAxis&&controls}
 <div ref={bodyRef} className="ovg-workbench-body" data-layout-locked={effectiveLock}><DockviewReact disableAutoResizing {...(fixedDockOrder?{proportionalLayout:false}:{})} components={registry} defaultTabComponent={WorkbenchTab} onReady={ready} theme={workbenchTheme} floatingGroupBounds="boundedWithinViewport" getTabContextMenuItems={stableTabMenu} {...(fixedAxis||fixedDockOrder?{disableFloatingGroups:true}:{})} disableDnd={!!fixedAxis||fixedDockOrder||effectiveLock} /></div></section></HeaderContext.Provider></RegistryContext.Provider>
}
