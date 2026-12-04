import {ApiClient} from "../../../../packages/client-sdk/src/http";
export const apiClient=new ApiClient({
 baseUrl:import.meta.env.VITE_OPENVIETGIS_API_BASE_URL??"/api/v1",
 fetchImpl:(url,options)=>fetch(url,{...options,cache:options?.cache??"no-store"})
});
