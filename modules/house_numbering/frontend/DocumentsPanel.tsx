import { useState } from "react";
import {
  houseNumberingDocumentDownloadUrl, issueHouseNumberingDocument,
  listHouseNumberingBuildings, listHouseNumberingDocuments, type HouseNumberingDocument,
} from "./api";
import { hnClient, uiError, withCsrf } from "./client";
import { useReloadable } from "./hooks";

type Props = { organizationId: string; projectId: string };
type DocType = HouseNumberingDocument["doc_type"];
const labels: Record<DocType,string> = {
  inspection:"Phiếu kiểm tra", certificate:"Hồ sơ xác nhận", house_form:"Phiếu số nhà", plate:"Biển số nhà",
};
const statuses: Record<HouseNumberingDocument["status"],string> = {
  draft:"Dự thảo", official:"Chính thức", void:"Đã hủy", reissue_required:"Cần cấp lại",
};

export function DocumentsPanel(props: Props) {
  return <ProjectDocuments key={props.organizationId + "/" + props.projectId} {...props}/>;
}

function ProjectDocuments({organizationId,projectId}: Props) {
  const buildings = useReloadable(() => listHouseNumberingBuildings(hnClient,organizationId,projectId),[organizationId,projectId]);
  const [building,setBuilding] = useState("");
  const [type,setType] = useState<DocType>("certificate");
  const [format,setFormat] = useState<"pdf"|"docx">("pdf");
  const [revision,setRevision] = useState("tpl-2026.1");
  const [verified,setVerified] = useState(false);
  return <section className="hn-card" aria-label="Hồ sơ, biểu mẫu và biển số">
    <h2>Hồ sơ, biểu mẫu và biển số</h2>
    <div className="hn-form">
      <label>Công trình<select value={building} onChange={e=>setBuilding(e.target.value)}>
        <option value="">Chọn công trình</option>
        {(buildings.data?.items ?? []).map(b=><option key={b.id} value={b.id}>{b.parcel_ref ?? b.id.slice(0,8)}</option>)}
      </select></label>
      <label>Loại hồ sơ<select value={type} onChange={e=>setType(e.target.value as DocType)}>
        {(Object.entries(labels)).map(([key,name])=><option key={key} value={key}>{name}</option>)}
      </select></label>
      <label>Định dạng<select value={type==="plate"?"pdf":format} disabled={type==="plate"} onChange={e=>setFormat(e.target.value as typeof format)}>
        <option value="pdf">PDF</option>{type!=="plate"&&<option value="docx">DOCX</option>}
      </select></label>
      <label>Phiên bản biểu mẫu<input maxLength={100} value={revision} onChange={e=>setRevision(e.target.value)}/></label>
      <label><input type="checkbox" checked={verified} onChange={e=>setVerified(e.target.checked)}/> Biểu mẫu đã xác minh</label>
    </div>
    <p>Để phát hành hồ sơ chính thức, công trình cần số nhà đã duyệt, căn cứ cấp số và biểu mẫu đã xác minh. Các lần cấp trước được giữ trong lịch sử.</p>
    {buildings.error&&<p role="alert">{buildings.error}</p>}
    {building&&<BuildingDocuments key={building} organizationId={organizationId} projectId={projectId}
      building={building} type={type} format={type==="plate"?"pdf":format} revision={revision} verified={verified}/>}
  </section>;
}

type BuildingProps = Props & {building:string;type:DocType;format:"pdf"|"docx";revision:string;verified:boolean};

function BuildingDocuments({organizationId,projectId,building,type,format,revision,verified}:BuildingProps) {
  const [issuing,setIssuing] = useState(false);
  const [notice,setNotice] = useState("");
  const [error,setError] = useState("");
  const [version,setVersion] = useState(0);
  async function issue(){
    if(issuing || !revision.trim()) return;
    setIssuing(true);setNotice("");setError("");
    try {
      const result = await withCsrf(()=>issueHouseNumberingDocument(hnClient,organizationId,projectId,{
        building_id:building,doc_type:type,output_format:format,template_revision:revision,template_verified:verified,
      }));
      setNotice(`Đã tạo ${labels[result.doc_type]} · ${statuses[result.status]}.`);
      setVersion(v=>v+1);
    } catch(err) {setError(await uiError(err));}
    finally {setIssuing(false);}
  }
  return <>
    <button className="hn-btn" type="button" disabled={issuing||!revision.trim()} onClick={()=>void issue()}>{issuing?"Đang tạo hồ sơ…":"Tạo hồ sơ"}</button>
    {notice&&<p role="status">{notice}</p>}{error&&<p role="alert">{error}</p>}
    <DocumentHistory key={version} organizationId={organizationId} projectId={projectId} building={building}/>
  </>;
}

function DocumentHistory({organizationId,projectId,building}:Props & {building:string}){
  const history=useReloadable(()=>listHouseNumberingDocuments(hnClient,organizationId,projectId,building),[organizationId,projectId,building]);
  if(history.loading)return <p role="status">Đang tải lịch sử hồ sơ…</p>;
  if(history.error)return <p role="alert">{history.error} <button type="button" onClick={()=>void history.reload()}>Thử lại</button></p>;
  const docs=history.data?.items??[];
  if(!docs.length)return <p>Công trình chưa có hồ sơ.</p>;
  return <table className="hn-table" aria-label="Lịch sử hồ sơ"><thead><tr><th>Loại</th><th>Biểu mẫu</th><th>Trạng thái</th><th>Tải</th></tr></thead>
    <tbody>{docs.map(doc=><tr key={doc.id}><td>{labels[doc.doc_type]}</td><td>{doc.template_revision}</td><td>{statuses[doc.status]}</td>
      <td>{doc.artifact_id&&<a className="hn-btn secondary" download aria-label={`Tải ${labels[doc.doc_type]} · ${doc.template_revision}`}
        href={houseNumberingDocumentDownloadUrl(organizationId,projectId,doc.id)}>Tải</a>}</td></tr>)}</tbody></table>;
}
