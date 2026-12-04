import {useCallback,useEffect,useState} from "react";
import {readWorkspace,storeWorkspace,type WorkspacePrefs} from "./LayerProperties";

// LiveStudio is keyed by account, organization, project and extension.
// Keep the proven storage format and merge partial preferences exactly as before.
export function useWorkspacePresentation(accountId:string,org:string,pid:string){
 const workspaceKey="ovg-workspace:v1:"+accountId+":"+org+":"+pid;
 const [workspace,setWorkspace]=useState(()=>readWorkspace(workspaceKey));
 const updatePrefs=useCallback((patch:Partial<WorkspacePrefs>)=>setWorkspace(p=>({...p,...patch})),[]);
 useEffect(()=>storeWorkspace(workspaceKey,workspace),[workspaceKey,workspace]);
 return {workspaceKey,workspace,setWorkspace,updatePrefs};
}
