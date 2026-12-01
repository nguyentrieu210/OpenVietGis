import {ApiClient} from "@openvietgis/client-sdk";
// Same-origin session cookies + canonical Rust API, never a second token store.
export const apiClient=new ApiClient({baseUrl:"/api/v1"});
