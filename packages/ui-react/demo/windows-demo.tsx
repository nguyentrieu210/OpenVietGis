import {useState} from 'react';
import {WorkbenchWindow} from '../src/workbench/window';
import '../src/workbench/styles/qgis-workspace.css';

// Surface contracts in a workbench-like root: a "map" that must stay usable behind modeless windows.
export function WindowsDemo(){
 const [a,setA]=useState(false),[b,setB]=useState(false),[confirm,setConfirm]=useState(false),[hits,setHits]=useState(0),[note,setNote]=useState('');
 return <main className="studio qgis-studio" style={{height:'100vh',position:'relative'}}>
  <div style={{display:'flex',gap:8,padding:8}}>
   <button type="button" onClick={()=>setA(true)}>Mở thuộc tính</button>
   <button type="button" onClick={()=>setB(true)}>Mở thống kê</button>
  </div>
  <section aria-label="Bản đồ" style={{position:'absolute',left:8,bottom:8,width:300,height:200,border:'1px solid'}}>
   <button type="button" onClick={()=>setHits(n=>n+1)}>Chọn đối tượng</button><output data-testid="map-hits">{hits}</output>
  </section>
  {a&&<WorkbenchWindow id="demo.properties" surface="modeless" title="Thuộc tính lớp" size="sm" resizeScope="demo:properties" close={()=>setA(false)}>
   <label>Tên lớp <input value={note} onChange={e=>setNote(e.target.value)}/></label>
   <button type="button" onClick={()=>setConfirm(true)}>Xóa lớp</button>
  </WorkbenchWindow>}
  {b&&<WorkbenchWindow id="demo.statistics" surface="modeless" title="Thống kê" size="sm" close={()=>setB(false)}><p>Thống kê thuộc tính</p></WorkbenchWindow>}
  {confirm&&<WorkbenchWindow id="demo.confirm" title="Xác nhận xóa lớp" size="xs" close={()=>setConfirm(false)} footer={<button type="button" onClick={()=>setConfirm(false)}>Hủy</button>}><p>Xóa lớp khỏi dự án?</p></WorkbenchWindow>}
 </main>;
}
