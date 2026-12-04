import {commitChangeset} from "../../../../packages/client-sdk/src/platform";
import {verifyEditReceipt} from "./edit-transaction";
import {ApiClient} from "../../../../packages/client-sdk/src/http";
export const apiClient=new ApiClient({
 baseUrl:import.meta.env.VITE_OPENVIETGIS_API_BASE_URL??"/api/v1",
 fetchImpl:(url,options)=>fetch(url,{...options,cache:options?.cache??"no-store"})
});

/** One authoritative receipt check for online GIS edits. The caller retains
 * its own ACL/lease, journal, operation ID and unknown-outcome recovery. */
export async function commitVerifiedEdit(...args:Parameters<typeof commitChangeset>){
 return verifyEditReceipt(await commitChangeset(...args),args[3],args[4]);
}
