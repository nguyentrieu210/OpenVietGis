import {useState} from 'react';
import {WorkbenchContextToolbar} from '../src/toolbar';
import {WorkbenchFrame,WorkbenchHeaderAction} from '../src/workbench/frame';

// Adaptive compact header with as many tools as LiveApp, plus an inline popup like the hotkey menu.
export function FrameDemo(){
 const [event,setEvent]=useState('none');
 if(new URLSearchParams(location.search).has('contextToolbar'))return <div className="ovg-adaptive-frame"><WorkbenchContextToolbar label="Công cụ dữ liệu" area="data" groups={[{id:"source",label:"Nguồn dữ liệu",primary:["LAYERS","UNAVAILABLE"],more:["NEWLAYER","DELETE"]}]} commands={[{alias:"LAYERS",label:"Lớp",group:"Layer",run:()=>{}},{alias:"NEWLAYER",label:"Tạo lớp",group:"Layer",run:()=>{}},{alias:"DELETE",label:"Xóa lớp",group:"Layer",disabled:true,run:()=>{}}]} onCommand={setEvent}/><output data-testid="frame-event">{event}</output></div>;

 const tools=<><button type="button" className="ovg-workbench-search-button" aria-label="Tìm công cụ" onClick={()=>setEvent('search')}>⌕</button><div className="ovg-header-tools">
  {Array.from({length:14},(_,i)=><WorkbenchHeaderAction key={i} label={'Công việc '+i} icon={<span aria-hidden="true">•</span>} onClick={()=>setEvent('tool '+i)}/>)}
  <details className="ovg-hotkey-switch"><summary className="plugin-tool ovg-header-icon-action" aria-label="Phím tắt">⌨</summary><div className="ovg-hotkey-menu"><button type="button" onClick={()=>setEvent('hotkeys')}>Tắt phím tắt</button></div></details>
 </div></>;
 return <WorkbenchFrame as="main" className="studio qgis-studio" adaptive compactHeader brand={<div className="brand">OVG</div>} project={<div className="ovg-workspace-picker">Dự án Quận 1</div>} storage={<span className="ovg-storage-mode">Máy chủ</span>} tools={tools} rail={<nav aria-label="Khu vực">GIS</nav>}>
  <output data-testid="frame-event">{event}</output>
 </WorkbenchFrame>;
}
