//! Native HTTP/OAuth candidate. The legacy production service remains in place
//! until real consumer and permission-parity gates pass.
use axum::{Router, extract::{State,Path,DefaultBodyLimit}, body::Bytes, http::{HeaderMap,StatusCode,header}, response::{IntoResponse,Response}, routing::{get,post}, Json};
use jsonwebtoken::{decode,decode_header,Algorithm,DecodingKey,Validation,jwk::{JwkSet,AlgorithmParameters,EllipticCurve,KeyAlgorithm,PublicKeyUse}};
use openvietgis_mcp_rust::{Store,Owner,Error,CommandState,tools::{Registry,dispatch}};
use serde::Deserialize;
use serde_json::{Value,json};
use std::{sync::{Arc,Mutex,MutexGuard},time::{Instant,SystemTime,UNIX_EPOCH,Duration},collections::HashSet};
use uuid::Uuid;
use base64::{Engine as _,engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
const ORIGIN:&str="https://openvietgis.cloud";
const ISSUER:&str="https://openvietgis.cloud/realms/openvietgis";
const RESOURCE:&str="https://openvietgis.cloud/mcp";
const CORE:&str="http://127.0.0.1:8019/api/v1";
const JWKS:&str="http://127.0.0.1:18080/realms/openvietgis/protocol/openid-connect/certs";
const CLIENTS:[&str;2]=["openvietgis-mcp-chatgpt","openvietgis-mcp-claude"];
use openvietgis_mcp_rust::{PROTOCOLS,strict::Strict};
/// Deployment profile. Defaults are the canonical production values (what the tests exercise); the
/// environment replaces the former Python `create_from_env` (OVG_OIDC_ISSUER, OVG_MCP_RESOURCE,
/// OVG_MCP_OAUTH_CLIENTS, OVG_OIDC_JWKS_URL, OVG_MCP_FULL_TOOLS) with the same fixed-HTTPS validation.
struct Config{origin:String,host:String,issuer:String,resource:String,clients:Vec<String>,jwks_url:String,full_tools:bool}
impl Default for Config{
    fn default()->Self{Self{origin:ORIGIN.into(),host:"openvietgis.cloud".into(),issuer:ISSUER.into(),resource:RESOURCE.into(),clients:CLIENTS.iter().map(|c|(*c).into()).collect(),jwks_url:JWKS.into(),full_tools:false}}
}
static CONFIG:std::sync::OnceLock<Config>=std::sync::OnceLock::new();
// Fail closed: the unit-test profile alone opts into the full tool set (production reads OVG_MCP_FULL_TOOLS in main).
fn cfg()->&'static Config{CONFIG.get_or_init(||Config{full_tools:cfg!(test),..Config::default()})}
/// `(origin, host[:port], path)` of a fixed HTTPS URL: no credentials, query or fragment.
fn fixed_https(value:&str)->Result<(String,String,String),String>{
    let url=reqwest::Url::parse(value).map_err(|_|"OIDC issuer and MCP resource must be fixed HTTPS URLs".to_string())?;
    let host=url.host_str().filter(|_|url.scheme()=="https"&&url.username().is_empty()&&url.password().is_none()&&url.query().is_none()&&url.fragment().is_none()).ok_or("OIDC issuer and MCP resource must be fixed HTTPS URLs")?;
    let host_port=match url.port(){Some(p)=>format!("{host}:{p}"),None=>host.to_string()};
    Ok((url.origin().ascii_serialization(),host_port,url.path().to_string()))
}
impl Config{
    fn from_env()->Result<Self,String>{
        let var=|k:&str|std::env::var(k).ok().filter(|v|!v.is_empty());
        let mut c=Self::default();
        if let Some(v)=var("OVG_OIDC_ISSUER"){fixed_https(&v)?;c.issuer=v;}
        if let Some(v)=var("OVG_MCP_RESOURCE"){
            let(origin,host,path)=fixed_https(&v)?;
            if path!="/mcp"{return Err("MCP resource path must be /mcp".into())}
            c.origin=origin;c.host=host;c.resource=v;
        }
        if let Some(v)=var("OVG_MCP_OAUTH_CLIENTS"){
            c.clients=v.split(',').map(str::trim).filter(|x|!x.is_empty()).map(String::from).collect();
            if c.clients.is_empty()||c.clients.iter().any(|x|x.len()>200){return Err("Explicit approved OAuth client allowlist required".into())}
        }
        let public=format!("{}/protocol/openid-connect/certs",c.issuer.trim_end_matches('/'));
        c.jwks_url=if c.issuer==ISSUER{JWKS.into()}else{public.clone()};
        if let Some(u)=var("OVG_OIDC_JWKS_URL"){
            if u!=public&&!(c.issuer==ISSUER&&u==JWKS){return Err("Unexpected internal Keycloak JWKS endpoint".into())}
            c.jwks_url=u;
        }
        // Same as the retired Python server: the full tool set only when the variable is exactly "1"; otherwise live view/selection/navigate only.
        c.full_tools=std::env::var("OVG_MCP_FULL_TOOLS").as_deref()==Ok("1");
        Ok(c)
    }
}
const LIVE_TOOLS:[&str;3]=["gis_live_view","gis_live_selection","gis_live_navigate"];
/// Access-token shape of the trusted provider. Rauthy is the SPEC 085 target; the others stay for rollback.
#[derive(Clone)]
enum Idp{Keycloak,Kanidm(String),Rauthy}
#[derive(Clone)]
struct OAuthIssuer {
    issuer:String,
    audience:String,
    jwks_url:String,
    idp:Idp,
    cache:Arc<tokio::sync::Mutex<Option<(Instant,JwkSet)>>>,
}
impl OAuthIssuer {
    fn new(issuer:String,audience:String,jwks_url:String,idp:Idp)->Self{
        Self{issuer,audience,jwks_url,idp,cache:Arc::new(tokio::sync::Mutex::new(None))}
    }
}
// In-flight tools/call requests keyed by (OAuth subject, JSON-RPC id) so `notifications/cancelled`
// can stop exactly the caller's own request; another subject can never address it.
type Inflight=Arc<Mutex<std::collections::HashMap<(String,String),tokio::sync::watch::Sender<bool>>>>;
const MAX_INFLIGHT:usize=64;
const MAX_INFLIGHT_PER_SUBJECT:usize=16;
const NOT_CONNECTED:&str="Open and connect your GIS workspace first";
#[derive(Clone)]
struct App {store:Arc<Mutex<Store>>,registry:Arc<Registry>,http:reqwest::Client,clock:Instant,core:String,browser_issuer:String,issuers:Vec<OAuthIssuer>,inflight:Inflight}
impl App {
    fn configure_rauthy(&mut self,issuer:&str)->Result<(), &'static str>{
        // The exact string, trailing slash included, is the identity namespace shared with the Core API.
        if fixed_https(issuer).is_err()||!issuer.ends_with("/auth/v1/"){return Err("invalid Rauthy issuer")}
        self.browser_issuer=issuer.into();
        self.issuers=vec![OAuthIssuer::new(issuer.into(),cfg().resource.clone(),format!("{issuer}oidc/certs"),Idp::Rauthy)];
        Ok(())
    }
    fn configure_kanidm(&mut self,origin:&str,browser_client:&str)->Result<(), &'static str>{
        let url=reqwest::Url::parse(origin).map_err(|_|"invalid Kanidm origin")?;
        if url.scheme()!="https"||url.host_str().is_none()||!url.username().is_empty()||url.password().is_some()||url.path()!="/"||url.query().is_some()||url.fragment().is_some(){return Err("invalid Kanidm origin")}
        if !kanidm_client_id(browser_client)||cfg().clients.iter().any(|c|c==browser_client){return Err("invalid distinct browser OAuth client")}
        // Client ids become issuer and JWKS URL path segments.
        if !cfg().clients.iter().all(|c|kanidm_client_id(c)){return Err("invalid Kanidm MCP OAuth client")}
        let root=url.as_str().trim_end_matches('/');
        self.browser_issuer=format!("{root}/oauth2/openid/{browser_client}");
        self.issuers=cfg().clients.iter().map(|id|{let issuer=format!("{root}/oauth2/openid/{id}");OAuthIssuer::new(issuer.clone(),id.clone(),format!("{issuer}/public_key.jwk"),Idp::Kanidm(id.clone()))}).collect();
        Ok(())
    }
}
fn kanidm_client_id(v:&str)->bool{!v.is_empty()&&v.len()<=128&&v.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_')}
impl App{
    fn now(&self)->u64{self.clock.elapsed().as_millis().try_into().unwrap_or(u64::MAX)}
    fn store(&self)->Result<MutexGuard<'_,Store>,Failure>{self.store.lock().map_err(|_|Failure::new(503,"Workspace store unavailable"))}
}
#[derive(Debug)]
struct Failure{status:u16,msg:&'static str}
impl Failure{fn new(status:u16,msg:&'static str)->Self{Self{status,msg}}}
impl From<Error> for Failure{
    fn from(e:Error)->Self{match e{
        Error::Unavailable=>Self::new(404,"Workspace not connected or unavailable"),
        Error::AmbiguousWorkspace=>Self::new(409,"Multiple workspaces connected; call gis_workspaces and supply session_id"),
        Error::PreviousUnread=>Self::new(409,"Previous command still pending or unread"),
        Error::RateLimited=>Self::new(429,"Try again after two seconds"),
        Error::Capacity=>Self::new(429,"Workspace capacity reached"),
        Error::Invalid=>Self::new(422,"Invalid or oversized command/result"),
        Error::CommandUnavailable=>Self::new(409,"Command unavailable"),
        Error::TokenExpired=>Self::new(401,"OAuth token expired"),
        Error::Version=>Self::new(409,"Update the workspace to use this tool"),
        Error::ModeMismatch=>Self::new(409,"Tool not available in the active workspace mode; call gis_workspaces"),
    }}
}
impl IntoResponse for Failure{
    fn into_response(self)->Response{respond(self.status,json!({"error":self.msg}))}
}
/// With no explicit session_id and no connected workspace the caller needs the reconnect instruction.
fn workspace_failure(e:Error,target:Option<Uuid>)->Failure{
    if e==Error::Unavailable&&target.is_none(){Failure::new(404,NOT_CONNECTED)}else{e.into()}
}
/// Actionable tool failure body; same states and codes as the legacy Python adapter's `bridge_failure`.
fn failure_value(e:&Failure)->Value{
    if e.status==404&&e.msg==NOT_CONNECTED{
        return json!({"ok":false,"state":"workspace_not_connected","code":"WORKSPACE_NOT_CONNECTED","status":404,
            "message":"Chưa kết nối phiên bản đồ OpenVietGIS với tài khoản AI này.",
            "action":"Mở OpenVietGIS, đăng nhập cùng tài khoản, chọn dự án, nhấn AI Copilot → Kết nối AI và giữ tab bản đồ mở. Sau đó gọi lại lệnh.",
            "url":cfg().origin});
    }
    json!({"ok":false,"state":"failed","code":"GIS_WORKSPACE_ERROR","message":e.msg,"status":e.status})
}
fn respond(status:u16,v:Value)->Response{
    let mut response=(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),Json(v)).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));response
}
fn hdr<'a>(h:&'a HeaderMap,k:&str)->&'a str{h.get(k).and_then(|x|x.to_str().ok()).unwrap_or("")}
fn uuid(s:&Value)->Result<Uuid,Failure>{s.as_str().and_then(|s|Uuid::parse_str(s).ok()).ok_or(Failure::new(422,"Invalid identifier"))}
fn origin_ok(h:&HeaderMap)->bool{!h.contains_key(header::ORIGIN)||hdr(h,"origin")==cfg().origin}
fn trusted_host(h:&HeaderMap)->bool{hdr(h,"host")==cfg().host}
fn unix_now()->u64{SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()}
fn unauthorized()->Response{
    let mut r=respond(401,json!({"error":"invalid_token","error_description":"Authentication required"}));
    if let Ok(v)=header::HeaderValue::from_str(&format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\"",cfg().origin)){r.headers_mut().insert(header::WWW_AUTHENTICATE,v);}
    r
}
/// poll/ping/prepare/close carry no required body (retired Python `optional_body` semantics): a non-JSON or empty request is `{}`.
fn optional(body:&Bytes,h:&HeaderMap)->Result<Value,Failure>{
    if body.is_empty()||hdr(h,"content-type").split(';').next()!=Some("application/json"){return Ok(json!({}))}
    parse(body,h)
}
fn parse(body:&Bytes,h:&HeaderMap)->Result<Value,Failure>{
    if hdr(h,"content-type").split(';').next()!=Some("application/json"){return Err(Failure::new(415,"JSON required"))}
    openvietgis_mcp_rust::strict::object(body).map_err(|(status,msg)|Failure::new(status,msg))
}
#[derive(Deserialize)]
struct Claims{iss:String,sub:String,azp:Option<String>,client_id:Option<String>,scope:String,typ:Option<String>,exp:u64,iat:u64}
async fn verify(app:&App,h:&HeaderMap)->Result<Claims,Failure>{
    let err=||Failure::new(401,"Invalid OAuth token");
    let token=hdr(h,"authorization").strip_prefix("Bearer ").filter(|v|!v.is_empty()&&v.len()<=12000).ok_or_else(err)?;
    // Untrusted issuer is used ONLY to choose a preconfigured trust profile, never a network URL.
    let raw=B64URL.decode(token.split('.').nth(1).ok_or_else(err)?).map_err(|_|err())?;
    let route=serde_json::from_slice::<Strict>(&raw).map_err(|_|err())?.0;
    let profile=app.issuers.iter().find(|p|route["iss"].as_str()==Some(p.issuer.as_str())).ok_or_else(err)?;
    let head=decode_header(token).map_err(|_|err())?;
    let allowed:&[Algorithm]=match profile.idp{Idp::Keycloak=>&[Algorithm::RS256],Idp::Kanidm(_)=>&[Algorithm::ES256],Idp::Rauthy=>&[Algorithm::EdDSA,Algorithm::RS256]};
    let algorithm=head.alg;
    if !allowed.contains(&algorithm)||head.jku.is_some()||head.jwk.is_some()||head.x5u.is_some(){return Err(err())}
    // RFC 9068 header type keeps an ID token from the same client out of the resource server.
    if !matches!(profile.idp,Idp::Keycloak)&&head.typ.as_deref()!=Some("at+jwt"){return Err(err())}
    let kid=head.kid.filter(|k|!k.is_empty()&&k.len()<=256).ok_or_else(err)?;
    let mut cache=profile.cache.lock().await;
    if cache.as_ref().is_none_or(|(t,k)|t.elapsed()>Duration::from_secs(300)||k.find(&kid).is_none()){
        if cache.as_ref().is_some_and(|(t,k)|t.elapsed()<Duration::from_secs(5)&&k.find(&kid).is_none()){return Err(err())}
        let mut r=app.http.get(&profile.jwks_url).send().await.map_err(|_|err())?.error_for_status().map_err(|_|err())?;
        let mut bytes=Vec::new();while let Some(chunk)=r.chunk().await.map_err(|_|err())?{if chunk.len()>131072usize.saturating_sub(bytes.len()){return Err(err())}bytes.extend_from_slice(&chunk)}
        let keys: JwkSet=serde_json::from_slice(&bytes).map_err(|_|err())?;
        if keys.keys.is_empty()||keys.keys.len()>32{return Err(err())}
        let mut ids=HashSet::new();if keys.keys.iter().filter_map(|k|k.common.key_id.as_deref()).any(|id|!ids.insert(id)){return Err(err())}
        *cache=Some((Instant::now(),keys));
    }
    let jwk=cache.as_ref().and_then(|(_,k)|k.find(&kid)).ok_or_else(err)?;
    if jwk.common.public_key_use.as_ref().is_some_and(|u|*u!=PublicKeyUse::Signature){return Err(err())}
    match (&jwk.algorithm,algorithm,jwk.common.key_algorithm){
        (AlgorithmParameters::EllipticCurve(k),Algorithm::ES256,Some(KeyAlgorithm::ES256)) if k.curve==EllipticCurve::P256=>{},
        (AlgorithmParameters::RSA(_),Algorithm::RS256,None|Some(KeyAlgorithm::RS256))=>{},
        (AlgorithmParameters::OctetKeyPair(k),Algorithm::EdDSA,Some(KeyAlgorithm::EdDSA)) if k.curve==EllipticCurve::Ed25519=>{},
        _=>return Err(err()),
    }
    let key=DecodingKey::from_jwk(jwk).map_err(|_|err())?;drop(cache);
    let mut v=Validation::new(algorithm);
    v.set_audience(&[&profile.audience]);v.set_issuer(&[&profile.issuer]);v.set_required_spec_claims(&["exp","iat","iss","aud","sub"]);v.leeway=0;v.validate_nbf=true;
    let claims=decode::<Claims>(token,&key,&v).map_err(|_|err())?.claims;
    let client_ok=match &profile.idp{
        Idp::Kanidm(client)=>claims.client_id.as_deref()==Some(client.as_str())&&Uuid::parse_str(&claims.sub).is_ok(),
        // `Bearer` excludes DPoP-bound tokens, whose proof this server does not check.
        Idp::Keycloak|Idp::Rauthy=>claims.typ.as_deref()==Some("Bearer")&&claims.azp.as_deref().is_some_and(|azp|cfg().clients.iter().any(|c|c==azp)),
    };
    if claims.iss!=profile.issuer||!client_ok||claims.sub.is_empty()||!claims.scope.split_whitespace().any(|s|s=="gis:live")||claims.exp<=unix_now()||claims.exp<=claims.iat||claims.exp-claims.iat>3600||claims.iat>unix_now().saturating_add(30){return Err(err())}
    Ok(claims)
}
fn browser_guard(h:&HeaderMap)->Result<String,Failure>{
    if !trusted_host(h)||hdr(h,"origin")!=cfg().origin||hdr(h,"x-ovg-ai")!="1"{return Err(Failure::new(403,"Trusted GIS origin required"))}
    let cookies=hdr(h,"cookie");let mut values=cookies.split(';').filter_map(|c|c.trim().strip_prefix("ovg_session="));
    let cookie=values.next().filter(|v|!v.is_empty()&&v.len()<=1024).ok_or(Failure::new(401,"Sign in to OpenVietGIS"))?;
    if values.next().is_some()||cookie.chars().any(|c|c.is_control()||c.is_whitespace()){return Err(Failure::new(401,"Invalid GIS session"))}
    Ok(cookie.to_string())
}
async fn identity(app:&App,cookie:&str,org:Uuid,project:Uuid)->Result<Owner,Failure>{
    async fn get(app:&App,cookie:&str,path:&str)->Result<Value,Failure>{
        let r=app.http.get(format!("{}{path}",app.core)).header(header::COOKIE,format!("ovg_session={cookie}")).send().await.map_err(|_|Failure::new(403,"GIS identity unavailable"))?;
        if r.status()!=StatusCode::OK{return Err(Failure::new(if r.status()==StatusCode::UNAUTHORIZED{401}else{403},"GIS permission unavailable"))}
        r.json().await.map_err(|_|Failure::new(403,"GIS identity verification failed"))
    }
    let access_path=format!("/organizations/{org}/projects/{project}/access/mine");
    let (me,links,access)=tokio::try_join!(get(app,cookie,"/me"),get(app,cookie,"/me/identity-links"),get(app,cookie,&access_path))?;
    if me["status"]!="active"||access["restricted"]!=false{return Err(Failure::new(403,"Unrestricted project read access required"))}
    let subjects:HashSet<_>=links.as_array().ok_or(Failure::new(403,"Identity links unavailable"))?.iter().filter(|x|x["issuer"]==app.browser_issuer.as_str()).filter_map(|x|x["subject"].as_str()).collect();
    if subjects.len()!=1{return Err(Failure::new(403,"Exactly one linked identity from the configured identity provider required"))}
    let subject=subjects.into_iter().next().unwrap_or_default().to_string();
    let user_id=uuid(&me["id"]).map_err(|_|Failure::new(403,"Invalid GIS identity"))?;
    Ok(Owner{user_id,subject,organization_id:org,project_id:project})
}
async fn open(State(app):State<App>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    let cookie=browser_guard(&h)?;let v=parse(&body,&h)?;
    let org=uuid(&v["organization_id"])?;let project=uuid(&v["project_id"])?;
    let version=v.get("workspace_version").and_then(Value::as_u64).filter(|v|*v==1||*v==2).unwrap_or(0) as u8;let version=if cfg().full_tools{version}else{0};
    let owner=identity(&app,&cookie,org,project).await?;
    let mut store=app.store()?;let mode=v.get("workspace_mode").and_then(Value::as_str).unwrap_or("gis");if !["gis","cad","3d"].contains(&mode){return Err(Failure::new(422,"Invalid workspace mode"))}let result=store.open(owner.clone(),version,app.now())?;store.set_mode(result.session_id,&result.browser_token,&owner,mode,app.now())?;
    Ok(respond(201,json!(result)))
}
async fn browser_identity(app:&App,h:&HeaderMap,id:Uuid)->Result<(Owner,String),Failure>{
    let cookie=browser_guard(h)?;let token=hdr(h,"x-ovg-bridge").to_string();
    let old=app.store()?.browser_owner(id,&token,app.now())?;
    let fresh=identity(app,&cookie,old.organization_id,old.project_id).await?;
    if fresh!=old{return Err(Failure::new(403,"Workspace authorization changed"))}
    Ok((fresh,token))
}
async fn browser_action(State(app):State<App>,Path((id,action)):Path<(Uuid,String)>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    let v=optional(&body,&h)?;let(owner,token)=browser_identity(&app,&h,id).await?;
    let now=app.now();let mut s=app.store()?;
    if let Some(mode)=v.get("workspace_mode").and_then(Value::as_str){s.set_mode(id,&token,&owner,mode,now)?;}
    let r=match action.as_str(){
        "ping"=>{s.ping(id,&token,&owner,now)?;json!({"alive":true})},
        "poll"=>{let c=s.poll(id,&token,&owner,now)?;json!({"command":c.map(|c|json!({"id":c.id,"method":c.method,"params":c.params,"expires_in":c.expires_at_ms.saturating_sub(now) as f64/1000.0}))})},
        "close"=>{s.close(id,&token,&owner,now)?;json!({"closed":true})},
        _=>return Err(Failure::new(404,"Unknown action"))
    };Ok(respond(200,r))
}
async fn browser_command(State(app):State<App>,Path((id,cid,action)):Path<(Uuid,Uuid,String)>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    let v=if action=="ack"{parse(&body,&h)?}else{optional(&body,&h)?};let(owner,token)=browser_identity(&app,&h,id).await?;
    let now=app.now();let mut s=app.store()?;
    if let Some(mode)=v.get("workspace_mode").and_then(Value::as_str){s.set_mode(id,&token,&owner,mode,now)?;}
    let r=match action.as_str(){
        "prepare"=>json!({"authorized":true,"expires_in":s.prepare(id,&token,&owner,cid,now)? as f64/1000.0}),
        "ack"=>{let ok=v["ok"].as_bool().ok_or(Failure::new(422,"Invalid acknowledgement"))?;s.ack(id,&token,&owner,cid,ok,v["result"].clone(),now)?;json!({"accepted":true})},
        _=>return Err(Failure::new(404,"Unknown action"))
    };Ok(respond(200,r))
}
async fn metadata(State(app):State<App>)->Response{respond(200,json!({"resource":cfg().resource,"authorization_servers":app.issuers.iter().map(|p|p.issuer.as_str()).collect::<Vec<_>>(),"scopes_supported":["gis:live"],"bearer_methods_supported":["header"]}))}
fn rpc(id:Value,v:Value)->Response{respond(200,json!({"jsonrpc":"2.0","id":id,"result":v}))}
fn rpc_error(id:Value,code:i64,msg:&str)->Response{respond(200,json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}}))}
fn tool_result(v:Value,error:bool)->Value{json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v,"isError":error})}
// --- in-flight request tracking, cancellation and progress streaming (UNVERIFIED: not compiled or run) ---
struct Tracked{map:Inflight,key:(String,String)}
impl Drop for Tracked{fn drop(&mut self){if let Ok(mut m)=self.map.lock(){m.remove(&self.key);}}}
fn track(app:&App,subject:&str,id:&Value)->Result<(Tracked,tokio::sync::watch::Receiver<bool>),Failure>{
    let key=(subject.to_owned(),id.to_string());
    let mut m=app.inflight.lock().map_err(|_|Failure::new(503,"Request registry unavailable"))?;
    if m.len()>=MAX_INFLIGHT||m.keys().filter(|k|k.0==subject).count()>=MAX_INFLIGHT_PER_SUBJECT||m.contains_key(&key){
        return Err(Failure::new(429,"Too many in-flight requests or duplicate request id"))
    }
    let(tx,rx)=tokio::sync::watch::channel(false);
    m.insert(key.clone(),tx);
    Ok((Tracked{map:app.inflight.clone(),key},rx))
}
/// `notifications/cancelled`: only the same OAuth subject's own request id can be addressed.
fn cancel_inflight(app:&App,subject:&str,request_id:&Value){
    if let Ok(m)=app.inflight.lock(){if let Some(tx)=m.get(&(subject.to_owned(),request_id.to_string())){let _=tx.send(true);}}
}
/// JSON-RPC message for a finished tools/call; `None` is a cancelled request.
fn call_message(id:Value,outcome:Option<Result<Value,Failure>>)->Value{
    match outcome{
        None=>json!({"jsonrpc":"2.0","id":id,"error":{"code":-32800,"message":"Request cancelled"}}),
        Some(Ok(out))=>json!({"jsonrpc":"2.0","id":id,"result":tool_result(out,false)}),
        Some(Err(e))=>json!({"jsonrpc":"2.0","id":id,"result":tool_result(failure_value(&e),true)}),
    }
}
struct Events(tokio::sync::mpsc::Receiver<Bytes>);
impl futures_core::Stream for Events{
    type Item=Result<Bytes,std::convert::Infallible>;
    fn poll_next(mut self:std::pin::Pin<&mut Self>,cx:&mut std::task::Context<'_>)->std::task::Poll<Option<Self::Item>>{
        self.0.poll_recv(cx).map(|o|o.map(Ok))
    }
}
fn sse_event(v:&Value)->Bytes{Bytes::from(format!("event: message\ndata: {v}\n\n"))}
/// Streamable-HTTP SSE answer: `notifications/progress` every 2 s while the GIS user decides, then the
/// final JSON-RPC response. A disconnecting client drops the work future, which cancels the pending command.
fn stream_call(app:App,claims:Claims,id:Value,name:String,args:Value,token:Value,guard:Tracked,mut cancel:tokio::sync::watch::Receiver<bool>)->Response{
    let(tx,rx)=tokio::sync::mpsc::channel::<Bytes>(8);
    tokio::spawn(async move{
        let _guard=guard;
        let work=operate(&app,&claims,&name,&args);tokio::pin!(work);
        let period=Duration::from_secs(2);
        let mut tick=tokio::time::interval_at(tokio::time::Instant::now()+period,period);
        let mut step=0u64;
        let outcome=loop{
            tokio::select!{
                r=&mut work=>break Some(r),
                _=async { let _=cancel.wait_for(|c|*c).await; }=>break None,
                _=tx.closed()=>return,
                _=tick.tick()=>{
                    step+=1;
                    let note=json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":token,"progress":step,"message":"Waiting for GIS workspace approval"}});
                    if tx.send(sse_event(&note)).await.is_err(){return}
                }
            }
        };
        let _=tx.send(sse_event(&call_message(id,outcome))).await;
    });
    let mut response=Response::new(axum::body::Body::from_stream(Events(rx)));
    let headers=response.headers_mut();
    headers.insert(header::CONTENT_TYPE,header::HeaderValue::from_static("text/event-stream"));
    headers.insert(header::CACHE_CONTROL,header::HeaderValue::from_static("no-store"));
    headers.insert("x-accel-buffering",header::HeaderValue::from_static("no"));
    response
}
async fn operate(app:&App,claims:&Claims,name:&str,args:&Value)->Result<Value,Failure>{
    operate_subject(app,&claims.sub,claims.exp,name,args).await
}
async fn operate_subject(app:&App,subject:&str,expires:u64,name:&str,args:&Value)->Result<Value,Failure>{
    if !cfg().full_tools&&!LIVE_TOOLS.contains(&name){return Err(Failure::new(422,"Tool unavailable in the restricted profile"))}
    let(target,params)=app.registry.call(name,args)?;
    if expires<=unix_now(){return Err(Failure::new(401,"OAuth token expired"))}
    if name=="gis_workspaces"{return Ok(json!({"workspaces":app.store()?.list(subject,app.now())}))}
    if name=="gis_operation_status"{
        let ticket=uuid(&params["operation_ticket"])?;let now=app.now();let mut s=app.store()?;
        let id=s.resolve(subject,target,now).map_err(|e|workspace_failure(e,target))?;return Ok(json!(s.result(subject,id,ticket,now)?))
    }
    let(method,version,ttl)=dispatch(name);let now=app.now();
    let deadline=now.saturating_add(expires.saturating_sub(unix_now()).saturating_mul(1000));
    let(id,cid)=app.store()?.submit(subject,target,method,params,version,ttl,deadline,now).map_err(|e|workspace_failure(e,target))?;
    if ttl>40_000{return Ok(json!({"state":"queued","session_id":id,"operation_ticket":cid,"expires_in":ttl.min(deadline.saturating_sub(now))/1000,"next":"Wait for browser approval; call gis_operation_status with the same session_id and ticket. Do not resubmit."}))}
    // Cancellation of the HTTP future also cancels an uncompleted command.
    struct Cancel<'a>{app:&'a App,subject:&'a str,id:Uuid,cid:Uuid}
    impl Drop for Cancel<'_>{fn drop(&mut self){if let Ok(mut s)=self.app.store(){let _=s.cancel(self.subject,self.id,self.cid,self.app.now());}}}
    let _guard=Cancel{app,subject:subject,id,cid};
    loop{
        if expires<=unix_now(){return Err(Failure::new(401,"OAuth token expired"))}
        let r=app.store()?.result(subject,id,cid,app.now())?;
        match r.state{
            CommandState::Done=>return Ok(json!({"acknowledged":true,"result":r.result})),
            CommandState::Denied|CommandState::Expired=>return Err(Failure::new(409,"GIS user declined or command expired")),
            _=>{}
        }
        if app.now().saturating_sub(now)>43_000{return Err(Failure::new(409,"GIS acknowledgement timed out"))}
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
/// Wave 2 native host bridge. Call only with claims verified by the OAuth boundary.
/// Wave 3 supplies the provider and user-facing entry; no new remote route here.
#[allow(dead_code)]
async fn run_workspace_agent<M, MF>(app:&App,claims:&Claims,session:Uuid,allowed:Vec<String>,skill:Option<&str>,user:String,cancel:tokio::sync::watch::Receiver<bool>,model:M)->Result<openvietgis_mcp_rust::agent::Report,Failure>
where M:FnMut(openvietgis_mcp_rust::agent::ModelRequest)->MF, MF:std::future::Future<Output=Result<openvietgis_mcp_rust::agent::Reply,openvietgis_mcp_rust::agent::ProviderError>>{
    if claims.exp<=unix_now(){return Err(Failure::new(401,"OAuth token expired"))}
    app.store()?.resolve(&claims.sub,Some(session),app.now())?;
    let mut agent=openvietgis_mcp_rust::agent::Agent::new(&app.registry,session,allowed,Duration::from_secs(300));
    if let Some(name)=skill{agent=agent.with_skill(name).map_err(|_|Failure::new(422,"Unknown GIS skill"))?;}
    Ok(agent.run(user,cancel,model,|call|async move{
        match operate(app,claims,&call.name,&call.arguments).await{
            Ok(value)=>openvietgis_mcp_rust::agent::from_dispatch(&call,value),
            Err(_)=>openvietgis_mcp_rust::agent::ToolOutcome::Failed
        }
    }).await)
}

// Wave 3: opt-in first-party model gateway. Disabled unless the operator allowlists
// a subject and configures a provider. Never accept a caller-supplied URL or key.
fn provider_allowed(subject:&str)->bool{
    std::env::var("OVG_AI_ALLOWED_SUBJECTS").ok().is_some_and(|s|s.split(',').any(|x|x.trim()==subject&&!subject.is_empty()))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentInput {provider:String, expected_model:String, user:String, skill:Option<String>, consent:bool, allow_writes:bool, #[serde(default)] multi_agent:bool, #[serde(default)] vision_consent:bool, snapshot:Option<openvietgis_mcp_rust::vision::Input>}
async fn provider_list(State(app):State<App>,Path(id):Path<Uuid>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    let v=parse(&body,&h)?;if v!=json!({}){return Err(Failure::new(422,"Invalid provider request"))}
    let(owner,_)=browser_identity(&app,&h,id).await?;
    let providers=if provider_allowed(&owner.subject){openvietgis_mcp_rust::provider::Provider::ALL.into_iter().filter_map(openvietgis_mcp_rust::provider::Config::from_env).map(|c|c.descriptor()).collect::<Vec<_>>()}else{vec![]};
    let acp_agents=if provider_allowed(&owner.subject)&&openvietgis_mcp_rust::acp::Remote::from_env().is_some(){openvietgis_mcp_rust::acp::Remote::agents()}else{vec![]};
    Ok(respond(200,json!({"providers":providers,"acp_agents":acp_agents,"platform":openvietgis_mcp_rust::platform::manifest()})))
}
fn active_agents()->&'static Mutex<HashSet<String>>{
    static ACTIVE:std::sync::OnceLock<Mutex<HashSet<String>>>=std::sync::OnceLock::new();
    ACTIVE.get_or_init(||Mutex::new(HashSet::new()))
}
struct AgentSlot(String);
impl AgentSlot{
    fn acquire(subject:&str)->Result<Self,Failure>{let mut a=active_agents().lock().map_err(|_|Failure::new(503,"Agent unavailable"))?;if a.len()>=4||!a.insert(subject.into()){return Err(Failure::new(429,"Agent capacity reached"))}Ok(Self(subject.into()))}
}
impl Drop for AgentSlot{fn drop(&mut self){if let Ok(mut a)=active_agents().lock(){a.remove(&self.0);}}}
// Bounded, process-local jobs. No raw GIS observations or provider-native reasoning are retained.
struct AgentJob {owner:Owner,session:Uuid,created:Instant,cancel:tokio::sync::watch::Sender<bool>,result:Option<Value>}
fn agent_jobs()->&'static Mutex<std::collections::HashMap<Uuid,AgentJob>>{
    static JOBS:std::sync::OnceLock<Mutex<std::collections::HashMap<Uuid,AgentJob>>>=std::sync::OnceLock::new();
    JOBS.get_or_init(||Mutex::new(std::collections::HashMap::new()))
}
fn prune_jobs(j:&mut std::collections::HashMap<Uuid,AgentJob>){
    j.retain(|_,v|v.result.is_none()||v.created.elapsed()<Duration::from_secs(900));
    while j.len()>=64{
        let old=j.iter().filter(|(_,v)|v.result.is_some()).min_by_key(|(_,v)|v.created).map(|(id,_)|*id);
        if let Some(id)=old{j.remove(&id);}else{break}
    }
}
struct AgentJobGuard(Uuid);
impl Drop for AgentJobGuard{
    fn drop(&mut self){if let Ok(mut jobs)=agent_jobs().lock(){if let Some(job)=jobs.get_mut(&self.0){if job.result.is_none(){job.result=Some(json!({"stop":"worker_interrupted","uncertain_call":"unknown","calls":null,"model_steps":null}));}}}}
}
async fn agent_job_action(State(app):State<App>,Path((id,action)):Path<(Uuid,String)>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    let v=parse(&body,&h)?;
    if v.as_object().is_none_or(|o|o.len()!=1||!o.contains_key("run_id")){return Err(Failure::new(422,"Invalid agent job request"))}
    let run=uuid(&v["run_id"])?;
    let(owner,_)=browser_identity(&app,&h,id).await?;
    let mut jobs=agent_jobs().lock().map_err(|_|Failure::new(503,"Agent job store unavailable"))?;
    let job=jobs.get_mut(&run).filter(|j|j.owner==owner&&j.session==id).ok_or(Failure::new(404,"Agent job not found"))?;
    match action.as_str(){
        "status"=>Ok(respond(200,job.result.clone().map(|r|json!({"state":"done","report":r})).unwrap_or(json!({"state":"running"})))),
        "cancel"=>{let _=job.cancel.send(true);Ok(respond(200,json!({"state":"cancel_requested"})))},
        _=>Err(Failure::new(404,"Unknown agent action"))
    }
}
// Wave 4: shared pacing and scope. The lock covers dispatch and its acknowledgement,
// not model inference. Children never receive asynchronous raster or mutation tools.
struct TeamHost<'a>{app:&'a App,headers:&'a HeaderMap,owner:&'a Owner,session:Uuid,deadline:u64,pace:tokio::sync::Mutex<tokio::time::Instant>}
impl TeamHost<'_>{
    async fn model(&self,gateway:&openvietgis_mcp_rust::provider::Gateway,request:openvietgis_mcp_rust::agent::ModelRequest)->Result<openvietgis_mcp_rust::agent::Reply,openvietgis_mcp_rust::agent::ProviderError>{
        use openvietgis_mcp_rust::agent::ProviderError;
        if unix_now()>=self.deadline||!provider_allowed(&self.owner.subject){return Err(ProviderError::Fatal)}
        match browser_identity(self.app,self.headers,self.session).await{Ok((fresh,_)) if fresh==*self.owner=>gateway.complete(request).await,_=>Err(ProviderError::Fatal)}
    }
    async fn dispatch(&self,call:openvietgis_mcp_rust::agent::ToolCall)->openvietgis_mcp_rust::agent::ToolOutcome{
        use openvietgis_mcp_rust::agent::{ToolOutcome,from_dispatch};
        let mut next=self.pace.lock().await;
        if call.arguments["session_id"]!=json!(self.session){return ToolOutcome::Failed}
        if call.name!="gis_operation_status"{tokio::time::sleep_until(*next).await;}
        if unix_now()>=self.deadline||!provider_allowed(&self.owner.subject){return ToolOutcome::Failed}
        match browser_identity(self.app,self.headers,self.session).await{
            Ok((fresh,_)) if fresh==*self.owner=>{
                if call.name!="gis_operation_status"{*next=tokio::time::Instant::now()+Duration::from_millis(2050);}
                match operate_subject(self.app,&self.owner.subject,self.deadline,&call.name,&call.arguments).await{Ok(value)=>from_dispatch(&call,value),Err(_)=>ToolOutcome::Failed}
            },
            _=>ToolOutcome::Failed
        }
    }
    async fn child(&self,gateway:&openvietgis_mcp_rust::provider::Gateway,budget:Arc<openvietgis_mcp_rust::team::Budget>,parent:&[String],task:Option<openvietgis_mcp_rust::team::Task>,cancel:tokio::sync::watch::Receiver<bool>)->Option<Value>{
        use openvietgis_mcp_rust::{agent::Agent,team};
        let task=task?;
        let child_gateway=gateway.fork();
        let allowed=task.role.allowed(&self.app.registry,parent);
        let agent=Agent::new(&self.app.registry,self.session,allowed,Duration::from_secs(self.deadline.saturating_sub(unix_now()))).with_team(budget,false).with_skill(task.role.skill()).ok()?;
        let g=&child_gateway;
        let report=agent.run(task.task,cancel,|request|self.model(g,request),|call|self.dispatch(call)).await;
        Some(team::summary(task.role,&report))
    }
    async fn delegate(&self,gateway:&openvietgis_mcp_rust::provider::Gateway,budget:Arc<openvietgis_mcp_rust::team::Budget>,parent:&[String],call:openvietgis_mcp_rust::agent::ToolCall,cancel:tokio::sync::watch::Receiver<bool>,reports:&Mutex<Vec<Value>>)->openvietgis_mcp_rust::agent::ToolOutcome{
        use openvietgis_mcp_rust::{agent::ToolOutcome,team};
        let Some(tasks)=team::tasks(&call.arguments)else{return ToolOutcome::Failed};
        let expected_count=tasks.len();
        if !budget.children(expected_count){return ToolOutcome::Failed}
        let mut it=tasks.into_iter();
        let (a,b,c)=tokio::join!(self.child(gateway,budget.clone(),parent,it.next(),cancel.clone()),self.child(gateway,budget.clone(),parent,it.next(),cancel.clone()),self.child(gateway,budget,parent,it.next(),cancel));
        let batch:Vec<Value>=[a,b,c].into_iter().flatten().collect();
        let ok=batch.len()==expected_count&&batch.iter().all(|r|r["complete"]==true&&r["uncertain_call"].is_null()&&r["unresolved_ticket"].is_null());
        if let Ok(mut r)=reports.lock(){r.extend(batch.clone());}
        if ok{ToolOutcome::Completed(json!({"untrusted_agent_reports":batch}))}else{ToolOutcome::Failed}
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AcpInput{agent:String,task:String,consent:bool}
async fn browser_acp(State(app):State<App>,Path(id):Path<Uuid>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    use openvietgis_mcp_rust::acp::{self,Remote};
    let input:AcpInput=serde_json::from_value(parse(&body,&h)?).map_err(|_|Failure::new(422,"Invalid ACP request"))?;
    let run_id=Uuid::new_v4();
    let req=acp::Input{agent:input.agent,task:input.task,run_id};
    if !input.consent||!req.valid(){return Err(Failure::new(422,"Explicit coding-agent consent required"))}
    let(owner,_)=browser_identity(&app,&h,id).await?;
    if !provider_allowed(&owner.subject)||!Remote::agents().contains(&req.agent){return Err(Failure::new(403,"ACP agent not allowed"))}
    let remote=Remote::from_env().ok_or(Failure::new(503,"Isolated runner not configured"))?;
    let slot=AgentSlot::acquire(&owner.subject)?;
    let(cancel_tx,mut cancel)=tokio::sync::watch::channel(false);
    {
        let mut jobs=agent_jobs().lock().map_err(|_|Failure::new(503,"Agent job store unavailable"))?;
        prune_jobs(&mut jobs);
        if jobs.len()>=64{return Err(Failure::new(429,"Agent job capacity reached"))}
        jobs.insert(run_id,AgentJob{owner:owner.clone(),session:id,created:Instant::now(),cancel:cancel_tx,result:None});
    }
    tokio::spawn(async move{
        let _slot=slot;let _guard=AgentJobGuard(run_id);
        let report=if *cancel.borrow()||!provider_allowed(&owner.subject){acp::Report::failed("cancelled")}else{
            let work=remote.run(req);tokio::pin!(work);
            loop{
                tokio::select!{
                    biased;
                    changed = cancel.changed() => {
                        let cancelled = {
                            let value = cancel.borrow_and_update();
                            *value
                        };
                        if changed.is_err() || cancelled {
                            remote.cancel(run_id).await;
                            break acp::Report::failed("cancelled");
                        }
                    },
                    r=&mut work=>break r,
                    _=tokio::time::sleep(Duration::from_secs(5))=>{
                        if !provider_allowed(&owner.subject)||!matches!(browser_identity(&app,&h,id).await,Ok((fresh,_)) if fresh==owner){
                            remote.cancel(run_id).await;break acp::Report::failed("cancelled")
                        }
                    }
                }
            }
        };
        let value=json!({"stop":report.stop,"answer":report.answer,"calls":0,"model_steps":null,"acp":true,"denied":report.denied,"frames":report.frames,"unverified_advice":true});
        if let Ok(mut jobs)=agent_jobs().lock(){if let Some(job)=jobs.get_mut(&run_id){job.result=Some(value);}}
    });
    Ok(respond(202,json!({"run_id":run_id,"state":"running"})))
}

async fn browser_agent(State(app):State<App>,Path(id):Path<Uuid>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
    use openvietgis_mcp_rust::{agent::Agent,provider::{Provider,Config,Gateway}};
    let v=parse(&body,&h)?;let input:AgentInput=serde_json::from_value(v).map_err(|_|Failure::new(422,"Invalid agent request"))?;
    if !input.consent||input.user.trim().is_empty()||input.user.len()>16000{return Err(Failure::new(422,"Explicit provider consent and request required"))}
    let(owner,_)=browser_identity(&app,&h,id).await?;
    if !provider_allowed(&owner.subject){return Err(Failure::new(403,"Model gateway not enabled for this account"))}
    let p=Provider::parse(&input.provider).ok_or(Failure::new(422,"Unsupported provider"))?;
    let cfg=Config::from_env(p).ok_or(Failure::new(503,"Provider not configured"))?;
    if cfg.descriptor()["model"]!=input.expected_model.as_str(){return Err(Failure::new(409,"Provider model changed; refresh consent"))}
    if input.snapshot.is_some()!=input.vision_consent{return Err(Failure::new(422,"Explicit image consent required"))}
    let snapshot=match input.snapshot{
        Some(img)=>{
            if cfg.descriptor()["vision"]!=true{return Err(Failure::new(422,"Selected model not enabled for vision"))}
            Some(openvietgis_mcp_rust::vision::Snapshot::validate(img).ok_or(Failure::new(422,"Invalid map snapshot"))?)
        },None=>None
    };
    let vision_metadata=snapshot.as_ref().map(|s|s.metadata());
    let _slot=AgentSlot::acquire(&owner.subject)?;
    let mut gateway=Gateway::new(cfg).map_err(|_|Failure::new(503,"Provider unavailable"))?;
    if let Some(img)=snapshot{gateway=gateway.with_snapshot(img).map_err(|_|Failure::new(422,"Vision unavailable"))?;}
    let allowed=app.registry.list().iter().filter(|t|{
        let name=t["name"].as_str().unwrap_or("");
        // Administration remains excluded even when the user permits editing.
        !["gis_plugin_activate","gis_plugin_disable","gis_plugin_create","gis_plugin_update","gis_plugin_records"].contains(&name)
        && (input.allow_writes||t["annotations"]["readOnlyHint"]==true)
    }).filter_map(|t|t["name"].as_str().map(str::to_owned)).collect::<Vec<_>>();
    // Validate the selected skill before accepting the run.
    if let Some(skill)=input.skill.as_deref(){if openvietgis_mcp_rust::skills::get(&json!({"name":skill})).is_none(){return Err(Failure::new(422,"Unknown GIS skill"))}}
    let (cancel_tx,cancel)=tokio::sync::watch::channel(false);
    let run_id=Uuid::new_v4();
    {
        let mut jobs=agent_jobs().lock().map_err(|_|Failure::new(503,"Agent job store unavailable"))?;
        prune_jobs(&mut jobs);
        if jobs.len()>=64{return Err(Failure::new(429,"Agent job capacity reached"))}
        jobs.insert(run_id,AgentJob{owner:owner.clone(),session:id,created:Instant::now(),cancel:cancel_tx,result:None});
    }
    let deadline=unix_now().saturating_add(300);
    // The user explicitly started this job. The worker is bounded and every GIS/model
    // call revalidates the same browser identity. The slot lives until the worker exits.
    tokio::spawn(async move{
        let _slot=_slot;
        let _job_guard=AgentJobGuard(run_id);
        let budget=Arc::new(openvietgis_mcp_rust::team::Budget::default());
        let reports=Mutex::new(Vec::new());
        let mut agent=Agent::new(&app.registry,id,allowed.clone(),Duration::from_secs(300)).with_team(budget.clone(),input.multi_agent);
        if let Some(skill)=input.skill.as_deref(){
            match agent.with_skill(skill){
                Ok(a)=>agent=a,
                Err(_)=>{if let Ok(mut jobs)=agent_jobs().lock(){if let Some(job)=jobs.get_mut(&run_id){job.result=Some(json!({"stop":"invalid_input","calls":0,"model_steps":0}));}}return}
            }
        }
        let host=TeamHost{app:&app,headers:&h,owner:&owner,session:id,deadline,pace:tokio::sync::Mutex::new(tokio::time::Instant::now())};
        let host_ref=&host;let g=&gateway;let b=&budget;let parent=&allowed;let child_cancel=&cancel;let logs=&reports;
        let report=agent.run(input.user,cancel.clone(),|request|host_ref.model(g,request),|call|async move{
            if call.name==openvietgis_mcp_rust::team::DELEGATE{
                host_ref.delegate(g,b.clone(),parent,call,child_cancel.clone(),logs).await
            }else{host_ref.dispatch(call).await}
        }).await;
        let totals=budget.snapshot();
        let children=reports.lock().map(|r|r.clone()).unwrap_or_default();
        let value=json!({"stop":report.stop,"answer":report.answer,"model_steps":totals["model_steps"],"calls":totals["calls"],"model_attempts":totals["model_attempts"],"children":children,"child_count":totals["children"],"snapshot":vision_metadata,"context":report.context,"unresolved_ticket":report.unresolved_ticket,"uncertain_call":report.uncertain_call});
        if let Ok(mut jobs)=agent_jobs().lock(){if let Some(job)=jobs.get_mut(&run_id){job.result=Some(value);}}
    });
    Ok(respond(202,json!({"run_id":run_id,"state":"running"})))
}

async fn mcp(State(app):State<App>,h:HeaderMap,body:Bytes)->Response{
    if !trusted_host(&h)||!origin_ok(&h){return respond(403,json!({"error":"Untrusted origin"}))}
    let claims=match verify(&app,&h).await{Ok(c)=>c,Err(_)=>return unauthorized()};
    let v=match parse(&body,&h){Ok(v)=>v,Err(e)=>return e.into_response()};
    let id=v.get("id").cloned().unwrap_or(Value::Null);
    if v["jsonrpc"]!="2.0"||(!id.is_null()&&!id.is_string()&&!id.is_number()){return rpc_error(id,-32600,"Invalid request")}
    let method=v["method"].as_str().unwrap_or("");
    if method.is_empty(){return rpc_error(id,-32600,"Invalid method")}
    // Newer protocol revisions mirror the method in a header that gateways route on; a mismatch is never honoured.
    let declared=hdr(&h,"mcp-method");
    if !declared.is_empty()&&declared!=method{return respond(400,json!({"error":"Mcp-Method header does not match the request method"}))}
    if v.get("id").is_none(){
        if method=="notifications/cancelled"{cancel_inflight(&app,&claims.sub,&v["params"]["requestId"]);}
        return StatusCode::ACCEPTED.into_response()
    }
    let version=hdr(&h,"mcp-protocol-version");
    if !version.is_empty()&&!PROTOCOLS.contains(&version){return respond(400,json!({"error":"Unsupported MCP protocol version"}))}
    match method{
        "initialize"=>{let requested=v["params"]["protocolVersion"].as_str().unwrap_or("");let protocol=if PROTOCOLS.contains(&requested){requested}else{PROTOCOLS[3]};rpc(id,json!({"protocolVersion":protocol,"serverInfo":{"name":"OpenVietGIS Live Rust","version":"0.2.0"},"capabilities":{"tools":{"listChanged":false},"prompts":{"listChanged":false},"experimental":{"openvietgis.aiPlatform":openvietgis_mcp_rust::platform::manifest()}},"instructions":format!("{}{}",openvietgis_mcp_rust::policy::GIS_INSTRUCTIONS,openvietgis_mcp_rust::policy::PROMPT_HINT)}))},
        "ping"=>rpc(id,json!({})),
        "prompts/list"=>{if v.get("params").is_some_and(|p| !p.as_object().is_some_and(|o| o.is_empty())){rpc_error(id,-32602,"Invalid prompt list parameters")}else{rpc(id,openvietgis_mcp_rust::skills::list())}},
        "prompts/get"=>match openvietgis_mcp_rust::skills::get(&v["params"]){Some(p)=>rpc(id,p),None=>rpc_error(id,-32602,"Unknown prompt or invalid arguments")},
        "tools/list"=>rpc(id,json!({"tools":app.registry.list().iter().filter(|t|cfg().full_tools||LIVE_TOOLS.contains(&t["name"].as_str().unwrap_or(""))).collect::<Vec<_>>()})),
        "tools/call"=>{
            let name=v["params"]["name"].as_str().unwrap_or("").to_owned();
            let args=v["params"].get("arguments").cloned().unwrap_or(json!({}));
            let (guard,mut cancel)=match track(&app,&claims.sub,&id){Ok(t)=>t,Err(e)=>return rpc_error(id,-32600,e.msg)};
            // Progress streaming is opt-in: the client must send a progressToken and accept text/event-stream.
            let progress=v["params"]["_meta"].get("progressToken").filter(|t|t.is_number()||t.as_str().is_some_and(|s|s.len()<=256)).cloned();
            if let Some(token)=progress.filter(|_|hdr(&h,"accept").split(',').any(|p|p.trim().starts_with("text/event-stream"))){
                return stream_call(app,claims,id,name,args,token,guard,cancel)
            }
            let outcome=tokio::select!{r=operate(&app,&claims,&name,&args)=>Some(r),_=cancel.wait_for(|c|*c)=>None};
            drop(guard);
            respond(200,call_message(id,outcome))
        },
        _=>rpc_error(id,-32601,"Method not found")
    }
}
async fn mcp_get(State(app):State<App>,h:HeaderMap)->Response{
    if !trusted_host(&h)||!origin_ok(&h){return respond(403,json!({"error":"Untrusted origin"}))}
    if verify(&app,&h).await.is_err(){return unauthorized()}
    StatusCode::METHOD_NOT_ALLOWED.into_response()
}
fn app(core:String,jwks_url:String)->Result<App,reqwest::Error>{
    Ok(App{store:Arc::new(Mutex::new(Store::default())),registry:Arc::new(Registry::new()),http:reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(5)).build()?,clock:Instant::now(),core,browser_issuer:cfg().issuer.clone(),issuers:vec![OAuthIssuer::new(cfg().issuer.clone(),cfg().resource.clone(),jwks_url,Idp::Keycloak)],inflight:Arc::default()})
}
fn routes(app:App)->Router{
    Router::new()
        .route("/.well-known/oauth-protected-resource/mcp",get(metadata))
        .route("/mcp",post(mcp).get(mcp_get))
        .route("/ai-copilot/sessions",post(open))
        .route("/ai-copilot/sessions/{id}/{action}",post(browser_action))
        .route("/ai-copilot/agent/mobile/{org}/{project}/{action}",post(mobile_agent_action))
        .route("/ai-copilot/agent/{id}/providers",post(provider_list))
        .route("/ai-copilot/agent/{id}/run",post(browser_agent))
        .route("/ai-copilot/agent/{id}/acp",post(browser_acp))
        .route("/ai-copilot/agent/{id}/{action}",post(agent_job_action))
        .route("/ai-copilot/sessions/{id}/commands/{cid}/{action}",post(browser_command))
        .layer(DefaultBodyLimit::max(128_000))
        .with_state(app)
}
#[tokio::main]
async fn main()->Result<(),Box<dyn std::error::Error>>{
    CONFIG.set(Config::from_env()?).map_err(|_|"deployment profile already initialised")?;
    let mut app=app(CORE.into(),cfg().jwks_url.clone())?;
    let set=|k:&str|std::env::var_os(k).is_some_and(|v|!v.is_empty());
    if set("OVG_MCP_RAUTHY_ISSUER"){
        if set("OVG_MCP_KANIDM_ORIGIN")||set("OVG_MCP_KANIDM_BROWSER_CLIENT"){return Err("select either the Rauthy or the Kanidm profile".into())}
        app.configure_rauthy(&std::env::var("OVG_MCP_RAUTHY_ISSUER")?)?;
    }else if let Some(origin)=std::env::var_os("OVG_MCP_KANIDM_ORIGIN"){
        let origin=origin.into_string().map_err(|_|"invalid Kanidm origin encoding")?;
        let browser=std::env::var("OVG_MCP_KANIDM_BROWSER_CLIENT").map_err(|_|"Kanidm browser client required")?;
        app.configure_kanidm(&origin,&browser)?;
    }else if set("OVG_MCP_KANIDM_BROWSER_CLIENT"){
        // A half-configured Kanidm profile must not silently fall back to the Keycloak issuer.
        return Err("OVG_MCP_KANIDM_ORIGIN required with OVG_MCP_KANIDM_BROWSER_CLIENT".into())
    }
    // Loopback only, behind the reviewed reverse proxy; /mcp and /ai-copilot/** must reach this one process.
    let listen:std::net::SocketAddr=std::env::var("OVG_MCP_LISTEN").unwrap_or_else(|_|"127.0.0.1:9188".into()).parse()?;
    if !listen.ip().is_loopback(){return Err("OVG_MCP_LISTEN must be a loopback address".into())}
    let listener=tokio::net::TcpListener::bind(listen).await?;
    println!("native MCP service listening on {listen}");
    axum::serve(listener,routes(app)).await?;Ok(())
}
#[cfg(test)]mod tests{
    use super::*;
    use base64::{Engine as _,engine::general_purpose::URL_SAFE_NO_PAD};
    use jsonwebtoken::{encode,Header,EncodingKey};
    use ring::{rsa::PublicKeyComponents, signature::RsaKeyPair};

    #[test]fn duplicate_json_rejected(){
        let mut h=HeaderMap::new();h.insert(header::CONTENT_TYPE,header::HeaderValue::from_static("application/json"));
        assert!(parse(&Bytes::from_static(br#"{"x":1,"x":2}"#),&h).is_err());
        assert!(parse(&Bytes::from_static(br#"{"x":{"a":1,"a":2}}"#),&h).is_err());
        assert!(parse(&Bytes::from_static(br#"{"x":1}"#),&h).is_ok());
    }

    async fn serve(router:Router)->(String,tokio::task::JoinHandle<()>){
        let l=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url=format!("http://{}",l.local_addr().unwrap());
        let task=tokio::spawn(async move{axum::serve(l,router).await.unwrap()});
        (url,task)
    }
    fn sign(key:&EncodingKey,claims:Value)->String{
        let mut h=Header::new(Algorithm::RS256);h.kid=Some("test-key".into());
        encode(&h, &claims, key).unwrap()
    }
    fn claims(subject:&str)->Value{
        let t=unix_now();json!({"iss":ISSUER,"sub":subject,"aud":RESOURCE,"azp":CLIENTS[0],"scope":"openid gis:live","typ":"Bearer","iat":t,"exp":t+900})
    }
    async fn post_rpc(client:&reqwest::Client,url:&str,token:&str,method:&str,params:Value)->reqwest::Response{
        client.post(format!("{url}/mcp")).header("host","openvietgis.cloud").bearer_auth(token).json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params})).send().await.unwrap()
    }
    async fn browser(client:&reqwest::Client,url:&str,path:&str,token:Option<&str>,data:Value)->reqwest::Response{
        let req=client.post(format!("{url}/ai-copilot/sessions{path}")).header("host","openvietgis.cloud").header("origin",ORIGIN).header("x-ovg-ai","1").header("cookie","ovg_session=test-cookie");
        let req=if let Some(t)=token{req.header("x-ovg-bridge",t)}else{req};req.json(&data).send().await.unwrap()
    }
    #[tokio::test]
    async fn kanidm_access_tokens_are_bound_to_dedicated_mcp_clients() {
        // Ephemeral P-256 key generated per run (ring); no key material in the source.
        let (private,x,y)={
            use ring::{rand::SystemRandom,signature::{EcdsaKeyPair,KeyPair,ECDSA_P256_SHA256_FIXED_SIGNING as P256}};
            let rng=SystemRandom::new();
            let pkcs8=EcdsaKeyPair::generate_pkcs8(&P256,&rng).unwrap();
            let pair=EcdsaKeyPair::from_pkcs8(&P256,pkcs8.as_ref(),&rng).unwrap();
            let point=pair.public_key().as_ref().to_vec();
            (pkcs8.as_ref().to_vec(),B64URL.encode(&point[1..33]),B64URL.encode(&point[33..]))
        };
        let jwks=json!({"keys":[{"kty":"EC","alg":"ES256","use":"sig","kid":"ec-test","crv":"P-256","x":x,"y":y}]});
        let (keys,keys_task)=serve(Router::new().route("/jwks",get(move||{let j=jwks.clone();async move{Json(j)}}))).await;
        let mut service=app("http://127.0.0.1:1/api/v1".into(),format!("{keys}/jwks")).unwrap();
        assert!(service.configure_kanidm("http://identity.invalid","openvietgis-web").is_err());
        assert!(service.configure_kanidm("https://identity.invalid","openvietgis-mcp-chatgpt").is_err());
        service.configure_kanidm("https://identity.invalid","openvietgis-web").unwrap();
        assert_eq!(service.browser_issuer,"https://identity.invalid/oauth2/openid/openvietgis-web");
        assert_eq!(service.issuers.len(),2);
        // Only the JWKS transport is local in this synthetic fixture.
        for p in &mut service.issuers{p.jwks_url=format!("{keys}/jwks");}
        let issuer=service.issuers[0].issuer.clone();let now=unix_now();
        let claims=json!({"iss":issuer,"sub":Uuid::new_v4(),"aud":CLIENTS[0],"client_id":CLIENTS[0],"scope":"openid gis:live","iat":now,"nbf":now,"exp":now+900});
        let sign=|c:&Value,typ:&str|{let mut h=Header::new(Algorithm::ES256);h.kid=Some("ec-test".into());h.typ=Some(typ.into());encode(&h,c,&EncodingKey::from_ec_der(&private)).unwrap()};
        let headers=|token:String|{let mut h=HeaderMap::new();h.insert(header::AUTHORIZATION,header::HeaderValue::from_str(&format!("Bearer {token}")).unwrap());h};
        assert!(verify(&service,&headers(sign(&claims,"at+jwt"))).await.is_ok());
        assert!(verify(&service,&headers(sign(&claims,"JWT"))).await.is_err());
        for (field,bad) in [("iss",json!(service.browser_issuer)),("aud",json!("finance-web")),("client_id",json!(CLIENTS[1])),("scope",json!("openid")),("sub",json!("not-a-uuid")),("exp",json!(now)),("nbf",json!(now+900)),("exp",json!(now+3601)),("iat",json!(now+60))]{let mut c=claims.clone();c[field]=bad;assert!(verify(&service,&headers(sign(&c,"at+jwt"))).await.is_err(),"accepted {field}");}
        keys_task.abort();
    }
    #[tokio::test]
    async fn signed_oauth_and_multi_project_browser_roundtrip(){
        // Synthetic signing key committed for this localhost test fixture.
        let der = include_bytes!("../tests/fixtures/rs256-test-only.der");
        let pair = RsaKeyPair::from_der(der).unwrap();
        let public = PublicKeyComponents::<Vec<u8>>::from(pair.public());
        let key = EncodingKey::from_rsa_der(der);
        let jwks = json!({"keys":[{
            "kty": "RSA", "kid": "test-key", "alg": "RS256", "use": "sig",
            "n": URL_SAFE_NO_PAD.encode(public.n), "e": URL_SAFE_NO_PAD.encode(public.e),
        }]});
        let uid=Uuid::new_v4();let org=Uuid::new_v4();let project_a=Uuid::new_v4();let project_b=Uuid::new_v4();
        let core_router=Router::new()
            .route("/jwks",get(move||{let j=jwks.clone();async move{Json(j)}}))
            .route("/api/v1/me",get(move|h:HeaderMap|async move{if hdr(&h,"cookie")!="ovg_session=test-cookie"{return respond(401,json!({}))}respond(200,json!({"id":uid,"status":"active"}))}))
            .route("/api/v1/me/identity-links",get(||async{Json(json!([{"issuer":ISSUER,"subject":"alice"}]))}))
            .route("/api/v1/organizations/{org}/projects/{project}/access/mine",get(move|Path((o,p)):Path<(Uuid,Uuid)>|async move{Json(json!({"restricted":o!=org||(p!=project_a&&p!=project_b)}))}));
        let (core,core_task)=serve(core_router).await;
        let service=app(format!("{core}/api/v1"),format!("{core}/jwks")).unwrap();
        let (url,task)=serve(routes(service.clone())).await;
        let client=reqwest::Client::new();
        let valid=sign(&key,claims("alice"));
        let mut wrong=claims("alice");wrong["aud"]=json!("other-resource");
        assert_eq!(post_rpc(&client,&url,&sign(&key,wrong),"tools/list",json!({})).await.status(),401);
        let mut wrong=claims("alice");wrong["scope"]=json!("openid");
        assert_eq!(post_rpc(&client,&url,&sign(&key,wrong),"tools/list",json!({})).await.status(),401);
        let mut wrong=claims("alice");wrong["azp"]=json!("openvietgis-web");
        assert_eq!(post_rpc(&client,&url,&sign(&key,wrong),"tools/list",json!({})).await.status(),401);
        assert_eq!(post_rpc(&client,&url,"invalid","tools/list",json!({})).await.status(),401);
        let init:Value=post_rpc(&client,&url,&valid,"initialize",json!({"protocolVersion":"2026-07-28"})).await.json().await.unwrap();
        assert_eq!(init["result"]["protocolVersion"],"2026-07-28");
        assert_eq!(init["result"]["capabilities"]["prompts"]["listChanged"],false);
        let prompts:Value=post_rpc(&client,&url,&valid,"prompts/list",json!({})).await.json().await.unwrap();
        assert_eq!(prompts["result"]["prompts"].as_array().unwrap().len(),6);
        let skill:Value=post_rpc(&client,&url,&valid,"prompts/get",json!({"name":"explore-data"})).await.json().await.unwrap();
        assert_eq!(skill["result"]["messages"][0]["content"]["type"],"text");
        let invalid:Value=post_rpc(&client,&url,&valid,"prompts/get",json!({"name":"missing"})).await.json().await.unwrap();
        assert_eq!(invalid["error"]["code"],-32602);
        assert_eq!(post_rpc(&client,&url,"invalid","prompts/list",json!({})).await.status(),401);
        let legacy:Value=post_rpc(&client,&url,&valid,"initialize",json!({"protocolVersion":"2025-11-25"})).await.json().await.unwrap();
        assert_eq!(legacy["result"]["protocolVersion"],"2025-11-25");
        let listed:Value=post_rpc(&client,&url,&valid,"tools/list",json!({})).await.json().await.unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(),39);
        let denied=browser(&client,&url,"",None,json!({"organization_id":org,"project_id":Uuid::new_v4(),"workspace_version":2})).await;
        assert_eq!(denied.status(),403);
        let a:Value=browser(&client,&url,"",None,json!({"organization_id":org,"project_id":project_a,"workspace_version":2})).await.json().await.unwrap();
        let b:Value=browser(&client,&url,"",None,json!({"organization_id":org,"project_id":project_b,"workspace_version":2})).await.json().await.unwrap();
        let sa=a["session_id"].as_str().unwrap();let sb=b["session_id"].as_str().unwrap();
        let ta=a["browser_token"].as_str().unwrap();let tb=b["browser_token"].as_str().unwrap();
        // The new provider route must share the same browser identity and explicit consent.
        let provider_req=|id:&str,token:&str,action:&str,payload:Value|{
            client.post(format!("{url}/ai-copilot/agent/{id}/{action}")).header("host","openvietgis.cloud").header("origin",ORIGIN).header("x-ovg-ai","1").header("cookie","ovg_session=test-cookie").header("x-ovg-bridge",token).json(&payload)
        };
        assert_eq!(provider_req(sa,tb,"providers",json!({})).send().await.unwrap().status(),404);
        assert_eq!(provider_req(sa,ta,"providers",json!({"url":"http://127.0.0.1"})).send().await.unwrap().status(),422);
        assert_eq!(provider_req(sa,ta,"run",json!({"provider":"openai","expected_model":"fixture","user":"inspect","skill":null,"consent":false,"allow_writes":false})).send().await.unwrap().status(),422);
        assert_eq!(provider_req(sa,ta,"run",json!({"provider":"openai","expected_model":"fixture","user":"inspect","skill":null,"consent":true,"allow_writes":false,"api_key":"not-accepted"})).send().await.unwrap().status(),422);
        assert_eq!(provider_req(sa,ta,"providers",json!({})).send().await.unwrap().status(),200);
        assert_eq!(provider_req(sa,ta,"status",json!({"run_id":Uuid::new_v4()})).send().await.unwrap().status(),404);
        assert_eq!(provider_req(sa,ta,"acp",json!({"agent":"codex","task":"inspect","consent":false})).send().await.unwrap().status(),422);
        assert_eq!(provider_req(sa,ta,"acp",json!({"agent":"codex","task":"inspect","consent":true,"command":"shell"})).send().await.unwrap().status(),422);

        let many:Value=post_rpc(&client,&url,&valid,"tools/call",json!({"name":"gis_workspaces","arguments":{}})).await.json().await.unwrap();
        assert_eq!(many["result"]["structuredContent"]["workspaces"].as_array().unwrap().len(),2);
        let amb:Value=post_rpc(&client,&url,&valid,"tools/call",json!({"name":"gis_live_view","arguments":{}})).await.json().await.unwrap();
        assert_eq!(amb["result"]["structuredContent"]["status"],409);
        let other=sign(&key,claims("mallory"));
        let other_result:Value=post_rpc(&client,&url,&other,"tools/call",json!({"name":"gis_live_view","arguments":{"session_id":sb}})).await.json().await.unwrap();
        assert_eq!(other_result["result"]["structuredContent"]["status"],404);
        let (c,u,t,id)=(client.clone(),url.clone(),valid.clone(),sb.to_string());
        let call=tokio::spawn(async move{post_rpc(&c,&u,&t,"tools/call",json!({"name":"gis_live_view","arguments":{"session_id":id}})).await.json::<Value>().await.unwrap()});
        tokio::time::sleep(Duration::from_millis(100)).await;
        let no:Value=browser(&client,&url,&format!("/{sa}/poll"),Some(ta),json!({})).await.json().await.unwrap();
        assert!(no["command"].is_null());
        let wrong=browser(&client,&url,&format!("/{sb}/poll"),Some(ta),json!({})).await;assert_eq!(wrong.status(),404);
        let cmd:Value=browser(&client,&url,&format!("/{sb}/poll"),Some(tb),json!({})).await.json().await.unwrap();
        let cid=cmd["command"]["id"].as_str().unwrap();
        assert_eq!(cmd["command"]["method"],"map_view");
        let prep:Value=browser(&client,&url,&format!("/{sb}/commands/{cid}/prepare"),Some(tb),json!({})).await.json().await.unwrap();
        assert_eq!(prep["authorized"],true);
        let ack=browser(&client,&url,&format!("/{sb}/commands/{cid}/ack"),Some(tb),json!({"ok":true,"result":{"crs":"EPSG:4326","center":[1,2],"bbox":[0,0,3,3],"zoom":6,"unapproved_extra":"hidden"}})).await;
        assert_eq!(ack.status(),200);
        let result=call.await.unwrap();assert_eq!(result["result"]["structuredContent"]["acknowledged"],true);
        assert!(result["result"]["structuredContent"]["result"].get("unapproved_extra").is_none());
        use openvietgis_mcp_rust::agent::{Reply,ToolCall,Stop};
        let auth=verify(&service,&{
            let mut headers=HeaderMap::new();
            headers.insert(header::AUTHORIZATION,format!("Bearer {valid}").parse().unwrap());headers
        }).await.unwrap();
        let scoped=Uuid::parse_str(sa).unwrap();
        let (_cancel_tx,cancel)=tokio::sync::watch::channel(false);
        let mut turns=0;
        let run=run_workspace_agent(&service,&auth,scoped,vec!["gis_live_view".into()],None,"inspect map".into(),cancel,|_|{
            turns+=1;
            std::future::ready(Ok(if turns==1{Reply{text:String::new(),calls:vec![ToolCall{id:"view".into(),name:"gis_live_view".into(),arguments:json!({})}]}}else{Reply{text:"verified".into(),calls:vec![]}}))
        });
        let browser_driver=async{
            tokio::time::sleep(Duration::from_millis(100)).await;
            let cmd:Value=browser(&client,&url,&format!("/{sa}/poll"),Some(ta),json!({})).await.json().await.unwrap();
            let cid=cmd["command"]["id"].as_str().unwrap();
            assert_eq!(cmd["command"]["method"],"map_view");
            let prep=browser(&client,&url,&format!("/{sa}/commands/{cid}/prepare"),Some(ta),json!({})).await;
            assert_eq!(prep.status(),200);
            let ack=browser(&client,&url,&format!("/{sa}/commands/{cid}/ack"),Some(ta),json!({"ok":true,"result":{"crs":"EPSG:4326","center":[1,2],"bbox":[0,0,3,3],"zoom":6}})).await;
            assert_eq!(ack.status(),200);
        };
        let (report,())=tokio::join!(run,browser_driver);
        let report=report.unwrap();assert_eq!(report.stop,Stop::Complete);assert_eq!(report.calls,1);
        // A header that contradicts the body method is refused before any work happens.
        let mismatch=client.post(format!("{url}/mcp")).header("host","openvietgis.cloud").header("mcp-method","tools/call").bearer_auth(&valid).json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).send().await.unwrap();
        assert_eq!(mismatch.status(),400);
        // notifications/cancelled: only the owner's own request id can be cancelled.
        tokio::time::sleep(Duration::from_millis(2100)).await;
        let sb_owned=sb.to_string();
        let (c,u,t)=(client.clone(),url.clone(),valid.clone());
        let pending=tokio::spawn(async move{c.post(format!("{u}/mcp")).header("host","openvietgis.cloud").bearer_auth(&t).json(&json!({"jsonrpc":"2.0","id":"cancel-me","method":"tools/call","params":{"name":"gis_live_view","arguments":{"session_id":sb_owned}}})).send().await.unwrap().json::<Value>().await.unwrap()});
        let notify=|token:String|{let c=client.clone();let u=url.clone();async move{c.post(format!("{u}/mcp")).header("host","openvietgis.cloud").bearer_auth(token).json(&json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"cancel-me"}})).send().await.unwrap().status()}};
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(notify(other.clone()).await,202);
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(!pending.is_finished(),"another subject cancelled the request");
        assert_eq!(notify(valid.clone()).await,202);
        let cancelled=pending.await.unwrap();
        assert_eq!(cancelled["error"]["code"],-32800);
        // Opt-in SSE: progressToken + Accept text/event-stream returns the final message as an event.
        tokio::time::sleep(Duration::from_millis(2100)).await;
        let streamed=client.post(format!("{url}/mcp")).header("host","openvietgis.cloud").header("accept","application/json, text/event-stream").bearer_auth(&valid)
            .json(&json!({"jsonrpc":"2.0","id":"sse","method":"tools/call","params":{"name":"gis_live_view","arguments":{"session_id":sa},"_meta":{"progressToken":"p1"}}})).send();
        let approve=async{
            tokio::time::sleep(Duration::from_millis(150)).await;
            let cmd:Value=browser(&client,&url,&format!("/{sa}/poll"),Some(ta),json!({})).await.json().await.unwrap();
            let cid=cmd["command"]["id"].as_str().unwrap();
            assert_eq!(browser(&client,&url,&format!("/{sa}/commands/{cid}/prepare"),Some(ta),json!({})).await.status(),200);
            let ack=browser(&client,&url,&format!("/{sa}/commands/{cid}/ack"),Some(ta),json!({"ok":true,"result":{"crs":"EPSG:4326","center":[1,2],"bbox":[0,0,3,3],"zoom":6}})).await;
            assert_eq!(ack.status(),200);
        };
        let (streamed,())=tokio::join!(streamed,approve);
        let streamed=streamed.unwrap();
        assert_eq!(streamed.headers()["content-type"].to_str().unwrap(),"text/event-stream");
        let text=streamed.text().await.unwrap();
        assert!(text.contains("event: message")&&text.contains("\"acknowledged\":true"),"{text}");
        task.abort();core_task.abort();
    }
    #[test]fn deployment_profile_urls_are_fixed_https(){
        for bad in ["http://x.example/mcp","https://u@x.example/mcp","https://x.example/mcp?q=1","https://x.example/mcp#f","not a url"]{assert!(fixed_https(bad).is_err(),"{bad}");}
        let(origin,host,path)=fixed_https("https://mcp.example:8443/mcp").unwrap();
        assert_eq!((origin.as_str(),host.as_str(),path.as_str()),("https://mcp.example:8443","mcp.example:8443","/mcp"));
        assert!(Config::default().clients.len()==2&&!Config::default().full_tools,"production default is the restricted profile");
        assert!(cfg().full_tools,"unit tests opt into the full tool set explicitly");
        assert_eq!(LIVE_TOOLS.len(),3);
    }
    // Ported from the retired Python test_same_origin_identity_and_restricted_scope (session-cookie boundary).
    #[test]fn browser_guard_requires_trusted_origin_and_one_session_cookie(){
        let mut h=HeaderMap::new();
        h.insert("host",cfg().host.parse().unwrap());h.insert("origin",cfg().origin.parse().unwrap());h.insert("x-ovg-ai","1".parse().unwrap());
        assert_eq!(browser_guard(&h).unwrap_err().status,401,"no cookie");
        h.insert("cookie","ovg_session=alice".parse().unwrap());assert_eq!(browser_guard(&h).unwrap(),"alice");
        h.insert("cookie","ovg_session=a; ovg_session=b".parse().unwrap());assert_eq!(browser_guard(&h).unwrap_err().status,401,"duplicate cookie");
        h.insert("cookie","ovg_session=alice".parse().unwrap());h.remove("x-ovg-ai");assert_eq!(browser_guard(&h).unwrap_err().status,403,"missing AI marker");
    }
    // Ported from the retired Python test_invalid_token_dates: exp/iat are JSON integers only.
    #[test]fn token_dates_must_be_integers(){
        let base=json!({"iss":"i","sub":"s","scope":"gis:live","iat":1,"exp":2});
        assert!(serde_json::from_value::<Claims>(base.clone()).is_ok());
        for(k,v)in [("exp",json!("300")),("exp",json!(300.5)),("iat",json!(true)),("exp",json!(null))]{let mut c=base.clone();c[k]=v;assert!(serde_json::from_value::<Claims>(c).is_err(),"{k}");}
    }
    #[test]fn failures_are_actionable_and_cancellation_is_a_protocol_error(){
        let none=failure_value(&workspace_failure(Error::Unavailable,None));
        assert_eq!((none["code"].as_str(),none["state"].as_str()),(Some("WORKSPACE_NOT_CONNECTED"),Some("workspace_not_connected")));
        let targeted=failure_value(&workspace_failure(Error::Unavailable,Some(Uuid::new_v4())));
        assert_eq!((targeted["code"].as_str(),targeted["status"].as_u64()),(Some("GIS_WORKSPACE_ERROR"),Some(404)));
        assert_eq!(call_message(json!(1),None)["error"]["code"],-32800);
        assert_eq!(call_message(json!(1),Some(Err(Failure::new(409,"x"))))["result"]["isError"],true);
    }
    #[tokio::test]
    async fn request_tracking_is_per_subject_bounded_and_released(){
        let service=app("http://127.0.0.1:1/api/v1".into(),"http://127.0.0.1:1/jwks".into()).unwrap();
        let(guard,rx)=track(&service,"alice",&json!("r1")).unwrap();
        assert!(track(&service,"alice",&json!("r1")).is_err(),"duplicate id");
        assert!(track(&service,"bob",&json!("r1")).is_ok(),"ids are scoped to the subject");
        cancel_inflight(&service,"mallory",&json!("r1"));assert!(!*rx.borrow());
        cancel_inflight(&service,"alice",&json!("r1"));assert!(*rx.borrow());
        drop(guard);assert!(track(&service,"alice",&json!("r1")).is_ok(),"released on drop");
        let mut held=vec![];
        for i in 0..MAX_INFLIGHT_PER_SUBJECT{held.push(track(&service,"carol",&json!(i)).unwrap());}
        assert!(track(&service,"carol",&json!("one more")).is_err());
    }
}

