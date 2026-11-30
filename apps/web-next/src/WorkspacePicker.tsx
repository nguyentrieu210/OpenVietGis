import {useEffect,useState} from "react";
import {GisIcon} from "./GisIcon";
import {hue,ProjectOpenDialog,type ProjectItem} from "./ProjectOpenDialog";

type Props={
  orgs:ProjectItem[]; projects:ProjectItem[]; org:string; project:string;
  open:boolean; setOpen:(open:boolean)=>void;
  loadProjects:(org:string)=>Promise<ProjectItem[]>;
  select:(org:string,project?:string)=>void;
  createOrg:()=>void; createProject:()=>void; permissions:()=>void;
};

function OrganizationProjects(p:Props){
  const [org,setOrg]=useState(p.org),[query,setQuery]=useState("");
  const [preview,setPreview]=useState<{org:string;projects:ProjectItem[];error?:string}>();
  const current=org===p.org;
  useEffect(()=>{
    if(current)return;
    let alive=true;
    setPreview(undefined);
    p.loadProjects(org).then(projects=>{if(alive)setPreview({org,projects})},
      ()=>{if(alive)setPreview({org,projects:[],error:"Không tải được danh sách dự án."})});
    return ()=>{alive=false};
  },[current,org,p.loadProjects]);
  const other=preview?.org===org?preview:undefined;
  const orgName=p.orgs.find(o=>o.id===org)?.name??"Chọn tổ chức";
  const close=()=>p.setOpen(false);
  const finish=(action:()=>void)=>{close();action()};
  const orgs=p.orgs.filter(o=>o.name.toLocaleLowerCase("vi").includes(query.toLocaleLowerCase("vi")));
  const sidebar=<nav className="ovg-ws-orgs" aria-label="Tổ chức">
    <div className="ovg-ws-search"><GisIcon name="search" size={14}/><input value={query} onChange={e=>setQuery(e.target.value)} placeholder="Tìm tổ chức…" aria-label="Tìm tổ chức"/></div>
    <div className="ovg-ws-list">{orgs.map(o=><button type="button" key={o.id} aria-current={o.id===org} className={o.id===org?"active":""} onClick={()=>setOrg(o.id)}>
      <span className="ovg-ws-av" style={{background:"hsl("+hue(o.id)+" 45% 42%)"}}>{o.name.trim().split(/\s+/).slice(0,2).map(w=>w[0]).join("").toUpperCase()}</span>{o.name}
    </button>)}{!orgs.length&&<small>Không có tổ chức phù hợp</small>}</div>
    <button type="button" className="ovg-ws-new" onClick={()=>finish(p.createOrg)}>＋ Tạo tổ chức</button>
  </nav>;
  const footer=current?<button type="button" disabled={!org} onClick={()=>finish(p.permissions)}><GisIcon name="lock" size={14}/> Phân quyền và thành viên</button>
    :<button type="button" onClick={()=>finish(()=>p.select(org))}>Mở tổ chức {orgName}</button>;
  return <ProjectOpenDialog location={orgName} projects={current?p.projects:other?.projects??[]}
    activeId={current?p.project:undefined} sidebar={sidebar} footer={footer} loading={!current&&!other} error={!current?other?.error:undefined}
    onOpen={id=>finish(()=>p.select(org,id))} onClose={close} create={current&&org?()=>finish(p.createProject):undefined}/>;
}

export function WorkspacePicker(p:Props){
  const org=p.orgs.find(o=>o.id===p.org),project=p.projects.find(x=>x.id===p.project);
  return <div className="ovg-workspace-picker">
    <button type="button" className="ovg-picker-trigger ovg-ws-trigger" aria-haspopup="dialog" aria-expanded={p.open} title="Đổi tổ chức hoặc dự án" onClick={()=>p.setOpen(true)}><span className="org">{org?.name??"Chọn tổ chức"}</span><span className="ovg-workspace-divider">/</span><b>{project?.name??"Chọn dự án"}</b><GisIcon name="chevron" size={12}/></button>
    <button type="button" className="ovg-access-shortcut" title="Phân quyền tổ chức và dự án" aria-label="Phân quyền tổ chức và dự án" disabled={!p.org} onClick={p.permissions}><GisIcon name="lock" size={15}/><span>Phân quyền</span></button>
    {p.open&&<OrganizationProjects {...p}/>}
  </div>;
}
