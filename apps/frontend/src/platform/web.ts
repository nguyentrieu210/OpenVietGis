import {commitChangeset} from "../../../../packages/client-sdk/src/platform";
import {verifyEditReceipt} from "./edit-transaction";
import {ApiClient,ApiError} from "../../../../packages/client-sdk/src/http";
import {serverReasons} from "../api-error-message";
export const apiClient=new ApiClient({
 baseUrl:import.meta.env.VITE_OPENVIETGIS_API_BASE_URL??"/api/v1",
 fetchImpl:(url,options)=>fetch(url,{...options,cache:options?.cache??"no-store"})
});

/** One authoritative receipt check for online GIS edits. The caller retains
 * its own ACL/lease, journal, operation ID and unknown-outcome recovery. */
export async function commitVerifiedEdit(...args:Parameters<typeof commitChangeset>){
 try{return verifyEditReceipt(await commitChangeset(...args),args[3],args[4])}
 catch(e){
  // Data-rule refusals (SPEC 092) name the features and rules; keep the same ApiError for callers.
  if(e instanceof ApiError&&(e.status===422||e.status===409)){const p=await e.readPayload();if(p.code?.startsWith("DATA_RULE")&&p.message)serverReasons.set(e,p.message)}
  throw e;
 }
}
