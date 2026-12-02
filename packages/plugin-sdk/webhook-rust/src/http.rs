//! Blocking facade over `reqwest` for the two request shapes the workers use.
//!
//! Policy carried over from the Python workers: HTTPS only, no redirects, no environment
//! proxy, 10 second timeout, bounded response bodies. Trust roots are the bundled Mozilla
//! set (`rustls-tls`) rather than the operating-system store the Python `ssl` module used;
//! webhook receivers are public-DNS HTTPS endpoints, so a private or enterprise CA is not
//! supported (record in the operator notes before switching a deployment).

use crate::fault::{value, Fault, R};
use ovg_pyjson::{parse, J};
use reqwest::{redirect::Policy, Client};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;
use tokio::runtime::{Builder, Runtime};

const TIMEOUT: Duration = Duration::from_secs(10);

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
