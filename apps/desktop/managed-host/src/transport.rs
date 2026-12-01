//! Native-only HTTPS. Credentials are supplied by the trusted human auth host,
//! never renderer IPC. Fixed route owners decide every URL and request shape.
use crate::{authority::Authority, Error, HumanTransport, Response, Route, LIMIT, R};
use ovg_managed_mobile::{sync::Commit, Scope};
use std::{
    io::Read,
    time::{Duration, Instant},
};
use ureq::{
    http::{header, HeaderValue},
    Agent,
};
use zeroize::Zeroizing;
pub struct NativeHttps {
    scope: Scope,
    token: Option<Zeroizing<String>>,
    expires: Instant,
    wall_expiry: i64,
    last_wall: i64,
    agent: Agent,
    authority: Authority,
}
pub(crate) fn agent() -> Agent {
    Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .timeout_connect(Some(Duration::from_secs(8)))
        .max_response_header_size(32 * 1024)
        .max_idle_connections(0)
        .max_idle_connections_per_host(0)
        .build()
        .into()
}
/// Only an explicitly built isolated Windows QA package can map its
/// reserved .invalid issuer to loopback. Native TLS still verifies the
/// hostname, validity and certificate chain against the build-pinned CA.
pub(crate) fn deployment_agent() -> R<Agent> {
    if option_env!("OVG_MANAGED_QA_LOOPBACK").is_none() {
        return Ok(agent());
    }
    #[cfg(all(windows, debug_assertions))]
    {
        use base64::{engine::general_purpose::STANDARD, Engine};
        use ovg_desktop_managed_bridge::enrollment::EnrollmentProfile;
        use ureq::{
            config::Config,
            http::Uri,
            tls::{Certificate, RootCerts, TlsConfig},
            unversioned::{
                resolver::{ResolvedSocketAddrs, Resolver},
                transport::{DefaultConnector, NextTimeout},
            },
        };
        #[derive(Debug)]
        struct Loopback {
            host: String,
            port: u16,
        }
        impl Resolver for Loopback {
            fn resolve(
                &self,
                uri: &Uri,
                _: &Config,
                _: NextTimeout,
            ) -> Result<ResolvedSocketAddrs, ureq::Error> {
                if uri.scheme_str() != Some("https")
                    || uri.host() != Some(self.host.as_str())
                    || uri.port_u16().is_some_and(|p| p != 443)
                {
                    return Err(ureq::Error::HostNotFound);
                }
                let mut result = self.empty();
                result.push(std::net::SocketAddr::from(([127, 0, 0, 1], self.port)));
                Ok(result)
            }
        }
        let profile = EnrollmentProfile::configured().map_err(|_| Error::Locked)?;
        let qa = profile.qa_loopback().ok_or(Error::Locked)?;
        let host = url::Url::parse(&profile.origin)
            .map_err(|_| Error::Locked)?
            .host_str()
            .ok_or(Error::Locked)?
            .to_owned();
        if !host.ends_with(".invalid") {
            return Err(Error::Locked);
        }
        let pem = STANDARD
            .decode(&qa.ca_pem_base64)
            .map_err(|_| Error::Locked)?;
        let ca = Certificate::from_pem(&pem).map_err(|_| Error::Locked)?;
        let config = Agent::config_builder()
            .https_only(true)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .timeout_connect(Some(Duration::from_secs(8)))
            .max_response_header_size(32 * 1024)
            .max_idle_connections(0)
            .max_idle_connections_per_host(0)
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&[ca]))
                    .build(),
            )
            .build();
        return Ok(Agent::with_parts(
            config,
            DefaultConnector::default(),
            Loopback {
                host,
                port: qa.port,
            },
        ));
    }
    #[cfg(not(all(windows, debug_assertions)))]
    Err(Error::Locked)
}
fn read_limit(mut reader: impl Read, limit: usize) -> R<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .by_ref()
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Offline)?;
    if bytes.len() > limit {
        return Err(Error::Invalid);
    }
    Ok(bytes)
}
#[cfg(test)]
fn limited_read(reader: impl Read) -> R<Vec<u8>> {
    read_limit(reader, LIMIT)
}
pub(crate) fn authorization(token: &str) -> R<HeaderValue> {
    if !crate::auth::opaque(token, "ovg_ma_") {
        return Err(Error::Invalid);
    }
    let raw = Zeroizing::new(format!("Bearer {token}"));
    let mut value = HeaderValue::from_str(&raw).map_err(|_| Error::Invalid)?;
    value.set_sensitive(true);
    Ok(value)
}
/// Private helper: callers construct only fixed auth or scoped managed routes.
/// No redirects, cookies, proxy, retries, arbitrary headers or error-body echo.
pub(crate) fn json_request(
    agent: &Agent,
    url: url::Url,
    auth: Option<HeaderValue>,
    body: Option<&[u8]>,
    limit: usize,
) -> R<Response> {
    if limit > LIMIT || body.is_some_and(|b| b.len() > LIMIT) {
        return Err(Error::Invalid);
    }
    let response = match body {
        Some(bytes) => {
            let mut request = agent
                .post(url.as_str())
                .header("accept", "application/json")
                .header("accept-encoding", "identity")
                .header("content-type", "application/json")
                .header("connection", "close");
            if let Some(auth) = auth {
                request = request.header(header::AUTHORIZATION, auth);
            }
            request.send(bytes)
        }
        None => {
            let mut request = agent
                .get(url.as_str())
                .header("accept", "application/json")
                .header("accept-encoding", "identity")
                .header("connection", "close");
            if let Some(auth) = auth {
                request = request.header(header::AUTHORIZATION, auth);
            }
            request.call()
        }
    };
    let mut response = response.map_err(|_| Error::Offline)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Ok(Response {
            status,
            final_url: url,
            content_type: String::new(),
            bytes: Vec::new(),
        });
    }
    if response
        .headers()
        .get("content-encoding")
        .is_some_and(|v| v != "identity")
        || response.headers().get("content-length").is_some_and(|v| {
            v.to_str()
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .is_none_or(|n| n > limit)
        })
    {
        return Err(Error::Invalid);
    }
    if !response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(';')
                .next()
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
        })
    {
        return Err(Error::Invalid);
    }
    let bytes = read_limit(response.body_mut().as_reader(), limit)?;
    Ok(Response {
        status,
        final_url: url,
        content_type: "application/json".into(),
        bytes,
    })
}
impl NativeHttps {
    /// Only after native exchange validates issuer/audience and subject/device.
    /// The lifetime is a conservative bound supplied by that host.
    pub fn from_verified_host(
        scope: Scope,
        token: Zeroizing<String>,
        lifetime: Duration,
    ) -> R<Self> {
        Self::with_agent(scope, token, lifetime, agent(), Authority::default())
    }
    pub(crate) fn with_agent(
        scope: Scope,
        token: Zeroizing<String>,
        lifetime: Duration,
        agent: Agent,
        authority: Authority,
    ) -> R<Self> {
        scope.validate()?;
        if !authority.active()
            || !crate::auth::opaque(&token, "ovg_ma_")
            || lifetime.is_zero()
            || lifetime > Duration::from_secs(600)
        {
            return Err(Error::Invalid);
        }
        let w = crate::clock::wall()?;
        Ok(Self {
            scope,
            token: Some(token),
            expires: Instant::now() + lifetime,
            wall_expiry: w
                .checked_add(i64::try_from(lifetime.as_millis()).map_err(|_| Error::Invalid)?)
                .ok_or(Error::Invalid)?,
            last_wall: w,
            agent,
            authority,
        })
    }
    fn check_expiry(&mut self) -> R<()> {
        if !self.active() {
            self.invalidate();
            return Err(Error::Locked);
        }
        let w = match crate::clock::wall() {
            Ok(w) => w,
            Err(_) => {
                self.invalidate();
                return Err(Error::Locked);
            }
        };
        if Instant::now() >= self.expires || w < self.last_wall || w >= self.wall_expiry {
            self.invalidate();
            return Err(Error::Locked);
        }
        self.last_wall = w;
        Ok(())
    }
    fn authorization(&mut self) -> R<HeaderValue> {
        self.check_expiry()?;
        authorization(self.token.as_ref().ok_or(Error::Locked)?)
    }
}
impl HumanTransport for NativeHttps {
    fn scope(&self) -> &Scope {
        &self.scope
    }
    fn close(&mut self) {
        self.token.take();
    }
    fn active(&self) -> bool {
        self.authority.active() && self.token.is_some()
    }
    fn invalidate(&mut self) {
        self.authority.invalidate();
        self.close();
    }
    fn request(&mut self, route: &Route, body: Option<&[u8]>) -> R<Response> {
        let url = route.url(&self.scope)?;
        // Inspect exact durable commit bytes without reserializing them.
        match (route, body) {
            (Route::Commit, Some(b)) if b.len() <= crate::COMMIT_LIMIT => {
                let c: Commit = serde_json::from_slice(b).map_err(|_| Error::Invalid)?;
                c.validate()?;
                if c.session_id != self.scope.session
                    || c.allow_deletes
                    || c.operations.len() > 16
                    || c.operations.iter().any(|o| o["op_type"] == "delete")
                {
                    return Err(Error::Invalid);
                }
            }
            (Route::HistoricalReceipt | Route::HistoricalPrepare, Some(b))
                if b.len() <= crate::COMMIT_LIMIT =>
            {
                let c: Commit = serde_json::from_slice(b).map_err(|_| Error::Invalid)?;
                c.validate()?;
                if c.session_id == self.scope.session
                    || !c
                        .operation_id
                        .starts_with(&format!("desktop-{}-", c.session_id))
                    || !ovg_desktop_managed_bridge::historical_operation(&c.operation_id)
                    || c.allow_deletes
                    || c.operations.len() > 16
                    || c.operations.iter().any(|o| o["op_type"] == "delete")
                {
                    return Err(Error::Invalid);
                }
            }
            (Route::Commit | Route::HistoricalReceipt | Route::HistoricalPrepare, _)
            | (_, Some(_)) => return Err(Error::Invalid),
            _ => {}
        }
        let auth = self.authorization()?;
        let response = json_request(&self.agent, url, Some(auth), body, LIMIT)?;
        if matches!(response.status, 300..=399 | 401 | 403 | 410) {
            self.invalidate();
        } else {
            self.check_expiry()?;
        }
        Ok(response)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use uuid::Uuid;
    fn scope() -> Scope {
        Scope {
            origin: "https://gis.example.invalid".into(),
            issuer: "fixture".into(),
            subject: Uuid::new_v4(),
            organization: Uuid::new_v4(),
            project: Uuid::new_v4(),
            device: Uuid::new_v4(),
            session: Uuid::new_v4(),
        }
    }
    fn token() -> Zeroizing<String> {
        Zeroizing::new(format!("ovg_ma_{}", URL_SAFE_NO_PAD.encode([1u8; 32])))
    }
    #[test]
    fn transport_policy() {
        let a = agent();
        let c = a.config();
        assert!(c.https_only());
        assert!(c.proxy().is_none());
        assert_eq!(c.max_redirects(), 0);
        assert_eq!(c.max_idle_connections(), 0);
        assert!(!c.http_status_as_error());
    }
    #[test]
    fn token_namespace_expiry_and_close() {
        let s = scope();
        assert!(NativeHttps::from_verified_host(
            s.clone(),
            Zeroizing::new("ovg_mr_fixture".into()),
            Duration::from_secs(60)
        )
        .is_err());
        assert!(
            NativeHttps::from_verified_host(s.clone(), token(), Duration::from_secs(601)).is_err()
        );
        let mut h = NativeHttps::from_verified_host(s, token(), Duration::from_secs(60)).unwrap();
        assert!(h.authorization().unwrap().is_sensitive());
        h.expires = Instant::now();
        assert!(matches!(h.authorization(), Err(Error::Locked)));
        assert!(h.token.is_none());
    }
    #[test]
    fn read_bound_and_preflight_without_network() {
        assert_eq!(limited_read(&b"abc"[..]).unwrap(), b"abc");
        assert_eq!(
            limited_read(std::io::repeat(0).take((LIMIT + 1) as u64)),
            Err(Error::Invalid)
        );
        let mut h =
            NativeHttps::from_verified_host(scope(), token(), Duration::from_secs(60)).unwrap();
        assert!(matches!(
            h.request(&Route::Commit, Some(b"{}")),
            Err(Error::Invalid)
        ));
        assert!(matches!(
            h.request(&Route::Session, Some(b"{}")),
            Err(Error::Invalid)
        ));
        h.close();
        assert!(matches!(
            h.request(&Route::Session, None),
            Err(Error::Locked)
        ));
    }
}

// Linux qualification uses a fresh local test CA/server certificate only. No
// test trust root or listener is reachable from the production constructor.
#[cfg(all(test, target_os = "linux"))]
mod tls_tests {
    use super::*;
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    use std::{
        io::{BufRead, BufReader},
        path::Path,
        process::{Command, Stdio},
    };
    use ureq::tls::{Certificate, RootCerts, TlsConfig};
    use uuid::Uuid;
    struct Child(std::process::Child);
    impl Drop for Child {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn openssl(dir: &Path, args: &[&str]) {
        assert!(Command::new("openssl")
            .current_dir(dir)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success());
    }
    #[test]
    fn real_tls_loopback_certificate_redirect_and_bounded_body() {
        let d = tempfile::tempdir().unwrap();
        openssl(
            d.path(),
            &[
                "req",
                "-x509",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                "ca.key",
                "-out",
                "ca.pem",
                "-days",
                "1",
                "-subj",
                "/CN=OVG fixture CA",
                "-addext",
                "basicConstraints=critical,CA:TRUE",
                "-addext",
                "keyUsage=critical,keyCertSign,cRLSign",
            ],
        );
        openssl(
            d.path(),
            &[
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-keyout",
                "leaf.key",
                "-out",
                "leaf.csr",
                "-subj",
                "/CN=localhost",
            ],
        );
        std::fs::write(d.path().join("ext"),"basicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost\n").unwrap();
        openssl(
            d.path(),
            &[
                "x509",
                "-req",
                "-in",
                "leaf.csr",
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-out",
                "leaf.pem",
                "-days",
                "1",
                "-extfile",
                "ext",
            ],
        );
        let py = r#"
import http.server,ssl
class Handler(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args): pass
 def do_POST(self):
  b=self.rfile.read(int(self.headers.get('Content-Length','0')))
  with open('posted','ab') as f: f.write(b+b'\n')
  self.send_response(503);self.end_headers()
 def do_GET(self):
  if not self.headers.get('Authorization','').startswith('Bearer ovg_ma_'):
   self.send_response(403);self.end_headers();return
  if self.path.endswith('/commits/redirect'):
   self.send_response(302);self.send_header('Location','https://localhost:%d/forbidden'%self.server.server_port);self.end_headers();return
  if self.path.endswith('/commits/large'):
   self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(16777217));self.end_headers();return
  if self.path=='/forbidden':
   open('redirect-followed','w').close()
  self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length','2');self.end_headers();self.wfile.write(b'{}')
srv=http.server.HTTPServer(('127.0.0.1',0),Handler)
ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER);ctx.load_cert_chain('leaf.pem','leaf.key')
srv.socket=ctx.wrap_socket(srv.socket,server_side=True)
print(srv.server_port,flush=True)
srv.serve_forever()
"#;
        let mut child = Child(
            Command::new("python3")
                .arg("-u")
                .arg("-c")
                .arg(py)
                .current_dir(d.path())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut line = String::new();
        BufReader::new(child.0.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port: u16 = line.trim().parse().unwrap();
        let scope = Scope {
            origin: format!("https://localhost:{port}"),
            issuer: "fixture".into(),
            subject: Uuid::new_v4(),
            organization: Uuid::new_v4(),
            project: Uuid::new_v4(),
            device: Uuid::new_v4(),
            session: Uuid::new_v4(),
        };
        let token = || Zeroizing::new(format!("ovg_ma_{}", URL_SAFE_NO_PAD.encode([3u8; 32])));
        let mut untrusted =
            NativeHttps::from_verified_host(scope.clone(), token(), Duration::from_secs(60))
                .unwrap();
        assert!(matches!(
            untrusted.request(&Route::Session, None),
            Err(Error::Offline)
        ));
        let mut h =
            NativeHttps::from_verified_host(scope, token(), Duration::from_secs(60)).unwrap();
        let ca = Certificate::from_pem(&std::fs::read(d.path().join("ca.pem")).unwrap()).unwrap();
        h.agent = Agent::config_builder()
            .https_only(true)
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(5)))
            .max_idle_connections(0)
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::new_with_certs(&[ca]))
                    .build(),
            )
            .build()
            .into();
        assert_eq!(h.request(&Route::Session, None).unwrap().bytes, b"{}");
        let body=serde_json::to_vec(&serde_json::json!({"session_id":h.scope.session,"source_id":Uuid::new_v4(),"base_content_revision":"a".repeat(64),"base_schema_revision":"b".repeat(64),"operation_id":"tls-fixture","allow_deletes":false,"operations":[{"op_type":"update","feature_id":"f1","properties":{"n":1}}]})).unwrap();
        assert_eq!(h.request(&Route::Commit, Some(&body)).unwrap().status, 503);
        let mut exact = body;
        exact.push(b'\n');
        assert_eq!(std::fs::read(d.path().join("posted")).unwrap(), exact);

        assert!(matches!(
            h.request(&Route::Receipt("large".into()), None),
            Err(Error::Invalid)
        ));
        assert_eq!(
            h.request(&Route::Receipt("redirect".into()), None)
                .unwrap()
                .status,
            302
        );
        assert!(h.token.is_none());
        assert!(!d.path().join("redirect-followed").exists());
    }
}
