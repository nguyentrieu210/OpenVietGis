import {useEffect,useRef,useState} from 'react';
import {Workbench,restoreVisibleLayout,persistableLayout,type PanelSpec} from '../src/workbench';
import type {DockviewApi} from 'dockview-react';
import type {IDockviewPanelProps} from 'dockview-react';
let mounts=0;
function MapPanel({api}:IDockviewPanelProps){
 const [count,setCount]=useState(0),[mount]=useState(()=>++mounts);const canvas=useRef<HTMLCanvasElement>(null);
 useEffect(()=>{const el=canvas.current!;const resize=()=>{const r=el.getBoundingClientRect();if(r.width&&r.height){el.width=r.width;el.height=r.height;const c=el.getContext('2d');if(c){c.fillStyle='#1565a9';c.fillRect(0,0,el.width,el.height)}}};const obs=new ResizeObserver(resize);obs.observe(el);resize();return()=>obs.disconnect()},[]);
 return <div data-testid="map-panel" data-mount={mount} style={{height:'100%',display:'flex',flexDirection:'column'}}><button onClick={()=>setCount(c=>c+1)}>Edit {count}</button><button onClick={()=>api.setActive()}>Activate map</button><canvas ref={canvas} style={{flex:1,minHeight:0,width:'100%'}}/></div>;
}
function Simple({api}:IDockviewPanelProps){
 const [failed,setFailed]=useState(false);
 if(failed)throw Error('Inspector render test');
 return <div data-testid={api.id+'-panel'}>{api.title} content
  {api.id==='inspector'&&<button onClick={()=>setFailed(true)}>Fail inspector</button>}
  {api.id==='inspector'&&<input aria-label="Inspector draft"/>}
 </div>;
}
const panels:PanelSpec[]=[{id:'map',title:'Map',render:MapPanel,persistent:true},{id:'layers',title:'Layers',render:Simple},{id:'inspector',title:'Inspector',render:Simple},{id:'attributes',title:'Attributes',render:Simple,placement:'below',referencePanel:'map',initialHeight:220}];
export function WorkbenchDemo(){
 const [workspace,setWorkspace]=useState('gis'),[account,setAccount]=useState('a'),[saved,setSaved]=useState(false),[installed,setInstalled]=useState(false),[locked,setLocked]=useState(false),[edges,setEdges]=useState('');
 const [layoutArea,setLayoutArea]=useState('gis');
 const [focusRequest,setFocusRequest]=useState<{id:string;openIfMissing:boolean}>();
 const apiRef=useRef<DockviewApi|null>(null);
 const captured=useRef<ReturnType<DockviewApi['toJSON']>|null>(null);
 const grouped=new URLSearchParams(location.search).has('groupedTools');
 const groupedPanels:PanelSpec[]=[...panels.map(p=>p.id==='inspector'?{...p,dockGroup:'tools'}:p.id==='attributes'?{...p,dockGroup:'results',placement:'below' as const}:p),
  ...Array.from({length:6},(_,i):PanelSpec=>({id:'tool-'+i,title:'Tool '+i,render:Simple,placement:'right',dockGroup:'tools',initialWidth:300})),
  {id:'result-1',title:'Result 1',render:Simple,placement:'below',dockGroup:'results',initialHeight:180},
  {id:'result-2',title:'Result 2',render:Simple,placement:'below',dockGroup:'results',initialHeight:180}];
 const base=new URLSearchParams(location.search).has('persistentPlacement')?[...panels,{id:'processing',title:'Processing',render:Simple,persistent:true,placement:'right' as const,initialWidth:300}]:grouped?groupedPanels:panels;
 const dynamic=installed?[...base,{id:'plugin:survey:results',title:'Survey results',render:Simple,placement:'right' as const}]:base;
 const studioPreset=new URLSearchParams(location.search).has('studioPreset');
 return <div style={{height:'98vh'}}><Workbench scope={{account,project:'p1',workspace}} panels={dynamic} layoutArea={layoutArea} activatePanel={focusRequest} preset={studioPreset?'studio':'qgis'} locked={locked} canReset={()=>true} onReady={api=>{apiRef.current=api}} onPersistence={new URLSearchParams(location.search).has('noPersistenceCallback')?undefined:setSaved}><button onClick={()=>setWorkspace(w=>w==='gis'?'alternate':'gis')}>Switch workspace</button>{new URLSearchParams(location.search).has('areaLayout')&&<button onClick={()=>setLayoutArea(a=>a==='gis'?'data':'gis')}>Switch area</button>}{new URLSearchParams(location.search).has('commandFocus')&&<button onClick={()=>setFocusRequest({id:'attributes',openIfMissing:true})}>Open attributes via command</button>}<button onClick={()=>setAccount(a=>a==='a'?'b':'a')}>Switch account</button><button onClick={()=>setInstalled(x=>!x)}>Toggle plugin</button><button onClick={()=>{const api=apiRef.current;if(api)setEdges(JSON.stringify(persistableLayout(api).edgeGroups??{}))}}>Read saved form</button><output data-testid="saved-edges">{edges}</output><button onClick={()=>setLocked(x=>!x)}>Toggle lock</button><button onClick={()=>{const api=apiRef.current;if(api){const layout=api.toJSON();api.fromJSON(layout,{reuseExistingPanels:true})}}}>Roundtrip layout</button>{new URLSearchParams(location.search).has("captureLayout")&&<><button onClick={()=>{captured.current=apiRef.current?.toJSON()??null}}>Capture layout</button><button onClick={()=>{const api=apiRef.current;if(api&&captured.current)restoreVisibleLayout(api,captured.current,api.panels.map(panel=>panel.id))}}>Restore captured layout</button></>}<output data-testid="saved">{saved?'saved':'not saved'}</output></Workbench></div>;
}
