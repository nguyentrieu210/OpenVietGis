import {Suspense,useEffect,useState} from "react";
import {WorkbenchPanelBoundary} from "@openvietgis/ui-react/panel-boundary";
import {supportedAlgorithm} from "./workbenches/features/platform/processing-request";
import {QueryClient,QueryClientProvider} from "@tanstack/react-query";
import {CatalogManager} from "./CatalogManager";
import {CadTool} from "./cad/CadTool";
import {TransferTool,ExternalTool} from "./transfer/TransferTool";
import {Edit,Query,Process,Cartography,Hub,Field} from "./workbench-registry";
import "@openvietgis/ui-react/workbench/styles/desktop-dialog.css";
import {workbenchTitles,type WorkbenchId} from "./workbench-contract";
export function CoreWorkbench({tool,org,pid,close}:{tool:WorkbenchId;org:string;pid:string;close:()=>void}){
 const [queryClient]=useState(()=>new QueryClient({defaultOptions:{queries:{retry:false,staleTime:0}}}));
 useEffect(()=>()=>queryClient.clear(),[queryClient]);
 const [wide,setWide]=useState(true);
 useEffect(()=>setWide(true),[tool]);
 const project = {organizationId: org, projectId: pid};
 function panel() {
  switch (tool) {
   case "spatial": return <CatalogManager org={org} pid={pid}/>;
   case "cad": return <CadTool org={org} pid={pid}/>;
   case "transfers": return <TransferTool org={org} pid={pid}/>;
   case "external": return <ExternalTool org={org} pid={pid}/>;
   case "editing": return <Edit project={project}/>;
   case "queries": return <Query project={project}/>;
   case "cartography": return <Cartography project={project}/>;
   case "field": return <Field project={project} onReturn={close}/>;
   case "collab": case "ops": return <Hub {...project} embeddedTab={tool}/>;
   case "processing": return <Process {...project}/>;
   default: return supportedAlgorithm(tool) ? <Process {...project} algorithm={tool}/> : null;
  }
 }

 return <aside data-testid={tool==="transfers"?"transfers-page":undefined} className={"panel core-workbench "+(wide?"wide":"")} role="dialog" aria-modal="false" aria-label={workbenchTitles[tool]}>
 <header><div><small>GIS CORE · CÔNG CỤ</small><b>{workbenchTitles[tool]}</b></div><button type="button" aria-expanded={wide} onClick={()=>setWide(v=>!v)}>{wide?"Thu gọn":"Mở rộng"}</button><button aria-label="Đóng công cụ GIS" onClick={close}>✕</button></header>
 <div className="core-workbench-body"><QueryClientProvider client={queryClient}><WorkbenchPanelBoundary key={JSON.stringify([org, pid, tool])}><Suspense fallback={<div className="ovg-tool-loading" role="status"><progress aria-label="Đang tải công cụ"/><span>Đang mở công cụ GIS…</span></div>}>{panel()}</Suspense></WorkbenchPanelBoundary></QueryClientProvider></div></aside>
}
