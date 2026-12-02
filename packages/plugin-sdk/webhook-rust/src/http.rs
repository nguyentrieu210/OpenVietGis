//! Blocking facade over `reqwest` for the two request shapes the workers use.
//!
//! Policy carried over from the Python workers: HTTPS only, no redirects, no environment
//! proxy, 10 second timeout, bounded response bodies. Trust roots are the bundled Mozilla
//! set (`rustls-tls`) plus, like Python's `ssl.create_default_context()`, any CA bundle named
//! by `SSL_CERT_FILE` or `SSL_CERT_DIR` (and the Debian/Ubuntu system bundle when neither is
//! set), so a receiver behind a private or enterprise CA works once its CA is provided.

use crate::fault::{value, Fault, R};
use ovg_pyjson::{parse, J};
use reqwest::{redirect::Policy, Client};
use rustls::{
    pki_types::{pem::PemObject, CertificateDer},
    RootCertStore,
};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};

const TIMEOUT: Duration = Duration::from_secs(10);
const SYSTEM_BUNDLE: &str = "/etc/ssl/certs/ca-certificates.crt";

/// Splits a PEM bundle into certificates; blocks that do not parse are skipped.
pub fn pem_certificates(pem: &str) -> Vec<reqwest::Certificate> {
    const END: &str = "-----END CERTIFICATE-----";
    pem.split_inclusive(END)
        .filter(|block| block.contains("-----BEGIN CERTIFICATE-----"))
        .filter_map(|block| {
            let certificate = CertificateDer::from_pem_slice(block.trim().as_bytes()).ok()?;
            // Reqwest defers trust-anchor parsing until ClientBuilder::build.
            RootCertStore::empty().add(certificate.clone()).ok()?;
            reqwest::Certificate::from_der(certificate.as_ref()).ok()
        })
        .collect()
}

fn read_certificates(path: &Path) -> Vec<reqwest::Certificate> {
    std::fs::read_to_string(path)
        .map(|text| pem_certificates(&text))
        .unwrap_or_default()
}

/// Extra trust roots from the environment, in the order OpenSSL-based Python would look.
pub fn extra_roots(
    file: Option<&str>,
    dir: Option<&str>,
    system_bundle: &Path,
) -> Vec<reqwest::Certificate> {
    let mut roots = Vec::new();
    if let Some(file) = file.filter(|value| !value.is_empty()) {
        roots.extend(read_certificates(Path::new(file)));
    }
    if let Some(dir) = dir.filter(|value| !value.is_empty()) {
        for directory in dir.split(if cfg!(windows) { ';' } else { ':' }) {
            let Ok(entries) = std::fs::read_dir(directory) else {
                continue;
            };
            let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths.into_iter().filter(|path| path.is_file()) {
                roots.extend(read_certificates(&path));
            }
        }
    }
    if file.is_none_or(str::is_empty) && dir.is_none_or(str::is_empty) {
        roots.extend(read_certificates(system_bundle));
    }
    roots
}

pub struct Http {
    runtime: Runtime,
}

impl Http {
    pub fn new() -> R<Http> {
        let runtime = Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| Fault::Fatal(format!("runtime: {error}")))?;
        Ok(Http { runtime })
    }

    /// A client for `host`, optionally pinned to one already-validated address on port 443.
    pub fn client(&self, pin: Option<(&str, IpAddr)>) -> R<Client> {
        let mut builder = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .https_only(true)
            .timeout(TIMEOUT);
        let file = std::env::var("SSL_CERT_FILE").ok();
        let dir = std::env::var("SSL_CERT_DIR").ok();
        for certificate in extra_roots(file.as_deref(), dir.as_deref(), Path::new(SYSTEM_BUNDLE)) {
            builder = builder.add_root_certificate(certificate);
        }
        if let Some((host, ip)) = pin {
            builder = builder.resolve(host, SocketAddr::new(ip, 443));
        }
        builder
            .build()
            .map_err(|error| Fault::Fatal(format!("http client: {error}")))
    }

    /// `GET url` with a bearer credential and a body capped at `limit` bytes.
    /// Any non-2xx status (a redirect included) is an `OSError`, as with urllib.
    pub fn get_json(&self, client: &Client, url: &str, token: &str, limit: usize) -> R<J> {
        let body = self.runtime.block_on(async {
            let mut response = client
                .get(url)
                .header("Authorization", format!("Bearer {token}"))
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|_| Fault::Os("request failed".to_owned()))?;
            if !response.status().is_success() {
                return Err(Fault::Os("request rejected".to_owned()));
            }
            let mut body: Vec<u8> = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_| Fault::Os("response interrupted".to_owned()))?
            {
                body.extend_from_slice(&chunk);
                if body.len() > limit {
                    return Err(value("response too large"));
                }
            }
            Ok::<Vec<u8>, Fault>(body)
        })?;
        let text = String::from_utf8(body).map_err(|_| value("response is not UTF-8"))?;
        parse(&text).map_err(|_| value("response is not JSON"))
    }

    /// `POST body` and return the HTTP status; the caller decides what is acknowledged.
    pub fn post(
        &self,
        client: &Client,
        url: &str,
        body: &[u8],
        headers: &[(&str, String)],
    ) -> R<u16> {
        self.runtime.block_on(async {
            let mut request = client.post(url).body(body.to_vec());
            for (name, header_value) in headers {
                request = request.header(*name, header_value.as_str());
            }
            let response = request
                .send()
                .await
                .map_err(|_| Fault::Os("delivery failed".to_owned()))?;
            Ok::<u16, Fault>(response.status().as_u16())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pem_bundle_split_skips_garbage_and_missing_files() {
        assert!(pem_certificates("not a certificate").is_empty());
        assert!(pem_certificates(
            "-----BEGIN CERTIFICATE-----
AAAA
-----END CERTIFICATE-----
"
        )
        .is_empty());
        assert!(
            extra_roots(Some("/nonexistent/ca.pem"), None, Path::new("/nonexistent")).is_empty()
        );
    }
}
