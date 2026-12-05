// Isolated static + synthetic API fixture server. Never proxies to a live API.
import { createServer } from "node:https";
import {readFileSync,unlinkSync,rmdirSync} from "node:fs";
import {tmpdir} from "node:os";
import { createHash } from "node:crypto";
import { readFile, readdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { join, extname, resolve, dirname, basename } from "node:path";
const root = fileURLToPath(new URL("../../apps/frontend/dist/", import.meta.url));
const files = new Map([["/index.html","index.html"],["/offline-shell-sw.js","offline-shell-sw.js"]]);
files.set("/brand/ovg-mark.png","brand/ovg-mark.png");
for (const name of await readdir(join(root,"assets"))) files.set("/assets/"+name, join("assets",name));
const mime = {".html":"text/html; charset=utf-8",".js":"text/javascript",".mjs":"text/javascript",".css":"text/css",".png":"image/png",".svg":"image/svg+xml"};
const expires = new Date(Date.now()+3600_000).toISOString();
const gpkg = Buffer.from("SQLite format 3\0synthetic checksum fixture; native GPKG tested independently");
const digest = buf=>createHash("sha256").update(buf).digest("hex");
const defaults = () => ({actor:"actor1",meStatus:200,packageStatus:200,revoked:false,typed:false,workbench:false,syncMode:"retry",secondPackage:false,downloadStatus:200,snapshotStatus:200});
let config=defaults();
const submissions = [];
let published=0;
const project = "/api/v1/organizations/10000000-0000-4000-8000-000000000001/projects/20000000-0000-4000-8000-000000000001";
function bundle(packageId="p1") {
  const fields=[{field_id:"status",name:"Status",type:"text",nullable:false},
    ...(config.typed?[{field_id:"rank",name:"Rank",type:"integer",nullable:false}]:[])];
  const features=[{feature_id:"pole1",properties:{status:"baseline",...(config.typed?{rank:3}:{})},geometry:{type:"Point",coordinates:[105.5,20.5]}},
    ...(config.typed?[{feature_id:"pole2",properties:{status:"second",rank:7},geometry:{type:"Point",coordinates:[105.6,20.6]}}]:[])];
  const snapshot = {
    version:1,package_id:packageId,actor_id:"actor1",organization_id:"10000000-0000-4000-8000-000000000001",project_id:"20000000-0000-4000-8000-000000000001",
    layer_id:"layer1",layer_name:"Poles",source_id:"src1",content_revision:"a".repeat(64),schema_revision:"b".repeat(64),
    crs_code:4326,geometry_family:"Point",aoi_bbox:{min_x:105,min_y:20,max_x:106,max_y:21},
    created_at:"2026-12-01T00:00:00Z",expires_at:expires,fields,features
  };
  const projection=Buffer.from(JSON.stringify(snapshot));
  const metadata={id:packageId,name:packageId==="p1"?"Synthetic bundle":"Another synthetic bundle",profile:"standard_pwa",crs_code:4326,
    feature_count:features.length,sha256:digest(gpkg),byte_size:gpkg.length,revoked_at:config.revoked?new Date().toISOString():null,expires_at:expires,
    layer_pins:[{layer_id:"layer1",source_id:"src1",content_revision:snapshot.content_revision,schema_revision:snapshot.schema_revision,snapshot_sha256:digest(projection)}]};
  const layer={id:"layer1",organization_id:"10000000-0000-4000-8000-000000000001",project_id:"20000000-0000-4000-8000-000000000001",source_id:"src1",name:"Poles",lifecycle:"active",layer_revision:1,
    capabilities:["export","feature_read","query","edit"].map(name=>({name,available:true,technical_supported:true,actor_authorized:true})),
    source:{kind:"uploaded",lifecycle:"active",validation_state:"ready",feature_count:features.length,
      content_revision:snapshot.content_revision,schema_revision:snapshot.schema_revision,stored_crs:{code:4326},extent:snapshot.aoi_bbox,
      schema:{geometry_family:"Point",fields}}};
  const context={organization_id:"10000000-0000-4000-8000-000000000001",project_id:"20000000-0000-4000-8000-000000000001",layer_id:"layer1",source_id:"src1",
    content_revision:snapshot.content_revision,schema_revision:snapshot.schema_revision,response_crs:{code:4326},geometry_included:true};
  const apiFeatures=features.map(f=>({feature_id:f.feature_id,geometry_state:"present",attributes:f.properties,geometry:{...f.geometry,coordinate_reference:{code:4326}}}));
  return {snapshot,projection,metadata,layer,context,apiFeatures};
}
function send(res,status,body,type="application/json") {
  res.writeHead(status,{"Content-Type":type,"Cache-Control":"no-store"});
  res.end(type==="application/json" && !(body instanceof Buffer) ? JSON.stringify(body) : body);
}
async function readJson(req) {
  const chunks=[];for await(const chunk of req)chunks.push(chunk);
  return JSON.parse(Buffer.concat(chunks).toString("utf8")||"{}");
}
const tls=process.env.OVG_OFFLINE_TEST_TLS;
if(!tls||dirname(resolve(tls))!==resolve(tmpdir())||!basename(tls).startsWith("ovg-offline-tls-")||!process.env.OVG_OFFLINE_TEST_SPKI)throw Error("Isolated TLS fixture required");
const key=readFileSync(join(tls,"key.pem")),cert=readFileSync(join(tls,"cert.pem"));
unlinkSync(join(tls,"key.pem"));unlinkSync(join(tls,"cert.pem"));rmdirSync(tls);
const server = createServer({key,cert},async (req,res)=>{
  const path = new URL(req.url ?? "/", "https://127.0.0.1").pathname;
  try {
    if(req.method==="POST"&&path==="/__fixture/reset"){
      config={...defaults(),...await readJson(req)};submissions.length=0;published=0;
      return send(res,200,{ok:true});
    }
    if(req.method==="POST"&&path==="/__fixture/config"){
      config={...config,...await readJson(req)};return send(res,200,{ok:true});
    }
    const packageId=path.includes("/field/packages/p2/")?"p2":"p1";
    const {snapshot,projection,metadata,layer,context,apiFeatures}=bundle(packageId);
    if(req.method==="GET"){
      if(path==="/__fixture/submits")return send(res,200,submissions);
      if(path==="/__fixture/published")return send(res,200,{published});
      if(path==="/api/v1/me")return send(res,config.meStatus,config.meStatus===200?{id:config.actor,display_name:"Fixture",status:"active",email_snapshot:null}:{code:"SESSION_REJECTED"});
      if(path==="/api/v1/auth/providers")return send(res,200,[]);
      if(path==="/api/v1/auth/csrf")return send(res,200,{token:"synthetic-token"});
      if(path===project+"/field/packages")return send(res,config.packageStatus,config.packageStatus===200?{items:config.actor==="actor1"?[metadata,...(config.secondPackage?[bundle("p2").metadata]:[])]:[]}:{code:"ACCESS_DENIED"});
      if(path===project+"/field/packages/"+packageId+"/download")return config.downloadStatus===200?send(res,200,gpkg,"application/geopackage+sqlite3"):send(res,config.downloadStatus,{code:"DOWNLOAD_DENIED"});
      if(path===project+"/field/packages/"+packageId+"/snapshot")return config.snapshotStatus===200?send(res,200,projection):send(res,config.snapshotStatus,{code:"SNAPSHOT_DENIED"});
      if(path===project+"/layers")return send(res,200,{items:config.workbench?[layer]:[],next_after_id:null});
      if(path===project+"/layers/layer1")return send(res,200,layer);
      if(path===project+"/layers/layer1/features")return send(res,200,{context,items:apiFeatures,next_after_feature_id:null});
      if(path.startsWith(project+"/layers/layer1/features/")){
        const feature=apiFeatures.find(f=>path.endsWith("/"+f.feature_id));
        return send(res,feature?200:404,{context,feature});
      }
      if(config.workbench&&path.startsWith("/api/v1/")){
        if(path==="/api/v1/me/organizations")return send(res,200,[{id:"10000000-0000-4000-8000-000000000001",name:"Fixture",status:"active",role:"owner"}]);
        if(path==="/api/v1/organizations/10000000-0000-4000-8000-000000000001/projects")return send(res,200,[{id:"20000000-0000-4000-8000-000000000001",organization_id:"10000000-0000-4000-8000-000000000001",name:"Survey project",status:"active"}]);
        if(path.endsWith("/access/mine"))return send(res,200,{restricted:false});
        if(path.endsWith("/effective-permissions"))return send(res,200,{permissions:["project.read","project.edit","project.manage"]});
        if(path.endsWith("/map"))return send(res,200,{configuration_revision:1,configuration:{layers:[],basemap:"grid",default_viewpoint:{longitude:105.5,latitude:20.5,zoom:10,bearing:0,pitch:0,crs:4326}}});
        if(path.includes("/pro/tiles/"))return send(res,200,Buffer.alloc(0),"application/vnd.mapbox-vector-tile");
        // Optional workbench panels are empty in this finite synthetic fixture.
        return send(res,200,{items:[],next_after_id:null});
      }
    }
    if(req.method==="POST"&&path===project+"/field/packages/p1/sync"){
      let payload;try{payload=await readJson(req);if(typeof payload.operation_id!=="string"||!Array.isArray(payload.operations))throw Error();}catch{return send(res,400,{code:"BAD_FIXTURE"})}
      submissions.push(payload);
      if(["401","403","404","409","422"].includes(String(config.syncMode)))return send(res,Number(config.syncMode),{code:"SYNTHETIC_DENIAL"});
      if(config.syncMode==="retry"&&submissions.length===1)return send(res,503,{code:"ACK_LOST"});
      const conflict=config.syncMode==="conflict";
      if(!conflict)published++;
      return send(res,201,{
        id:conflict?"conflict1":"receipt1",package_id:"p1",operation_id:payload.operation_id,submitted_ops_count:payload.operations.length,
        status:conflict?"conflict":"applied",applied_changeset_ids:conflict?[]:["cs1"],conflicts:conflict?[{code:"CONTENT_REVISION_CHANGED",feature_id:"pole1"}]:[],
        operation_receipts:payload.operations.map(operation=>({
          client_operation_id:operation.client_operation_id,local_feature_id:operation.feature_id,status:conflict?"not_applied":"applied",
          changeset_id:conflict?null:"cs1",core_feature_id:conflict?null:operation.op_type==="update"?operation.feature_id:"core-"+operation.feature_id
        }))
      });
    }
    const name=files.get(path)??((path==="/"||path==="/login"||path==="/register"||/^\/app(?:\/|$)/.test(path)||/^\/offline-field\/[^/]+\/[^/]+\/?$/.test(path))?"index.html":null);
    if(!name||req.method!=="GET")return send(res,path.startsWith("/api/")?503:404,{fixture:"No API forwarding"});
    try{return send(res,200,await readFile(join(root,name)),mime[extname(name)]??"application/octet-stream");}
    catch{return send(res,404,{fixture:"static missing"});}
  } catch { return send(res,500,{fixture:"Invalid fixture request"}); }
});
server.listen(5184,"127.0.0.1");