// Dedicated native bearer profile. No browser cookie or synthetic browser
// workspace, no local file upload, no GIS writes. The Core rechecks identity
// and unrestricted read access before every model request and tool dispatch.
async fn native_ai_owner(app:&App,token:&str,org:Uuid,project:Uuid)->Result<(Owner,Uuid),Failure>{
 let response=app.http.get(format!("{}/mobile/organizations/{org}/projects/{project}/ai-context",app.core)).bearer_auth(token).send().await.map_err(|_|Failure::new(503,"Mobile identity unavailable"))?;
 if response.status()!=StatusCode::OK{return Err(Failure::new(403,"Mobile AI authorization unavailable"));}
 let bytes=response.bytes().await.map_err(|_|Failure::new(503,"Mobile identity unavailable"))?;
 if bytes.len()>8192{return Err(Failure::new(403,"Invalid mobile identity"));}
 let v:Value=serde_json::from_slice(&bytes).map_err(|_|Failure::new(403,"Invalid mobile identity"))?;
 if v["organization_id"]!=json!(org)||v["project_id"]!=json!(project)||v["profile"]!="mobile_metadata_only"{return Err(Failure::new(403,"Mobile identity mismatch"));}
 let uid=uuid(&v["user_id"])?;let session=uuid(&v["session_id"])?;
 Ok((Owner{user_id:uid,subject:format!("mobile:{uid}"),organization_id:org,project_id:project},session))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NativeAgentInput{provider:String,expected_model:String,user:String,consent:bool}
async fn mobile_agent_action(State(app):State<App>,Path((org,project,action)):Path<(Uuid,Uuid,String)>,h:HeaderMap,body:Bytes)->Result<Response,Failure>{
 use openvietgis_mcp_rust::{agent::{Agent,ToolOutcome,ProviderError},provider::{Provider,Config,Gateway}};
 if std::env::var("OVG_MOBILE_AI_ENABLED").as_deref()!=Ok("1")||!trusted_host(&h)||h.contains_key(header::COOKIE)||h.contains_key(header::ORIGIN){return Err(Failure::new(403,"Mobile AI unavailable"));}
 let token=hdr(&h,"authorization").strip_prefix("Bearer ").filter(|s|s.len()==50&&s.starts_with("ovg_ma_")&&s[7..].bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-')).ok_or(Failure::new(401,"Mobile bearer required"))?.to_owned();
 let v=parse(&body,&h)?;
 let (owner,session)=native_ai_owner(&app,&token,org,project).await?;
 match action.as_str(){
 "providers"=>{
  if v!=json!({}){return Err(Failure::new(422,"Invalid provider request"));}
  let providers=Provider::ALL.into_iter().filter_map(Config::from_env).map(|c|c.descriptor()).collect::<Vec<_>>();
  Ok(respond(200,json!({"providers":providers,"profile":"mobile_metadata_only"})))
 },
 "status"|"cancel"=>{
  if v.as_object().is_none_or(|o|o.len()!=1||!o.contains_key("run_id")){return Err(Failure::new(422,"Invalid job request"));}
  let run=uuid(&v["run_id"])?;
  let mut jobs=agent_jobs().lock().map_err(|_|Failure::new(503,"Agent unavailable"))?;
  let job=jobs.get_mut(&run).filter(|j|j.owner==owner&&j.session==session).ok_or(Failure::new(404,"Job not found"))?;
  if action=="cancel"{let _=job.cancel.send(true);return Ok(respond(200,json!({"state":"cancel_requested"})));}
  Ok(respond(200,job.result.clone().map(|r|json!({"state":"done","report":r})).unwrap_or(json!({"state":"running"}))))
 },
 "run"=>{
  let input:NativeAgentInput=serde_json::from_value(v).map_err(|_|Failure::new(422,"Invalid agent input"))?;
  if !input.consent||input.user.trim().is_empty()||input.user.len()>4096{return Err(Failure::new(422,"Explicit consent and bounded task required"));}
  let cfg=Config::from_env(Provider::parse(&input.provider).ok_or(Failure::new(422,"Unknown provider"))?).ok_or(Failure::new(503,"Provider unavailable"))?;
  if cfg.descriptor()["model"]!=input.expected_model{return Err(Failure::new(409,"Model changed"));}
  let gateway=Gateway::new(cfg).map_err(|_|Failure::new(503,"Provider unavailable"))?;
  let slot=AgentSlot::acquire(&owner.subject)?;
  let(run_id,(tx,cancel))=(Uuid::new_v4(),tokio::sync::watch::channel(false));
  {let mut jobs=agent_jobs().lock().map_err(|_|Failure::new(503,"Agent unavailable"))?;prune_jobs(&mut jobs);if jobs.len()>=64{return Err(Failure::new(429,"Agent capacity reached"));}
   jobs.insert(run_id,AgentJob{owner:owner.clone(),session,created:Instant::now(),cancel:tx,result:None});}
  tokio::spawn(async move{
   let _slot=slot;let _guard=AgentJobGuard(run_id);
   let agent=Agent::new(&app.registry,session,["gis_layers".to_owned()],Duration::from_secs(120));
   let model_app=&app;let model_token=&token;let model_owner=&owner;let gateway=&gateway;
   let tool_app=&app;let tool_token=&token;let tool_owner=&owner;
   let report=agent.run(input.user,cancel,|req|async move{
    match native_ai_owner(model_app,model_token,org,project).await{
     Ok((fresh,s)) if fresh==*model_owner&&s==session=>gateway.complete(req).await,
     _=>Err(ProviderError::Fatal),
    }
   },|call|async move{
    if call.name!="gis_layers"||call.arguments["session_id"]!=json!(session){return ToolOutcome::Failed;}
    if !matches!(native_ai_owner(tool_app,tool_token,org,project).await,Ok((fresh,s)) if fresh==*tool_owner&&s==session){return ToolOutcome::Failed;}
    let Ok((_,params))=tool_app.registry.call(&call.name,&call.arguments)else{return ToolOutcome::Failed;};
    let mut req=tool_app.http.get(format!("{}/mobile/organizations/{org}/projects/{project}/layers",tool_app.core)).bearer_auth(tool_token).query(&[("limit",params["limit"].as_u64().unwrap_or(50).min(50).to_string())]);
    if let Some(after)=params["after_id"].as_str(){req=req.query(&[("after_id",after)]);}
    let Ok(response)=req.send().await else{return ToolOutcome::Failed;};
    if response.status()!=StatusCode::OK{return ToolOutcome::Failed;}
    let Ok(bytes)=response.bytes().await else{return ToolOutcome::Failed;};
    if bytes.len()>2*1024*1024{return ToolOutcome::Failed;}
    let Ok(value)=serde_json::from_slice::<Value>(&bytes)else{return ToolOutcome::Failed;};
    let Some(items)=value["items"].as_array()else{return ToolOutcome::Failed;};
    // Explicit consent covers these metadata fields, not feature data or source URLs.
    let rows:Vec<_>=items.iter().map(|r|json!({"id":r["id"],"name":r["name"],"geometry_family":r["source"]["schema"]["geometry_family"],"layer_revision":r["layer_revision"]})).collect();
    ToolOutcome::Completed(json!({"items":rows,"next_after_id":value["next_after_id"]}))
   }).await;
   let output=json!({"stop":report.stop,"answer":report.answer,"model_steps":report.model_steps,"calls":report.calls,"uncertain_call":report.uncertain_call});
   if let Ok(mut jobs)=agent_jobs().lock(){if let Some(job)=jobs.get_mut(&run_id){job.result=Some(output);}}
  });
  Ok(respond(202,json!({"run_id":run_id,"state":"running"})))
 },
 _=>Err(Failure::new(404,"Unknown mobile AI action")),
 }
}
