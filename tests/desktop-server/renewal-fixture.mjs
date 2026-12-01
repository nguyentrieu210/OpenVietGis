// Test-only, loopback TLS server for Windows native renewal. Every token,
// identity and signing seed used here belongs exclusively to synthetic QA.
import {createServer} from "node:https";
import {readFileSync} from "node:fs";
import {createPrivateKey,createHash,sign} from "node:crypto";
import {createInterface} from "node:readline";
import assert from "node:assert/strict";
import path from "node:path";
const dir=process.env.OVG_RENEWAL_TLS_FIXTURE;
assert.ok(dir&&path.isAbsolute(dir));
const lines=createInterface({input:process.stdin,crlfDelay:Infinity});
const iterator=lines[Symbol.asyncIterator]();
const first=await iterator.next();
assert.ok(!first.done&&first.value.length<4096);
const config=JSON.parse(first.value),{scope,layer,source,mode}=config;
assert.equal(scope.origin,"https://windows-vault.example.invalid");
assert.equal(scope.issuer,scope.origin);
assert.ok(["success","offline","denied","wrong_subject","lost_response","unchanged_token","bad_signature"].includes(mode));
const uuid=v=>typeof v==="string"&&/^[0-9a-f-]{36}$/.test(v);
assert.ok([scope.subject,scope.device,scope.session,scope.organization,scope.project,layer,source].every(uuid));
const token=(prefix,byte)=>prefix+Buffer.alloc(32,byte).toString("base64url");
const oldAccess=token("ovg_ma_",81),oldRefresh=token("ovg_mr_",82);
const nextAccess=token("ovg_ma_",83),nextRefresh=token("ovg_mr_",84);
const signer=createPrivateKey({key:Buffer.concat([Buffer.from("302e020100300506032b657004220420","hex"),Buffer.alloc(32,73)]),format:"der",type:"pkcs8"});
const session={id:scope.session,organization_id:scope.organization,project_id:scope.project,actor_id:scope.subject,
 actor_type:"human",mode:"managed",state:"active",revoked_at:null,permission_epoch:2,capabilities:{can_read:true,can_edit:true,can_delete:false}};
const counts={preflight:0,refresh:0,bootstrap:0,unexpected:0};
const digest=b=>createHash("sha256").update(b).digest("hex");
const prefix="/api/v1/desktop/organizations/"+scope.organization+"/projects/"+scope.project+"/managed";
function reply(res,value,status=200){
 res.writeHead(status,{"content-type":"application/json","cache-control":"no-store","connection":"close"});
 res.end(JSON.stringify(value));
}
async function body(req){
 const chunks=[];let size=0;
 for await(const c of req){size+=c.length;if(size>16384)throw Error();chunks.push(c)}
 return JSON.parse(Buffer.concat(chunks).toString("utf8"));
}
const sockets=new Set();
const server=createServer({key:readFileSync(path.join(dir,"leaf.key")),cert:readFileSync(path.join(dir,"leaf.pem"))},async(req,res)=>{
 try{
  if(req.headers.host!==new URL(scope.origin).host)throw Error();
  if(req.method==="GET"&&req.url===prefix+"/sessions/"+scope.session){
   assert.equal(req.headers.authorization,"Bearer "+oldAccess);
   counts.preflight++;
   if(mode==="offline"){res.destroy();return}
   if(mode==="denied"){reply(res,{},403);return}
   reply(res,session);return;
  }
  if(req.method==="POST"&&req.url==="/api/v1/desktop/auth/refresh"){
   counts.refresh++;assert.equal(counts.refresh,1);assert.equal(counts.preflight,1);
   assert.deepEqual(await body(req),{client_id:"openvietgis-desktop",refresh_token:oldRefresh});
   if(mode==="lost_response"){res.destroy();return}
   reply(res,{access_token:mode==="unchanged_token"?oldAccess:nextAccess,
    refresh_token:mode==="unchanged_token"?oldRefresh:nextRefresh,token_type:"Bearer",expires_in:600,iss:scope.origin,
    aud:"openvietgis-desktop",sub:mode==="wrong_subject"?"00000000-0000-0000-0000-000000000099":scope.subject,
    device_id:scope.device,session_id:"00000000-0000-0000-0000-000000000001"});return;
  }
  if(req.method==="POST"&&req.url===prefix+"/bootstrap"){
   counts.bootstrap++;assert.equal(counts.bootstrap,1);assert.equal(counts.refresh,1);
   assert.equal(req.headers.authorization,"Bearer "+nextAccess);
   const input=await body(req);
   assert.deepEqual(input.layers,[layer]);assert.equal(input.consent,true);assert.equal(input.request_edit,true);
   assert.match(input.challenge,/^[0-9a-f]{32}$/);
   const snapshot=Buffer.from(JSON.stringify([{layer_id:layer,source_id:source,content_revision:"c".repeat(64),schema_revision:"b".repeat(64),
    cursor:8,permission_epoch:2,cacheable:true,has_more:false,next_offset:null,
    features:[{feature_id:"f1",geometry:{type:"Point",coordinates:[106.65,10.75]},properties:{name:"fresh-synthetic-feature",rank:15},content_revision:"c".repeat(64)}]}]));
   const now=Date.now();
   const claims=Buffer.from(JSON.stringify({version:1,scope,key_id:"windows-vault-test-v1",package_digest:digest(snapshot),
     permission_epoch:2,issued_ms:now,expires_ms:now+280000,can_edit:true}));
   const proof=Buffer.from("ovg-desktop-offline-v1:"+input.challenge+":"+digest(claims));
   const signature=sign(null,claims,signer);
   if(mode==="bad_signature")signature[0]^=1;
   reply(res,{profile:"desktop_managed_v1",scope,session,lease:claims.toString("base64"),signature:signature.toString("base64"),
    challenge_signature:sign(null,proof,signer).toString("base64"),package:snapshot.toString("base64"),server_ms:now});return;
  }
  throw Error();
 }catch{counts.unexpected++;reply(res,{},400)}
});
server.on("connection",socket=>{sockets.add(socket);socket.once("close",()=>sockets.delete(socket))});
await new Promise((resolve,reject)=>{server.once("error",reject);server.listen(0,"127.0.0.1",resolve)});
console.log(JSON.stringify({port:server.address().port}));
const last=await iterator.next();
assert.equal(last.value,"stop");
for(const socket of sockets)socket.destroy();
await new Promise(resolve=>server.close(resolve));
console.log(JSON.stringify(counts));
lines.close();
