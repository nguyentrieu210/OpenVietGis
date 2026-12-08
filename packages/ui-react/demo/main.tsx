import '../src/arco-theme';
import {HostedDialog} from '../src/hosted-dialog';
import {useState,useRef,lazy,Suspense} from 'react';
import {createRoot} from 'react-dom/client';
import {Button,Input,Select,Textarea,Field,Actions,TableScroll,Checkbox,Switch,Tabs} from '../src/primitives';
import {Dialog,Menu,Popover,Tooltip} from '../src/overlays';
import '../../design-tokens/generated/tokens.css';
import '../src/styles.css';
import '../src/compat.css';
import * as Compat from '../src/compat';
const PlatformDemo=lazy(()=>import('./platform-demo').then(m=>({default:m.PlatformDemo})));
const GisDemo=lazy(()=>import('./gis-demo').then(m=>({default:m.GisDemo})));
const FrameDemo=lazy(()=>import('./frame-demo').then(m=>({default:m.FrameDemo})));
const WindowsDemo=lazy(()=>import('./windows-demo').then(m=>({default:m.WindowsDemo})));
const WorkbenchDemo=lazy(()=>import('./workbench-demo').then(m=>({default:m.WorkbenchDemo})));
function App(){
 const [open,setOpen]=useState(false),[checked,setChecked]=useState(false),[enabled,setEnabled]=useState(false),[tab,setTab]=useState('a'),[action,setAction]=useState('none');
 return <main style={{padding:16,display:'grid',gap:16,color:'var(--ovg-ui-ink)',background:'var(--ovg-ui-surface)'}}>
 <Actions><Button onClick={()=>setOpen(true)}>Open dialog</Button><Menu label="Actions menu" items={[{id:'a',label:'Run command',onSelect:()=>setAction('run')},{id:'b',label:'Forbidden command',disabled:true,onSelect:()=>setAction('forbidden')}]}/><Popover label="Options" title="Options panel"><Button>Option A</Button></Popover><Tooltip label="Map information">Help</Tooltip><Button onClick={()=>document.documentElement.dataset.ovgTheme='dark'}>Dark</Button></Actions>
 <output aria-label="Last action">{action}</output>
 <Checkbox label="Select layer" checked={checked} onChange={setChecked}/><Switch label="Show layer" checked={enabled} onChange={setEnabled}/>
 <Tabs label="Workspace tabs" value={tab} onChange={setTab} items={[{id:'a',label:'Map',content:<p>Map panel</p>},{id:'b',label:'Attributes',content:<p>Attribute panel</p>}]}/>
 <Dialog open={open} onOpenChange={setOpen} title="Layer properties" description="Edit layer" footer={<Button variant="primary" onClick={()=>setOpen(false)}>Save</Button>}><div style={{display:'grid',gap:12}}>
 <Field label="Layer name" hint="Required" error="Invalid name">{attrs=><Input {...attrs}/>}</Field>
 <Field label="Geometry">{attrs=><Select {...attrs}><option>Point</option><option>Polygon</option></Select>}</Field>
 <Field label="Notes">{attrs=><Textarea {...attrs}/>}</Field>
 <TableScroll><table style={{minWidth:900}}><tbody><tr><td>Wide attribute data</td></tr></tbody></table></TableScroll>
 </div></Dialog></main>;
}
function CompatDemo(){
 const [tab,setTab]=useState<'a'|'b'>('a'),[submitted,setSubmitted]=useState(0),[value,setValue]=useState('');const scroll=useRef<HTMLDivElement>(null);
 return <main><form onSubmit={e=>{e.preventDefault();setSubmitted(n=>n+1)}}><Compat.Field label="Name"><Compat.Input value={value} onChange={e=>setValue(e.target.value)} required/></Compat.Field><Compat.Button>Ordinary</Compat.Button><Compat.Button variant="primary" type="submit">Save</Compat.Button></form><output aria-label="Submissions">{submitted}</output><Compat.Tabs tabs={[["a","Map"],["b","Attributes"]] as const} tab={tab} set={setTab}/><output aria-label="Active tab">{tab}</output><Compat.TableScrollRef ref={scroll} style={{width:120}}><div style={{width:800}}>Data</div></Compat.TableScrollRef><Compat.Button onClick={()=>{if(scroll.current)scroll.current.scrollLeft=100}}>Scroll table</Compat.Button></main>
}
function HostedDialogDemo(){
 const [open,setOpen]=useState(false),[confirm,setConfirm]=useState(false),[dock,setDock]=useState(false),[block,setBlock]=useState(false);
 return <main><Button onClick={()=>setOpen(true)}>Open hosted</Button><Button onClick={()=>setDock(v=>!v)}>Toggle dock</Button>{dock&&<HostedDialog title="Docked tools" modal={false} onRequestClose={()=>setDock(false)}><Button>Tool</Button></HostedDialog>}{open&&<HostedDialog title="Hosted project" onRequestClose={()=>setOpen(false)} escapeBlocked={()=>block}><Input aria-label="Project name"/><Button onClick={()=>setBlock(v=>!v)}>Toggle resize</Button><Button onClick={()=>setConfirm(true)}>Confirm</Button></HostedDialog>}{confirm&&<HostedDialog as="div" title="Confirm project" onRequestClose={()=>setConfirm(false)}><Button onClick={()=>setConfirm(false)}>Cancel</Button></HostedDialog>}</main>
}
createRoot(document.getElementById('root')!).render(<Suspense fallback={<p>Loading…</p>}>{location.search.includes('windows')?<WindowsDemo/>:location.search.includes('frame')?<FrameDemo/>:location.search.includes('hosted')?<HostedDialogDemo/>:location.search.includes('compat')?<CompatDemo/>:location.search.includes('platform')?<PlatformDemo/>:location.search.includes('gis')?<GisDemo/>:location.search.includes('workbench')?<WorkbenchDemo/>:<App/>}</Suspense>);
