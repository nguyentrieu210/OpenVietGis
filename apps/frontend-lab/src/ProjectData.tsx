import {useEffect,useRef,useState} from "react";
import {Alert,Button,Card,Empty,Select,Space,Spin,Table,Tag} from "@openvietgis/ui-react/arco";
import {listSpatialLayers,readSpatialFeatures,type SpatialFeature,type SpatialFeaturePage,type SpatialLayerList} from "@openvietgis/client-sdk";
import {verifyFeaturePage} from "../../web-next/src/spatial-snapshot-guard";
import {apiClient} from "./api";
import FeatureMap from "./FeatureMap";
import {ReadFailure,useRead} from "./read";

const PAGE=100;
const noFeatures:SpatialFeature[]=[];

/** Read-only layers, map preview and attribute table of one server project. */
export default function ProjectData({account,org,project}:{account:string;org:string;project:string}){
 const layers=useRead<SpatialLayerList|null>(()=>listSpatialLayers(apiClient,org,project,{limit:PAGE}),null,[account,org,project]);
 const [selected,setSelected]=useState(""),[picked,setPicked]=useState("");
 const [paging,setPaging]=useState<{scope:string;cursors:string[]}>({scope:"",cursors:[]});
 const rows=layers.data?.items.filter(l=>l.lifecycle==="active"&&l.organization_id===org&&l.project_id===project)??[];
 const layer=rows.find(l=>l.id===selected)??rows[0];
 const readable=!!layer?.capabilities.some(c=>c.name==="feature_read"&&c.available&&c.actor_authorized);
 // Cursors belong to one pinned layer revision; any change starts again at the first page.
 const scope=layer?[layer.id,layer.source.content_revision,layer.source.schema_revision].join(":"):"";
 const cursors=paging.scope===scope?paging.cursors:[];
 const after=cursors.at(-1);
 const page=useRead<SpatialFeaturePage|null>(async()=>{
  if(!layer||!readable)return null;
  const result=await readSpatialFeatures(apiClient,org,project,layer.id,{content_revision:layer.source.content_revision,schema_revision:layer.source.schema_revision,include_geometry:true,response_crs:4326,limit:PAGE,...(after?{after_feature_id:after}:{})});
  verifyFeaturePage(result,layer,org,project,PAGE,new Set(),new Set(cursors));
  return result;
 },null,[account,org,project,scope,readable,after??""]);
 const features=page.data?.items??noFeatures;
 const next=page.data?.next_after_feature_id;
 const table=useRef<HTMLDivElement>(null);
 useEffect(()=>{if(picked)table.current?.querySelector(".lab-row-picked")?.scrollIntoView({block:"nearest"});},[picked]);
 const turn=(list:string[])=>{setPicked("");setPaging({scope,cursors:list});};
 if(layers.kind==="loading")return <Spin tip="Đang tải lớp dữ liệu…"/>;
 if(layers.kind==="error")return <ReadFailure status={layers.status} retry={layers.retry}/>;
 if(!layer)return <Card title="Lớp dữ liệu"><Empty description="Dự án chưa có lớp dữ liệu đang hoạt động"/></Card>;
 const keys=[...new Set(features.flatMap(f=>Object.keys(f.attributes)))];
 const columns=[
  {key:"fid",title:"FID",width:180,render:(_:unknown,f:SpatialFeature)=><Button type="text" size="mini" aria-pressed={f.feature_id===picked}>{f.feature_id}</Button>},
  {key:"geometry",title:"Hình học",width:130,render:(_:unknown,f:SpatialFeature)=>f.geometry_state==="present"?f.geometry?.type:<Tag>{f.geometry_state}</Tag>},
  ...keys.map(k=>({key:"attribute:"+k,title:k,width:160,ellipsis:true,render:(_:unknown,f:SpatialFeature)=>{const value=f.attributes[k];return value===undefined?"":value===null?<span className="lab-muted">null</span>:String(value);}})),
 ];
 return <Card title="Lớp dữ liệu"><div className="lab-layer-data">
  <div className="lab-filter-row"><Select aria-label="Chọn lớp dữ liệu" value={layer.id} onChange={id=>{setPicked("");setSelected(id);}} options={rows.map(l=>({value:l.id,label:l.name}))}/><span className="lab-muted">{layer.source.feature_count===null?"Chưa biết số đối tượng":layer.source.feature_count+" đối tượng"}</span><Button onClick={()=>{setPicked("");layers.retry();}}>Làm mới</Button></div>
  {/* shortcut: first 100 layers only; page with next_after_id when a project needs more. */}
  {layers.data?.next_after_id&&<Alert type="info" content="Chỉ liệt kê trang lớp đầu tiên của dự án."/>}
  {!readable?<Alert type="warning" content="Máy chủ không cho phép đọc đối tượng của lớp này với tài khoản hiện tại, hoặc nguồn chưa sẵn sàng."/>:<>
   <FeatureMap features={features} picked={picked} onPick={setPicked}/>
   <p className="lab-muted">Bản xem trước chỉ gồm đối tượng của trang hiện tại, hiển thị ở EPSG:4326, không có bản đồ nền.</p>
   {page.kind==="error"?<ReadFailure status={page.status} retry={()=>{setPaging({scope:"",cursors:[]});if(page.status===409)layers.retry();else page.retry();}}/>:<>
    <div ref={table}><Table rowKey="feature_id" size="small" border loading={page.kind==="loading"} columns={columns} data={features} pagination={false} scroll={{x:310+keys.length*160,y:360}} rowClassName={(f:SpatialFeature)=>f.feature_id===picked?"lab-row-picked":""} onRow={(f:SpatialFeature)=>({onClick:()=>setPicked(f.feature_id)})}/></div>
    <Space wrap><Button disabled={!cursors.length||page.kind!=="ready"} onClick={()=>turn(cursors.slice(0,-1))}>Trang trước</Button><span>Trang {cursors.length+1}</span><Button disabled={!next||page.kind!=="ready"} onClick={()=>{if(next)turn([...cursors,next]);}}>Trang sau</Button></Space>
   </>}
  </>}
 </div></Card>;
}
