// Disposable Windows HTTPS/PKCE integration service. This is deliberately
// NOT the production API or a real identity provider. Only a single pinned
// .invalid project, a synthetic human, and an in-memory point are available.
import {createServer} from "node:https";
import {readFileSync} from "node:fs";
import {createHash,createPrivateKey,createPublicKey,randomBytes,randomUUID,sign,X509Certificate} from "node:crypto";
import assert from "node:assert/strict";
import path from "node:path";
const client="openvietgis-desktop";
const sha=b=>createHash("sha256").update(b).digest("hex");
const challenge=s=>createHash("sha256").update(s).digest("base64url");
const token=p=>p+randomBytes(32).toString("base64url");
const uuid=v=>typeof v==="string"&&/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(v);
const canonical=v=>Array.isArray(v)?v.map(canonical):v&&typeof v==="object"?Object.fromEntries(Object.keys(v).sort().map(k=>[k,canonical(v[k])])):v;
const digest=v=>sha(JSON.stringify(canonical(v)));
const same=(a,b)=>digest(a)===digest(b);
const escape=s=>String(s).replaceAll("&","&amp;").replaceAll('"',"&quot;").replaceAll("<","&lt;").replaceAll(">","&gt;");
function managedId(origin,ids){
 const bytes=Buffer.from(origin),len=Buffer.alloc(4);len.writeUInt32BE(bytes.length);
 const result=createHash("sha256").update("ovg-desktop-managed-session-v1\0").update("openvietgis-desktop\0").update(len).update(bytes);
 for(const id of ids){assert.ok(uuid(id));result.update(Buffer.from(id.replaceAll("-",""),"hex"))}
 const hash=result.digest().subarray(0,16);hash[6]=(hash[6]&15)|0x80;hash[8]=(hash[8]&63)|0x80;
 return hash.toString("hex").replace(/(.{8})(.{4})(.{4})(.{4})(.{12})/,"$1-$2-$3-$4-$5");
}
export async function startOnlineQa(profile,tlsDir){
 assert.equal(profile.origin,"https://windows-vault.example.invalid");
 assert.equal(profile.key_id,"windows-vault-test-v1");
 assert.equal(profile.layers.length,1);assert.equal(profile.allow_edit,true);
 assert.ok(/^[0-9a-f]{32}$/.test(profile.qa_namespace));
 const qa=profile.qa_loopback;
 assert.ok(qa&&qa.port>=1024&&path.isAbsolute(tlsDir));
 const ca=readFileSync(path.join(tlsDir,"ca.pem"));
 const cert=readFileSync(path.join(tlsDir,"leaf.pem")),key=readFileSync(path.join(tlsDir,"leaf.key"));
 assert.equal(ca.toString("base64"),qa.ca_pem_base64);
 const spki=new X509Certificate(cert).publicKey.export({type:"spki",format:"der"});
 assert.equal(createHash("sha256").update(spki).digest("base64"),qa.leaf_spki_sha256);
 const signer=createPrivateKey({key:Buffer.concat([Buffer.from("302e020100300506032b657004220420","hex"),Buffer.alloc(32,73)]),format:"der",type:"pkcs8"});
 assert.equal(createPublicKey(signer).export({type:"spki",format:"der"}).subarray(-32).toString("hex"),profile.public_key_hex);
 const org=profile.organization_id,project=profile.project_id,layer=profile.layers[0];
 const subject="00000000-0000-0000-0000-000000000003",source="00000000-0000-0000-0000-000000000007",epoch=2;
 const prefix="/api/v1/desktop/organizations/"+org+"/projects/"+project+"/managed";
 const pending=new Map(),grants=new Map(),sessions=new Map(),access=new Map(),refresh=new Map(),commits=new Map(),events=[];
 const counts={browser_authorizations:0,consents:0,exchanges:0,bootstraps:0,commit_requests:0,accepted:0,lost_ack:0,historical_reads:0,fence_requests:0,retired_sessions:0,refreshes:0,rejected:0,unexpected:0};
 let cursor=7,revision="a".repeat(64),schema="b".repeat(64);
 let feature={feature_id:"f1",geometry:{type:"Point",coordinates:[106.65,10.75]},properties:{name:"QA starting point",rank:14},content_revision:revision};
 const sessionWire=s=>({id:s.scope.session,organization_id:org,project_id:project,actor_id:subject,actor_type:"human",mode:"managed",
  state:s.retired?"revoked":"active",revoked_at:s.retired?new Date().toISOString():null,permission_epoch:epoch,capabilities:{can_read:true,can_edit:true,can_delete:false}});
 const snapshot=()=>[{layer_id:layer,source_id:source,content_revision:revision,schema_revision:schema,cursor,permission_epoch:epoch,cacheable:true,features:[feature],has_more:false,next_offset:null}];
 const reply=(res,value,status=200,type="application/json")=>{res.writeHead(status,{"content-type":type,"cache-control":"no-store","connection":"close","referrer-policy":"no-referrer","x-content-type-options":"nosniff","content-security-policy":"default-src 'none'; form-action 'self'; style-src 'unsafe-inline'"});res.end(type==="application/json"?JSON.stringify(value):value)};
 const reject=(res,status=403)=>{counts.rejected++;reply(res,{},status)};
 async function body(req,form=false){
  const parts=[];let n=0;
  for await(const b of req){n+=b.length;if(n>65536)throw Error("QA body limit");parts.push(b)}
  const data=Buffer.concat(parts).toString("utf8");
  return form?Object.fromEntries(new URLSearchParams(data)):JSON.parse(data);
 }
 const newTokens=s=>{
  const a=token("ovg_ma_"),r=token("ovg_mr_");access.set(a,s);refresh.set(r,s);
  return {access_token:a,refresh_token:r,token_type:"Bearer",expires_in:600,iss:profile.origin,aud:client,
   sub:subject,device_id:s.scope.device,session_id:s.native};
 };
 function validCommit(c,s){
  return c&&uuid(c.session_id)&&c.source_id===source&&typeof c.operation_id==="string"&&c.operation_id.startsWith("desktop-"+c.session_id+"-")&&
   uuid(c.operation_id.slice(-36))&&c.allow_deletes===false&&/^[0-9a-f]{64}$/.test(c.base_content_revision)&&c.base_schema_revision===schema&&
   Array.isArray(c.operations)&&c.operations.length===1&&c.operations[0].op_type==="update"&&c.operations[0].feature_id==="f1"&&(!s||c.session_id===s.scope.session);
 }
 const sockets=new Set();
 const server=createServer({key,cert},async(req,res)=>{
  try{
   if(req.headers.host!==new URL(profile.origin).host){reject(res,421);return}
   const u=new URL(req.url,profile.origin);
   if(u.pathname==="/favicon.ico"){reply(res,{},404);return}
   if(req.method==="GET"&&u.pathname==="/desktop/authorize"){
    const q=Object.fromEntries(u.searchParams);
    assert.equal(q.client_id,client);assert.equal(q.code_challenge_method,"S256");assert.ok(uuid(q.device_id));
    assert.match(q.code_challenge,/^[A-Za-z0-9_-]{43}$/);assert.match(q.state,/^[A-Za-z0-9_-]{43}$/);
    const nonce=token("");pending.set(nonce,{...q,deadline:Date.now()+300000});counts.browser_authorizations++;
    reply(res,'<!doctype html><html lang="vi"><meta charset="utf-8"><title>OpenVietGIS QA consent</title><body><h1>Đăng nhập QA cách ly</h1><p>Chỉ tài khoản giả lập; không sử dụng tài khoản thật.</p><form method="post" action="/qa/consent"><input type="hidden" name="nonce" value="'+escape(nonce)+'"><button type="submit">Cấp quyền QA</button></form></body></html>',200,"text/html; charset=utf-8");return
   }
   if(req.method==="POST"&&u.pathname==="/qa/consent"){
    const {nonce}=await body(req,true),q=pending.get(nonce);pending.delete(nonce);
    if(!q||q.deadline<Date.now()){reject(res);return}
    const code=token("ovg_mc_");grants.set(code,q);counts.consents++;
    const callback="openvietgis-desktop://auth/callback#"+new URLSearchParams({code,state:q.state,iss:profile.origin}).toString();
    reply(res,'<!doctype html><html lang="vi"><meta charset="utf-8"><title>OpenVietGIS QA callback</title><body><h1>Đã cấp quyền QA</h1><a href="'+escape(callback)+'">Mở OpenVietGIS Studio</a></body></html>',200,"text/html; charset=utf-8");return
   }
   if(req.method==="POST"&&u.pathname==="/api/v1/desktop/auth/exchange"){
    const x=await body(req),g=grants.get(x.code);
    const valid=g&&g.deadline>=Date.now()&&x.client_id===client&&x.redirect_uri===profile.origin+"/desktop/callback";
    // Like the server, a wrong verifier for a valid code burns it.
    if(!valid||typeof x.code_verifier!=="string"||challenge(x.code_verifier)!==g.code_challenge){if(valid)grants.delete(x.code);reject(res,401);return}
    grants.delete(x.code);
    const native=randomUUID(),device=g.device_id;
    const scope={origin:profile.origin,issuer:profile.origin,subject,organization:org,project,device,session:managedId(profile.origin,[native,device,subject,org,project])};
    const s={native,scope,retired:false,revoked:false,bootstrapped:false};sessions.set(scope.session,s);counts.exchanges++;
    reply(res,newTokens(s));return
   }
   if(req.method==="POST"&&u.pathname==="/api/v1/desktop/auth/refresh"){
    const x=await body(req),s=refresh.get(x.refresh_token);
    if(!s||s.revoked||x.client_id!==client){reject(res,401);return}
    for(const [k,v] of access)if(v===s)access.delete(k);
    refresh.delete(x.refresh_token);counts.refreshes++;reply(res,newTokens(s));return
   }
   const s=access.get((req.headers.authorization??"").replace(/^Bearer /,""));
   if(!s||s.revoked){reject(res,401);return}
   if(req.method==="POST"&&u.pathname==="/api/v1/desktop/auth/revoke"){
    s.revoked=true;reply(res,{revoked:true});return
   }
   if(!u.pathname.startsWith(prefix+"/")){reject(res,404);return}
   if(s.retired){reject(res);return}
   if(req.method==="POST"&&u.pathname===prefix+"/bootstrap"){
    const b=await body(req);assert.deepEqual(b.layers,[layer]);assert.equal(b.consent,true);assert.equal(b.request_edit,true);assert.match(b.challenge,/^[0-9a-f]{32}$/);
    const bytes=Buffer.from(JSON.stringify(snapshot())),now=Date.now();
    const claims=Buffer.from(JSON.stringify({version:1,scope:s.scope,key_id:profile.key_id,package_digest:sha(bytes),permission_epoch:epoch,issued_ms:now,expires_ms:now+280000,can_edit:true}));
    const proof=Buffer.from("ovg-desktop-offline-v1:"+b.challenge+":"+sha(claims));
    s.bootstrapped=true;counts.bootstraps++;
    reply(res,{profile:"desktop_managed_v1",scope:s.scope,session:sessionWire(s),lease:claims.toString("base64"),
     signature:sign(null,claims,signer).toString("base64"),challenge_signature:sign(null,proof,signer).toString("base64"),package:bytes.toString("base64"),server_ms:now});return
   }
   if(!s.bootstrapped){reject(res);return}
   if(req.method==="GET"&&u.pathname===prefix+"/sessions/"+s.scope.session){reply(res,sessionWire(s));return}
   if(req.method==="GET"&&u.pathname===prefix+"/delta"){
    const start=Number(u.searchParams.get("cursor"));assert.equal(u.searchParams.get("session_id"),s.scope.session);
    assert.ok(Number.isSafeInteger(start)&&start>=7&&start<=cursor);
    reply(res,{reset_required:false,next_cursor:cursor,permission_epoch:epoch,has_more:false,changes:events.filter(e=>e.cursor>start)});return
   }
   if(req.method==="POST"&&u.pathname===prefix+"/commits"){
    const b=await body(req);counts.commit_requests++;
    if(!validCommit(b,s)){reject(res,422);return}
    const previous=commits.get(b.operation_id);
    if(previous){if(!same(previous.request,b)){reject(res,409);return}reply(res,previous.receipt);return}
    if(b.base_content_revision!==revision){reject(res,409);return}
    const edit=b.operations[0];
    const props=edit.properties??feature.properties,geometry=edit.geometry??feature.geometry;
    assert.ok(props&&typeof props==="object"&&typeof props.name==="string"&&Number.isInteger(props.rank));
    assert.ok(geometry?.type==="Point"&&Array.isArray(geometry.coordinates)&&geometry.coordinates.length===2);
    revision=sha(revision+digest(b));cursor++;
    feature={feature_id:"f1",geometry,properties:props,content_revision:revision};
    const receipt={status:"accepted",operation_id:b.operation_id,source_id:source,resulting_content_revision:revision,event_cursor:cursor,changeset_id:randomUUID(),operation_count:1};
    commits.set(b.operation_id,{request:b,receipt});events.push({cursor,layer_id:layer,source_id:source,content_revision:revision,upserts:[feature],removals:[]});
    counts.accepted++;
    if(counts.accepted===1){counts.lost_ack++;res.destroy();return}
    reply(res,receipt,201);return
   }
   if(req.method==="GET"&&u.pathname.startsWith(prefix+"/commits/")){
    const id=u.pathname.slice((prefix+"/commits/").length),record=commits.get(id);
    if(!record||record.request.session_id!==s.scope.session){reject(res,404);return}
    reply(res,record.receipt);return
   }
   if(req.method==="POST"&&[prefix+"/historical-receipts",prefix+"/historical-prepare"].includes(u.pathname)){
    const b=await body(req),prepare=u.pathname.endsWith("/historical-prepare");
    if(prepare)counts.fence_requests++;else counts.historical_reads++;
    if(!validCommit(b,null)||b.session_id===s.scope.session||!sessions.has(b.session_id)){reject(res,404);return}
    const previous=sessions.get(b.session_id),record=commits.get(b.operation_id);
    if(record){if(!same(record.request,b)){reject(res,404);return}reply(res,record.receipt);return}
    if(!prepare){reject(res,404);return}
    if(!previous.retired){previous.retired=true;counts.retired_sessions++}
    reply(res,{status:"not_applied",operation_id:b.operation_id,previous_session:b.session_id,source_id:source,permission_epoch:epoch,request_sha256:digest(b)});return
   }
   counts.unexpected++;reply(res,{},404)
  }catch{counts.unexpected++;if(!res.headersSent)reply(res,{},400);else res.destroy()}
 });
 server.on("connection",socket=>{sockets.add(socket);socket.once("close",()=>sockets.delete(socket))});
 await new Promise((resolve,reject)=>{server.once("error",reject);server.listen(qa.port,"127.0.0.1",resolve)});
 return {
  evidence:()=>({counts:{...counts},feature:structuredClone(feature),cursor,operations:[...commits.keys()],sessions:[...sessions.values()].map(s=>({id:s.scope.session,retired:s.retired,bootstrapped:s.bootstrapped}))}),
  close:async()=>{for(const socket of sockets)socket.destroy();await new Promise(resolve=>server.close(resolve));pending.clear();grants.clear();access.clear();refresh.clear();}
 };
}
