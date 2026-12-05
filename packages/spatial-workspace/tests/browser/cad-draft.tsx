import {useEffect,useState} from "react";
import {createRoot} from "react-dom/client";
import {ApiClient} from "../../../client-sdk/src/index";
import {CadDraftExport,supportsCadDraft} from "../../../../apps/frontend/src/cad/CadDraftExport";
import {CadDraftImport} from "../../../../apps/frontend/src/cad/CadDraftImport";
import {NativeDxfPanel} from "../../../../apps/frontend/src/NativeDxfPanel";
import {blankDxf} from "../../../../apps/frontend/src/cad/native-dxf";
const client=new ApiClient({baseUrl:"/fixture"}),doc={id:"testdoc",version:2,sha256:"a".repeat(64),filename:"test.dxf",format:"dxf" as const,byte_size:1,created_at:"2026-11-24"};
const link={document_id:doc.id,version:2,filename:doc.filename,source_id:"source",layer_id:"layer",feature_id:"feature",handle:"A1",layer_name:"Buildings",original_revision:false,conversion_id:"00000000-0000-4000-8000-000000000048",content_revision:"b".repeat(64),schema_revision:"c".repeat(64)};
function ImportFixture() {
 const [allow,setAllow]=useState(true);
 return <main><button onClick={()=>setAllow(false)}>Revoke</button>{allow&&<CadDraftImport
  client={client} path="/project/cad/documents" document={{...doc,version:3}}
  link={{...link,original_revision:true}} expire={()=>setAllow(false)}/>}</main>;
}
function Fixture(){const [allow,setAllow]=useState(true);return <main><button onClick={()=>setAllow(false)}>Revoke</button>{allow&&supportsCadDraft(link)&&<CadDraftExport client={client} path="/documents" document={doc} link={link} expire={()=>setAllow(false)}/>}</main>}
const scope={accountId:"fixture",organizationId:"organization",projectId:"project"};
function RecoveryFixture(){
 const [digest,setDigest]=useState(""),[opened,setOpened]=useState(true);
 useEffect(()=>{
  void crypto.subtle.digest("SHA-256",new TextEncoder().encode(blankDxf)).then(hash=>{
   setDigest(Array.from(new Uint8Array(hash),value=>value.toString(16).padStart(2,"0")).join(""));
  });
 },[]);
 return <main>
  <button onClick={()=>setOpened(value=>!value)}>{opened?"Unmount editor":"Mount editor"}</button>
  {opened&&digest&&<NativeDxfPanel client={client} path="/documents" document={{...doc,sha256:digest,byte_size:blankDxf.length}}
   scope={scope} writable canEdit close={()=>setOpened(false)} expire={()=>setOpened(false)}/>}
 </main>;
}
const params=new URLSearchParams(location.search);
createRoot(window.document.querySelector("#root")!).render(params.has("import")?<ImportFixture/>:params.has("recovery")?<RecoveryFixture/>:<Fixture/>);
