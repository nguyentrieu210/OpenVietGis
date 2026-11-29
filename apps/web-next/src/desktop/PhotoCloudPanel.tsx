import {useEffect,useRef,useState} from "react";
import {desktop,type PhotoCloudPreview} from "./transport";
export default function PhotoCloudPanel({handle,productId}:{handle:string;productId:string}){
 const [cloud,setCloud]=useState<PhotoCloudPreview|null>(null),[error,setError]=useState(""),[az,setAz]=useState(35),[el,setEl]=useState(30);
 const canvas=useRef<HTMLCanvasElement>(null);
 useEffect(()=>{let live=true;setCloud(null);desktop.photoCloudPreview(handle,productId).then(q=>{if(live)setCloud(q)}).catch(e=>{if(live)setError(String(e))});return()=>{live=false}},[handle,productId]);
 useEffect(()=>{if(!cloud?.points.length||!canvas.current)return;const c=canvas.current,ctx=c.getContext("2d");if(!ctx)return;
 const lo=[Infinity,Infinity,Infinity],hi=[-Infinity,-Infinity,-Infinity];for(const p of cloud.points)for(let i=0;i<3;i++){lo[i]=Math.min(lo[i],p[i]);hi[i]=Math.max(hi[i],p[i])}
 const mid=lo.map((v,i)=>(v+hi[i])/2),scale=0.8*Math.min(c.width,c.height)/Math.max(1e-9,Math.hypot(...hi.map((v,i)=>v-lo[i])));
 const a=az*Math.PI/180,b=el*Math.PI/180,ca=Math.cos(a),sa=Math.sin(a),cb=Math.cos(b),sb=Math.sin(b);
 const projected=cloud.points.map(p=>{const x=p[0]-mid[0],y=p[1]-mid[1],z=p[2]-mid[2],u=ca*x-sa*y,v=sa*x+ca*y;return [u,cb*z-sb*v,cb*v+sb*z,p[3],p[4],p[5]]}).sort((a,b)=>a[2]-b[2]);
 ctx.fillStyle="#111827";ctx.fillRect(0,0,c.width,c.height);for(const p of projected){ctx.fillStyle=`rgb(${p[3]},${p[4]},${p[5]})`;ctx.fillRect(c.width/2+p[0]*scale,c.height/2-p[1]*scale,2,2)}
 },[cloud,az,el]);
 return <section><p>Xem trước đám mây điểm trong hệ tọa độ tái dựng cục bộ, không phải vị trí trắc địa.</p>
 {cloud?<><p>{cloud.points.length.toLocaleString("vi-VN")} điểm mẫu / {cloud.total.toLocaleString("vi-VN")} điểm</p><label>Góc xoay <input type="range" min="-180" max="180" value={az} onChange={e=>setAz(Number(e.target.value))}/></label><label>Góc nghiêng <input type="range" min="-90" max="90" value={el} onChange={e=>setEl(Number(e.target.value))}/></label><canvas ref={canvas} width={1440} height={960} className="studio-cloud-canvas" style={{maxWidth:"100%"}}/></>:<p>Đang đọc mẫu cloud…</p>}{error&&<p role="alert">{error}</p>}</section>
}
