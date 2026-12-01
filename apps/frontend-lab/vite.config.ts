import {defineConfig} from "vite";

// Local-only candidate. No production API or credentials are embedded.
const loopbackPort=(value:string|undefined,fallback:number)=>{
  const port=Number(value??fallback);
  if(!Number.isInteger(port)||port<1||port>65535)throw Error("Invalid loopback proxy port");
  return port;
};
const apiPort=loopbackPort(process.env.OPENVIETGIS_API_PROXY_PORT,8000);
const proxy:Record<string,{target:string;changeOrigin:boolean}>={"/api":{target:"http://127.0.0.1:"+apiPort,changeOrigin:false}};
if(process.env.OPENVIETGIS_KEYCLOAK_PROXY_PORT){
  const target="http://127.0.0.1:"+loopbackPort(process.env.OPENVIETGIS_KEYCLOAK_PROXY_PORT,18080);
  proxy["/realms"]={target,changeOrigin:false};
  proxy["/resources"]={target,changeOrigin:false};
}
export default defineConfig({
  // BrowserRouter needs origin-relative assets for refreshed nested URLs.
  base: process.env.VITE_OVG_PUBLIC_CUTOVER==="1"?"/ovg084/":"/",
  server: {host:"127.0.0.1",port:8080,strictPort:true,proxy},
  preview: {host:"127.0.0.1",port:8080,strictPort:true,proxy},
});
