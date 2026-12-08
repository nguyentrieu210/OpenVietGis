//! Provider-neutral S3-compatible object storage adapter (ADR-010).
//!
//! Issues short-lived AWS SigV4 query-presigned URLs for one tenant-scoped object key, so
//! clients upload multipart parts and read COG/PMTiles byte ranges directly from a private
//! bucket (VNData S3, MinIO, Cloudflare R2 or any compatible provider) without ever
//! receiving storage credentials. Only `host` is signed on GET, so a client `Range` header
//! is allowed; part uploads sign `content-length` and `x-amz-checksum-sha256`, so the
//! provider rejects any body other than the declared, quota-reserved bytes.
//!
//! [`S3Client`] performs the server-side multipart lifecycle (create, list, verified
//! complete, abort, head) with bounded timeouts and response sizes and maps provider
//! failures to stable codes without echoing keys, URLs or credentials. Authorization, quota
//! reservation and catalog registration stay with the API routes that call this; the local
//! `Store` remains the default when unconfigured.

// shortcut: not yet called by an HTTP route; remove once the publish routes are wired.
#![allow(dead_code)]

use std::time::Duration;

use hmac::{Hmac, Mac};
use ovg_storage::transfers::TransferError;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::codec::hex;
use super::store::valid_key;

/// Upper bound for any presigned URL lifetime (short-lived, scoped access).
pub(crate) const MAX_PRESIGN_SECONDS: u32 = 900;
// The declared plan and its limits live with the durable upload ledger (one owner).
pub(crate) use ovg_storage::transfers::cloud_uploads::{
    valid_checksum, validate_plan, DeclaredPart, MAX_PART_BYTES, MAX_PART_NUMBER,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// ListParts returns at most 1000 parts (~300 KiB); anything larger is not a valid answer.
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// Deployment configuration for one private bucket. Secrets come only from the environment.
pub(crate) struct S3Target {
    scheme: &'static str,
    host: String,
    region: String,
    bucket: String,
    access_key_id: String,
    secret_access_key: String,
}

/// An object key that can only be built from a server-resolved organization and project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TenantKey(String);

impl TenantKey {
    /// `orgs/{org}/projects/{project}/artifacts/{artifact}/v{version}/{name}`: one immutable
    /// object per artifact version; a new version never reuses an older key.
    pub(crate) fn new(
        organization: Uuid,
        project: Uuid,
        artifact: Uuid,
        version: u32,
        name: &str,
    ) -> Result<Self, TransferError> {
        let key = format!(
            "orgs/{}/projects/{}/artifacts/{}/v{version}/{name}",
            organization.simple(),
            project.simple(),
            artifact.simple()
        );
        if version == 0 || name.is_empty() || name == "." || name.contains('/') || !valid_key(&key)
        {
            return Err(TransferError::validation(
                "INVALID_STORAGE_KEY",
                "Invalid storage key.",
            ));
        }
        Ok(Self(key))
    }

    /// A key read back from the ledger, accepted only inside this organization and project.
    pub(crate) fn stored(
        organization: Uuid,
        project: Uuid,
        key: &str,
    ) -> Result<Self, TransferError> {
        let key = Self(key.to_owned());
        if valid_key(&key.0) && key.belongs_to(organization, project) {
            Ok(key)
        } else {
            Err(TransferError::internal(
                "stored object key is outside its scope",
            ))
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// True only for keys inside this organization and project.
    pub(crate) fn belongs_to(&self, organization: Uuid, project: Uuid) -> bool {
        self.0.starts_with(&format!(
            "orgs/{}/projects/{}/",
            organization.simple(),
            project.simple()
        ))
    }
}

/// A presigned operation on one object.
pub(crate) enum Operation<'a> {
    /// Read the object (clients may send `Range`).
    Get,
    /// Upload one declared part of an existing multipart upload.
    UploadPart {
        upload_id: &'a str,
        part_number: u32,
        content_length: u64,
        /// Base64 SHA-256 of the part, as `x-amz-checksum-sha256`.
        checksum_sha256: &'a str,
    },
}

/// What a client needs to perform a presigned request; never contains credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PresignedRequest {
    pub(crate) method: &'static str,
    pub(crate) url: String,
    /// Signed headers the client must send with exactly these values.
    pub(crate) headers: Vec<(&'static str, String)>,
}

/// One part as the provider reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UploadedPart {
    pub(crate) number: u32,
    pub(crate) etag: String,
    pub(crate) size: u64,
    pub(crate) checksum_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjectHead {
    pub(crate) size: u64,
    pub(crate) etag: Option<String>,
}

fn invalid_config(message: &str) -> TransferError {
    TransferError::internal(format!("object storage configuration: {message}"))
}

fn invalid_part() -> TransferError {
    TransferError::validation("INVALID_UPLOAD_PART", "Invalid multipart upload part.")
}

fn unavailable() -> TransferError {
    TransferError::coded(
        503,
        "OBJECT_STORE_UNAVAILABLE",
        "Object storage is temporarily unavailable.",
    )
}

fn integrity_failed() -> TransferError {
    TransferError::validation(
        "UPLOAD_INTEGRITY_FAILED",
        "Uploaded parts do not match the declared size or checksum.",
    )
}

/// Completed, but the provider proved neither every part checksum nor the composite SHA-256.
fn unproven() -> TransferError {
    TransferError::validation(
        "UPLOAD_INTEGRITY_UNPROVEN",
        "The storage provider did not prove the stored bytes match the declared parts.",
    )
}

fn valid_bucket(bucket: &str) -> bool {
    (3..=63).contains(&bucket.len())
        && bucket
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && !bucket.starts_with(['-', '.'])
        && !bucket.ends_with(['-', '.'])
}

impl S3Target {
    /// Path-style target; `endpoint` must be HTTPS unless it is a loopback test service.
    pub(crate) fn new(
        endpoint: &str,
        region: &str,
        bucket: &str,
        access_key_id: &str,
        secret_access_key: &str,
    ) -> Result<Self, TransferError> {
        let url = url::Url::parse(endpoint).map_err(|_| invalid_config("invalid endpoint"))?;
        let host = url
            .host_str()
            .ok_or_else(|| invalid_config("endpoint has no host"))?;
        let loopback = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
        let scheme = match url.scheme() {
            "https" => "https",
            "http" if loopback => "http",
            _ => return Err(invalid_config("endpoint must use HTTPS")),
        };
        if url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
        {
            return Err(invalid_config("endpoint must be scheme://host[:port]"));
        }
        let valid_region = !region.is_empty()
            && region
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !valid_bucket(bucket) || !valid_region {
            return Err(invalid_config("invalid bucket or region"));
        }
        if access_key_id.is_empty() || secret_access_key.is_empty() {
            return Err(invalid_config("missing credentials"));
        }
        let host = match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        Ok(Self {
            scheme,
            host,
            region: region.to_owned(),
            bucket: bucket.to_owned(),
            access_key_id: access_key_id.to_owned(),
            secret_access_key: secret_access_key.to_owned(),
        })
    }

    /// `None` when object storage is not configured (local `Store` stays in use).
    pub(crate) fn from_env() -> Option<Result<Self, TransferError>> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let endpoint = var("OPENVIETGIS_OBJECT_STORE_ENDPOINT")?;
        Some(Self::new(
            &endpoint,
            &var("OPENVIETGIS_OBJECT_STORE_REGION").unwrap_or_default(),
            &var("OPENVIETGIS_OBJECT_STORE_BUCKET").unwrap_or_default(),
            &var("OPENVIETGIS_OBJECT_STORE_ACCESS_KEY_ID").unwrap_or_default(),
            &var("OPENVIETGIS_OBJECT_STORE_SECRET_ACCESS_KEY").unwrap_or_default(),
        ))
    }

    fn scope(&self) -> Scope<'_> {
        Scope {
            region: &self.region,
            access_key_id: &self.access_key_id,
            secret_access_key: &self.secret_access_key,
        }
    }

    fn path(&self, key: &TenantKey) -> String {
        format!("/{}/{}", self.bucket, encode(key.as_str(), false))
    }

    /// Presigned request for `operation` on `key`, valid for `expires_seconds` from `now_unix`.
    pub(crate) fn presign(
        &self,
        operation: &Operation<'_>,
        key: &TenantKey,
        now_unix: i64,
        expires_seconds: u32,
    ) -> Result<PresignedRequest, TransferError> {
        if expires_seconds == 0 || expires_seconds > MAX_PRESIGN_SECONDS {
            return Err(TransferError::validation(
                "INVALID_PRESIGN_EXPIRY",
                "Presigned URL lifetime is out of range.",
            ));
        }
        let (method, params, headers) = match operation {
            Operation::Get => ("GET", Vec::new(), Vec::new()),
            Operation::UploadPart {
                upload_id,
                part_number,
                content_length,
                checksum_sha256,
            } => {
                if upload_id.is_empty()
                    || !(1..=MAX_PART_NUMBER).contains(part_number)
                    || !(1..=MAX_PART_BYTES).contains(content_length)
                    || !valid_checksum(checksum_sha256)
                {
                    return Err(invalid_part());
                }
                (
                    "PUT",
                    vec![
                        ("partNumber".to_owned(), part_number.to_string()),
                        ("uploadId".to_owned(), (*upload_id).to_owned()),
                    ],
                    vec![
                        ("content-length", content_length.to_string()),
                        ("x-amz-checksum-sha256", (*checksum_sha256).to_owned()),
                    ],
                )
            }
        };
        let path = self.path(key);
        let query = presign_query(
            method,
            &self.host,
            &path,
            params,
            &headers,
            &amz_date(now_unix),
            expires_seconds,
            &self.scope(),
        );
        Ok(PresignedRequest {
            method,
            url: format!("{}://{}{path}?{query}", self.scheme, self.host),
            headers,
        })
    }
}

struct Scope<'a> {
    region: &'a str,
    access_key_id: &'a str,
    secret_access_key: &'a str,
}

/// RFC 3986 unreserved-only encoding; `/` is kept for object paths.
fn encode(value: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'~')
            || (byte == b'/' && !encode_slash)
        {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn canonical_query(params: &[(String, String)]) -> String {
    let mut encoded: Vec<(String, String)> = params
        .iter()
        .map(|(k, v)| (encode(k, true), encode(v, true)))
        .collect();
    encoded.sort();
    encoded
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// Lowercased, trimmed, name-sorted headers and their `;`-joined names.
fn canonical_headers(headers: &[(&str, String)]) -> (Vec<(String, String)>, String) {
    let mut sorted: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    sorted.sort();
    let names = sorted
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    (sorted, names)
}

/// SigV4 signature (hex) over a canonical request; `headers` must include `host`.
fn sigv4(
    method: &str,
    path: &str,
    query: &str,
    headers: &[(&str, String)],
    payload_hash: &str,
    amz_date: &str,
    scope: &Scope<'_>,
) -> String {
    let (headers, names) = canonical_headers(headers);
    let lines: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let canonical = format!("{method}\n{path}\n{query}\n{lines}\n{names}\n{payload_hash}");
    let date = &amz_date[..8];
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{date}/{}/s3/aws4_request\n{}",
        scope.region,
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let mut key = hmac(format!("AWS4{}", scope.secret_access_key).as_bytes(), date);
    for part in [scope.region, "s3", "aws4_request"] {
        key = hmac(&key, part);
    }
    hex(&hmac(&key, &to_sign))
}

/// Presigned SigV4 query string (`UNSIGNED-PAYLOAD`); `host` plus `extra_headers` are signed.
#[allow(clippy::too_many_arguments)]
fn presign_query(
    method: &str,
    host: &str,
    path: &str,
    mut params: Vec<(String, String)>,
    extra_headers: &[(&str, String)],
    amz_date: &str,
    expires_seconds: u32,
    scope: &Scope<'_>,
) -> String {
    let mut headers = vec![("host", host.to_owned())];
    headers.extend(extra_headers.iter().cloned());
    let (_, names) = canonical_headers(&headers);
    let credential = format!(
        "{}/{}/{}/s3/aws4_request",
        scope.access_key_id,
        &amz_date[..8],
        scope.region
    );
    params.extend([
        ("X-Amz-Algorithm".to_owned(), "AWS4-HMAC-SHA256".to_owned()),
        ("X-Amz-Credential".to_owned(), credential),
        ("X-Amz-Date".to_owned(), amz_date.to_owned()),
        ("X-Amz-Expires".to_owned(), expires_seconds.to_string()),
        ("X-Amz-SignedHeaders".to_owned(), names),
    ]);
    let query = canonical_query(&params);
    let signature = sigv4(
        method,
        path,
        &query,
        &headers,
        UNSIGNED_PAYLOAD,
        amz_date,
        scope,
    );
    format!("{query}&X-Amz-Signature={signature}")
}

/// `Authorization` header value for a header-signed request.
fn authorization(
    method: &str,
    path: &str,
    query: &str,
    headers: &[(&str, String)],
    payload_hash: &str,
    amz_date: &str,
    scope: &Scope<'_>,
) -> String {
    let (_, names) = canonical_headers(headers);
    let signature = sigv4(method, path, query, headers, payload_hash, amz_date, scope);
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{}/{}/s3/aws4_request,SignedHeaders={names},Signature={signature}",
        scope.access_key_id,
        &amz_date[..8],
        scope.region
    )
}

/// `YYYYMMDDTHHMMSSZ` for a Unix time (civil-from-days, proleptic Gregorian).
fn amz_date(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(0))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Text of the first element with local name `name` (DTDs are rejected by roxmltree).
fn xml_text(document: &roxmltree::Document<'_>, name: &str) -> Option<String> {
    document
        .descendants()
        .find(|node| node.has_tag_name(name))
        .and_then(|node| node.text())
        .map(str::to_owned)
}

fn parse_xml(body: &[u8]) -> Result<roxmltree::Document<'_>, TransferError> {
    let text = std::str::from_utf8(body).map_err(|_| provider_error())?;
    roxmltree::Document::parse(text).map_err(|_| provider_error())
}

fn provider_error() -> TransferError {
    TransferError::coded(
        502,
        "OBJECT_STORE_ERROR",
        "Object storage returned an unexpected response.",
    )
}

/// Stable, credential-free error for a non-success provider answer.
fn status_error(status: u16, body: &[u8]) -> TransferError {
    let code = parse_xml(body)
        .ok()
        .and_then(|document| xml_text(&document, "Code"));
    match (status, code.as_deref()) {
        (404, Some("NoSuchUpload")) => {
            TransferError::conflict("UPLOAD_NOT_FOUND", "Multipart upload no longer exists.")
        }
        (404, _) => TransferError::coded(404, "OBJECT_NOT_FOUND", "Stored object is missing."),
        (
            400,
            Some(
                "InvalidPart" | "InvalidPartOrder" | "BadDigest" | "InvalidDigest"
                | "EntityTooSmall" | "InvalidRequest",
            ),
        ) => integrity_failed(),
        (401 | 403, _) => TransferError::coded(
            502,
            "OBJECT_STORE_DENIED",
            "Object storage rejected the service credentials.",
        ),
        (429 | 500..=599, _) => unavailable(),
        _ => provider_error(),
    }
}

/// Server-side multipart lifecycle against one private bucket.
pub(crate) struct S3Client {
    target: S3Target,
    http: reqwest::Client,
}

struct Answer {
    status: u16,
    headers: reqwest::header::HeaderMap,
    body: Vec<u8>,
}

impl S3Client {
    pub(crate) fn new(target: S3Target) -> Result<Self, TransferError> {
        Self::with_timeout(target, REQUEST_TIMEOUT)
    }

    fn with_timeout(target: S3Target, timeout: Duration) -> Result<Self, TransferError> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT.min(timeout))
            .timeout(timeout)
            // Signed requests must never be replayed to another host.
            .redirect(reqwest::redirect::Policy::none())
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .build()
            .map_err(|_| invalid_config("HTTP client could not be built"))?;
        Ok(Self { target, http })
    }

    async fn send(
        &self,
        method: reqwest::Method,
        key: &TenantKey,
        params: &[(String, String)],
        extra_headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> Result<Answer, TransferError> {
        let path = self.target.path(key);
        let query = canonical_query(params);
        let amz_date = amz_date(now_unix());
        let payload_hash = hex(&Sha256::digest(&body));
        let mut headers = vec![
            ("host", self.target.host.clone()),
            ("x-amz-content-sha256", payload_hash.clone()),
            ("x-amz-date", amz_date.clone()),
        ];
        headers.extend(extra_headers.iter().cloned());
        let auth = authorization(
            method.as_str(),
            &path,
            &query,
            &headers,
            &payload_hash,
            &amz_date,
            &self.target.scope(),
        );
        let separator = if query.is_empty() { "" } else { "?" };
        let url = format!(
            "{}://{}{path}{separator}{query}",
            self.target.scheme, self.target.host
        );
        let mut request = self
            .http
            .request(method, url)
            .header("authorization", auth)
            .body(body);
        for (name, value) in headers.iter().filter(|(name, _)| *name != "host") {
            request = request.header(*name, value.as_str());
        }
        let mut response = request.send().await.map_err(|_| unavailable())?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
            if chunk.len() > MAX_RESPONSE_BYTES.saturating_sub(body.len()) {
                return Err(provider_error());
            }
            body.extend_from_slice(&chunk);
        }
        Ok(Answer {
            status,
            headers,
            body,
        })
    }

    /// Start a multipart upload whose parts carry SHA-256 checksums; returns the upload ID.
    pub(crate) async fn create_multipart(&self, key: &TenantKey) -> Result<String, TransferError> {
        let answer = self
            .send(
                reqwest::Method::POST,
                key,
                &[("uploads".to_owned(), String::new())],
                &[("x-amz-checksum-algorithm", "SHA256".to_owned())],
                Vec::new(),
            )
            .await?;
        if answer.status != 200 {
            return Err(status_error(answer.status, &answer.body));
        }
        let document = parse_xml(&answer.body)?;
        xml_text(&document, "UploadId")
            .filter(|id| !id.is_empty())
            .ok_or_else(provider_error)
    }

    /// All uploaded parts, following pagination for at most `MAX_PART_NUMBER` parts.
    pub(crate) async fn list_parts(
        &self,
        key: &TenantKey,
        upload_id: &str,
    ) -> Result<Vec<UploadedPart>, TransferError> {
        let mut parts = Vec::new();
        let mut marker: Option<u32> = None;
        for _ in 0..=(MAX_PART_NUMBER / 1_000) {
            let mut params = vec![
                ("uploadId".to_owned(), upload_id.to_owned()),
                ("max-parts".to_owned(), "1000".to_owned()),
            ];
            if let Some(marker) = &marker {
                params.push(("part-number-marker".to_owned(), marker.to_string()));
            }
            let answer = self
                .send(reqwest::Method::GET, key, &params, &[], Vec::new())
                .await?;
            if answer.status != 200 {
                return Err(status_error(answer.status, &answer.body));
            }
            let document = parse_xml(&answer.body)?;
            for node in document.descendants().filter(|n| n.has_tag_name("Part")) {
                if parts.len() >= MAX_PART_NUMBER as usize {
                    return Err(provider_error());
                }
                let child = |name: &str| {
                    node.children()
                        .find(|c| c.has_tag_name(name))
                        .and_then(|c| c.text())
                        .map(str::to_owned)
                };
                parts.push(UploadedPart {
                    number: child("PartNumber")
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(provider_error)?,
                    etag: child("ETag").ok_or_else(provider_error)?,
                    size: child("Size")
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(provider_error)?,
                    checksum_sha256: child("ChecksumSHA256"),
                });
            }
            if xml_text(&document, "IsTruncated").as_deref() != Some("true") {
                return Ok(parts);
            }
            let next: u32 = xml_text(&document, "NextPartNumberMarker")
                .and_then(|value| value.parse().ok())
                .filter(|value| *value > marker.unwrap_or(0) && *value <= MAX_PART_NUMBER)
                .ok_or_else(provider_error)?;
            marker = Some(next);
        }
        Err(provider_error())
    }

    /// Complete only when the provider's parts exactly match the declared plan
    /// (numbers, sizes and SHA-256), then confirm the stored object size.
    pub(crate) async fn complete_multipart(
        &self,
        key: &TenantKey,
        upload_id: &str,
        declared: &[DeclaredPart],
    ) -> Result<ObjectHead, TransferError> {
        let uploaded = self.verify_parts(key, upload_id, declared).await?;
        self.complete_verified(key, upload_id, &uploaded, declared)
            .await
    }

    /// Read-only: the provider's parts, only when numbers and sizes match the declared plan
    /// and every checksum the provider lists is the declared one. Providers that do not list
    /// part checksums (SeaweedFS) are proven at completion instead. Nothing is mutated.
    pub(crate) async fn verify_parts(
        &self,
        key: &TenantKey,
        upload_id: &str,
        declared: &[DeclaredPart],
    ) -> Result<Vec<UploadedPart>, TransferError> {
        validate_plan(declared)?;
        let uploaded = self.list_parts(key, upload_id).await?;
        let matches = uploaded.len() == declared.len()
            && uploaded.iter().zip(declared).all(|(actual, expected)| {
                actual.number == expected.number
                    && actual.size == expected.size
                    && actual
                        .checksum_sha256
                        .as_deref()
                        .is_none_or(|listed| listed == expected.checksum_sha256)
            });
        if !matches {
            return Err(integrity_failed());
        }
        Ok(uploaded)
    }

    /// The one externally mutating completion request for parts from `verify_parts`, sent
    /// with the declared checksums so the provider compares them with the stored parts, then
    /// a HEAD proving size, ETag and integrity: every part checksum listed, or the object's
    /// composite SHA-256 equal to the one the plan implies. `UPLOAD_INTEGRITY_FAILED` or
    /// `UPLOAD_INTEGRITY_UNPROVEN` mean no object or one not proven to hold the plan's bytes;
    /// any other error leaves the outcome unknown.
    pub(crate) async fn complete_verified(
        &self,
        key: &TenantKey,
        upload_id: &str,
        uploaded: &[UploadedPart],
        declared: &[DeclaredPart],
    ) -> Result<ObjectHead, TransferError> {
        let total = validate_plan(declared)?;
        let aligned = uploaded.len() == declared.len()
            && uploaded.iter().zip(declared).all(|(actual, expected)| {
                actual.number == expected.number
                    && actual.size == expected.size
                    && actual
                        .checksum_sha256
                        .as_deref()
                        .is_none_or(|listed| listed == expected.checksum_sha256)
            });
        if !aligned {
            return Err(integrity_failed());
        }
        let listed = uploaded.iter().all(|part| part.checksum_sha256.is_some());
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (part, expected) in uploaded.iter().zip(declared) {
            xml.push_str(&format!(
                "<Part><PartNumber>{}</PartNumber><ETag>{}</ETag><ChecksumSHA256>{}</ChecksumSHA256></Part>",
                part.number,
                xml_escape(&part.etag),
                xml_escape(&expected.checksum_sha256)
            ));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let answer = self
            .send(
                reqwest::Method::POST,
                key,
                &[("uploadId".to_owned(), upload_id.to_owned())],
                &[("content-type", "application/xml".to_owned())],
                xml.into_bytes(),
            )
            .await?;
        if answer.status != 200 {
            return Err(status_error(answer.status, &answer.body));
        }
        // CompleteMultipartUpload can fail with HTTP 200 and an <Error> document.
        let document = parse_xml(&answer.body)?;
        if document.root_element().has_tag_name("Error") {
            return Err(status_error(500, &answer.body));
        }
        if !document
            .root_element()
            .has_tag_name("CompleteMultipartUploadResult")
        {
            return Err(provider_error());
        }
        let completed_etag = xml_text(&document, "ETag")
            .filter(|value| !value.is_empty())
            .ok_or_else(provider_error)?;
        let (head, checksum) = self.head_checked(key).await?.ok_or_else(provider_error)?;
        let proven = listed || checksum.is_some_and(|value| composite_matches(&value, declared));
        if head.size != total || head.etag.as_deref() != Some(completed_etag.as_str()) {
            return Err(integrity_failed());
        }
        if !proven {
            return Err(unproven());
        }
        Ok(head)
    }

    /// Abort and discard uploaded parts; an already-gone upload counts as aborted.
    pub(crate) async fn abort_multipart(
        &self,
        key: &TenantKey,
        upload_id: &str,
    ) -> Result<(), TransferError> {
        let answer = self
            .send(
                reqwest::Method::DELETE,
                key,
                &[("uploadId".to_owned(), upload_id.to_owned())],
                &[],
                Vec::new(),
            )
            .await?;
        match answer.status {
            200 | 204 => Ok(()),
            status => match status_error(status, &answer.body) {
                TransferError::Coded {
                    code: "UPLOAD_NOT_FOUND",
                    ..
                } => Ok(()),
                error => Err(error),
            },
        }
    }

    /// An abort response alone does not prove that the multipart upload is gone.
    /// Keep quota reserved unless S3 confirms NoSuchUpload and the object is absent.
    pub(crate) async fn verify_abort_cleanup(
        &self,
        key: &TenantKey,
        upload_id: &str,
    ) -> Result<(), TransferError> {
        match self.list_parts(key, upload_id).await {
            Err(TransferError::Coded {
                code: "UPLOAD_NOT_FOUND",
                ..
            }) => {}
            Ok(_) => {
                return Err(TransferError::conflict(
                    "CLOUD_UPLOAD_CLEANUP_PENDING",
                    "Multipart cleanup is not yet confirmed; the session stays reserved.",
                ));
            }
            Err(error) => return Err(error),
        }
        if self.head(key).await?.is_some() {
            return Err(TransferError::conflict(
                "CLOUD_UPLOAD_OBJECT_PRESENT",
                "An object exists at the session key; the session stays reserved for review.",
            ));
        }
        Ok(())
    }

    /// Store a server-made derived artifact (ADR-010 DerivedArtifact, e.g. `tiles.pmtiles`)
    /// from a local file in 8 MiB parts, each signed with its SHA-256, through the same
    /// verified completion as client uploads. Memory stays one part. On any failure the
    /// upload is aborted and the key deleted, so a fresh key never keeps unverified bytes.
    pub(crate) async fn put_file(
        &self,
        key: &TenantKey,
        path: &std::path::Path,
    ) -> Result<ObjectHead, TransferError> {
        let upload_id = self.create_multipart(key).await?;
        let stored = self.put_parts(key, &upload_id, path).await;
        if stored.is_err() {
            let _ = self.abort_multipart(key, &upload_id).await;
            let _ = self.delete_object(key).await;
        }
        stored
    }

    async fn put_parts(
        &self,
        key: &TenantKey,
        upload_id: &str,
        path: &std::path::Path,
    ) -> Result<ObjectHead, TransferError> {
        use base64::Engine;
        use tokio::io::AsyncReadExt;
        const PART: u64 = 8 * 1024 * 1024;
        let unreadable = |_| TransferError::internal("derived artifact is unreadable");
        let mut file = tokio::fs::File::open(path).await.map_err(unreadable)?;
        let mut declared = Vec::new();
        loop {
            let mut part = Vec::new();
            (&mut file)
                .take(PART)
                .read_to_end(&mut part)
                .await
                .map_err(unreadable)?;
            if part.is_empty() {
                break;
            }
            let number = u32::try_from(declared.len() + 1).map_err(|_| invalid_part())?;
            let checksum = base64::engine::general_purpose::STANDARD.encode(Sha256::digest(&part));
            declared.push(DeclaredPart {
                number,
                size: part.len() as u64,
                checksum_sha256: checksum.clone(),
            });
            let params = [
                ("partNumber".to_owned(), number.to_string()),
                ("uploadId".to_owned(), upload_id.to_owned()),
            ];
            let checksum = [("x-amz-checksum-sha256", checksum)];
            let answer = self
                .send(reqwest::Method::PUT, key, &params, &checksum, part)
                .await?;
            if answer.status != 200 {
                return Err(status_error(answer.status, &answer.body));
            }
        }
        self.complete_multipart(key, upload_id, &declared).await
    }

    /// Delete one object; an absent object counts as deleted.
    pub(crate) async fn delete_object(&self, key: &TenantKey) -> Result<(), TransferError> {
        let answer = self
            .send(reqwest::Method::DELETE, key, &[], &[], Vec::new())
            .await?;
        match answer.status {
            200 | 204 | 404 => Ok(()),
            status => Err(status_error(status, &answer.body)),
        }
    }

    /// Size and ETag of a stored object, or `None` when it does not exist.
    pub(crate) async fn head(&self, key: &TenantKey) -> Result<Option<ObjectHead>, TransferError> {
        Ok(self.head_checked(key).await?.map(|(head, _)| head))
    }

    /// HEAD that also asks for the stored object's SHA-256 (`x-amz-checksum-mode`).
    async fn head_checked(
        &self,
        key: &TenantKey,
    ) -> Result<Option<(ObjectHead, Option<String>)>, TransferError> {
        let mode = [("x-amz-checksum-mode", "ENABLED".to_owned())];
        let answer = self
            .send(reqwest::Method::HEAD, key, &[], &mode, Vec::new())
            .await?;
        match answer.status {
            200 => {
                let header = |name: &str| {
                    answer
                        .headers
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                };
                let size = header("content-length")
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(provider_error)?;
                let head = ObjectHead {
                    size,
                    etag: header("etag"),
                };
                Ok(Some((head, header("x-amz-checksum-sha256"))))
            }
            404 => Ok(None),
            status => Err(status_error(status, &answer.body)),
        }
    }

    /// One bounded byte range of a committed object, pinned to the size and ETag that were
    /// verified at completion (`If-Match`), for COG header/tile reads without loading the
    /// object. Anything but exactly that range of that object is refused.
    pub(crate) async fn read_range(
        &self,
        key: &TenantKey,
        object: &ObjectHead,
        offset: u64,
        length: u32,
    ) -> Result<Vec<u8>, TransferError> {
        let etag = object
            .etag
            .as_deref()
            .ok_or_else(|| TransferError::internal("committed object has no verified ETag"))?;
        let end = offset
            .checked_add(u64::from(length))
            .filter(|end| (1..=MAX_RANGE_BYTES).contains(&length) && *end <= object.size)
            .ok_or_else(|| {
                TransferError::validation("INVALID_RANGE", "The requested byte range is invalid.")
            })?;
        let last = end - 1;
        let answer = self
            .send(
                reqwest::Method::GET,
                key,
                &[],
                &[
                    ("if-match", etag.to_owned()),
                    ("range", format!("bytes={offset}-{last}")),
                ],
                Vec::new(),
            )
            .await?;
        match answer.status {
            206 => {}
            412 => {
                return Err(TransferError::conflict(
                    "CLOUD_OBJECT_CHANGED",
                    "The stored object no longer matches its verified version.",
                ))
            }
            // 200 means the range was ignored: never accept a whole object.
            status => return Err(status_error(status, &answer.body)),
        }
        let header = |name: &str| answer.headers.get(name).and_then(|v| v.to_str().ok());
        let expected_range = format!("bytes {offset}-{last}/{}", object.size);
        if header("etag") != Some(etag)
            || header("content-range") != Some(expected_range.as_str())
            || answer.body.len() != length as usize
        {
            return Err(provider_error());
        }
        Ok(answer.body)
    }
}

/// True when `value` is the S3 composite SHA-256 of the declared parts: the SHA-256 of their
/// concatenated digests, optionally suffixed `-{part count}`.
fn composite_matches(value: &str, declared: &[DeclaredPart]) -> bool {
    use base64::Engine;
    let engine = base64::engine::general_purpose::STANDARD;
    let mut digests = Sha256::new();
    for part in declared {
        match engine.decode(&part.checksum_sha256) {
            Ok(raw) if raw.len() == 32 => digests.update(raw),
            _ => return false,
        }
    }
    let expected = engine.encode(digests.finalize());
    let suffix = format!("-{}", declared.len());
    value == expected || value.strip_suffix(suffix.as_str()) == Some(expected.as_str())
}

/// Largest single range read; well inside the response cap.
pub(crate) const MAX_RANGE_BYTES: u32 = 1024 * 1024;

/// A committed cloud object opened only when the provider still holds exactly the version
/// recorded at completion (same size and ETag). Every read is a bounded, ETag-pinned range.
pub(crate) struct CommittedObjectReader {
    client: S3Client,
    key: TenantKey,
    head: ObjectHead,
}

impl CommittedObjectReader {
    pub(crate) async fn open(
        client: S3Client,
        key: TenantKey,
        bytes: u64,
        etag: &str,
    ) -> Result<Self, TransferError> {
        let head = client.head(&key).await?.ok_or_else(|| {
            TransferError::conflict(
                "CLOUD_OBJECT_MISSING",
                "The stored object is no longer available.",
            )
        })?;
        if head.size != bytes || head.etag.as_deref() != Some(etag) {
            return Err(TransferError::conflict(
                "CLOUD_OBJECT_CHANGED",
                "The stored object no longer matches its verified version.",
            ));
        }
        Ok(Self { client, key, head })
    }

    pub(crate) fn size(&self) -> u64 {
        self.head.size
    }

    pub(crate) async fn read(&self, offset: u64, length: u32) -> Result<Vec<u8>, TransferError> {
        self.client
            .read_range(&self.key, &self.head, offset, length)
            .await
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    use base64::Engine;
    use ovg_storage::transfers::cloud_uploads::MIN_PART_BYTES;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    // AWS-documented example credentials (public test vector, not a secret).
    const AK: &str = "AKIAIOSFODNN7EXAMPLE";
    const SK: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";

    fn vector_scope() -> Scope<'static> {
        Scope {
            region: "us-east-1",
            access_key_id: AK,
            secret_access_key: SK,
        }
    }

    #[test]
    fn matches_aws_presigned_get_vector() {
        // "Authenticating Requests: Using Query Parameters" example in the S3 API reference.
        let query = presign_query(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            Vec::new(),
            &[],
            "20130524T000000Z",
            86_400,
            &vector_scope(),
        );
        assert!(query.ends_with(
            "X-Amz-Signature=aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404"
        ));
        assert!(query.contains(
            "X-Amz-Credential=AKIAIOSFODNN7EXAMPLE%2F20130524%2Fus-east-1%2Fs3%2Faws4_request"
        ));
    }

    #[test]
    fn matches_aws_header_signed_get_vector() {
        // "Authenticating Requests: Using the Authorization Header", GET Object example.
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let headers = [
            ("host", "examplebucket.s3.amazonaws.com".to_owned()),
            ("range", "bytes=0-9".to_owned()),
            ("x-amz-content-sha256", empty.to_owned()),
            ("x-amz-date", "20130524T000000Z".to_owned()),
        ];
        let value = authorization(
            "GET",
            "/test.txt",
            "",
            &headers,
            empty,
            "20130524T000000Z",
            &vector_scope(),
        );
        assert_eq!(
            value,
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,\
SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,\
Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
        );
    }

    #[test]
    fn amz_date_formats_unix_time() {
        assert_eq!(amz_date(1_369_353_600), "20130524T000000Z");
        assert_eq!(amz_date(951_782_400 + 3_661), "20000229T010101Z");
        assert_eq!(amz_date(1_796_515_199), "20261205T235959Z");
    }

    fn target() -> S3Target {
        S3Target::new("https://s3.example.vn", "hn-1", "ovg-private", AK, SK).unwrap()
    }

    fn checksum(data: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(Sha256::digest(data))
    }

    #[test]
    fn tenant_key_is_scoped_versioned_and_validated() {
        let (org, project, other) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let key = TenantKey::new(org, project, Uuid::new_v4(), 3, "ortho.pmtiles").unwrap();
        assert!(key.belongs_to(org, project));
        assert!(!key.belongs_to(other, project));
        assert!(!key.belongs_to(org, other));
        assert!(key.as_str().contains("/v3/ortho.pmtiles"));
        for bad in ["../x", "a/b", "Upper.tif", "", ".", ".."] {
            assert!(
                TenantKey::new(org, project, Uuid::new_v4(), 1, bad).is_err(),
                "{bad}"
            );
        }
        assert!(TenantKey::new(org, project, Uuid::new_v4(), 0, "x.tif").is_err());
    }

    #[test]
    fn presigned_part_signs_length_and_checksum() {
        let key = TenantKey::new(Uuid::nil(), Uuid::nil(), Uuid::nil(), 1, "ortho.tif").unwrap();
        let sum = checksum(b"part");
        let presign = |part_number, content_length| {
            target()
                .presign(
                    &Operation::UploadPart {
                        upload_id: "abc/+=",
                        part_number,
                        content_length,
                        checksum_sha256: &sum,
                    },
                    &key,
                    1_369_353_600,
                    600,
                )
                .unwrap()
        };
        let request = presign(7, 4);
        assert_eq!(request.method, "PUT");
        let prefix = format!("https://s3.example.vn/ovg-private/{}?", key.as_str());
        assert!(request.url.starts_with(&prefix));
        assert!(request.url.contains("partNumber=7&uploadId=abc%2F%2B%3D"));
        assert!(request.url.contains("X-Amz-Expires=600"));
        assert!(request
            .url
            .contains("X-Amz-SignedHeaders=content-length%3Bhost%3Bx-amz-checksum-sha256"));
        assert_eq!(
            request.headers,
            vec![
                ("content-length", "4".to_owned()),
                ("x-amz-checksum-sha256", sum.clone())
            ]
        );
        assert!(!request.url.contains(SK));
        let signature =
            |r: &PresignedRequest| r.url.rsplit_once("X-Amz-Signature=").unwrap().1.to_owned();
        assert_eq!(signature(&request).len(), 64);
        // Another part number or declared length must not share a signature.
        assert_ne!(signature(&request), signature(&presign(8, 4)));
        assert_ne!(signature(&request), signature(&presign(7, 5)));
        let get = target().presign(&Operation::Get, &key, 0, 60).unwrap();
        assert!(get.url.contains("X-Amz-SignedHeaders=host&"));
        assert!(get.headers.is_empty());
    }

    #[test]
    fn presign_rejects_long_lifetimes_and_bad_parts() {
        let key = TenantKey::new(Uuid::nil(), Uuid::nil(), Uuid::nil(), 1, "a.tif").unwrap();
        let t = target();
        assert!(t
            .presign(&Operation::Get, &key, 0, MAX_PRESIGN_SECONDS + 1)
            .is_err());
        assert!(t.presign(&Operation::Get, &key, 0, 0).is_err());
        let sum = checksum(b"x");
        for (upload_id, part_number, content_length, checksum_sha256) in [
            ("u", 0, 1, sum.as_str()),
            ("u", MAX_PART_NUMBER + 1, 1, sum.as_str()),
            ("", 1, 1, sum.as_str()),
            ("u", 1, 0, sum.as_str()),
            ("u", 1, MAX_PART_BYTES + 1, sum.as_str()),
            ("u", 1, 1, "not-base64!"),
            ("u", 1, 1, "AAAA"),
        ] {
            let op = Operation::UploadPart {
                upload_id,
                part_number,
                content_length,
                checksum_sha256,
            };
            assert!(t.presign(&op, &key, 0, 60).is_err());
        }
    }

    #[test]
    fn plan_validation_totals_bytes_and_enforces_part_limits() {
        let part = |number, size| DeclaredPart {
            number,
            size,
            checksum_sha256: checksum(b"p"),
        };
        assert_eq!(
            validate_plan(&[part(1, MIN_PART_BYTES), part(2, 10)]).unwrap(),
            MIN_PART_BYTES + 10
        );
        assert_eq!(validate_plan(&[part(1, 1)]).unwrap(), 1);
        assert!(validate_plan(&[]).is_err());
        assert!(validate_plan(&[part(1, 10), part(2, 10)]).is_err()); // non-last too small
        assert!(validate_plan(&[part(2, MIN_PART_BYTES), part(1, 10)]).is_err());
        assert!(validate_plan(&[part(1, MIN_PART_BYTES), part(1, 10)]).is_err());
        assert!(validate_plan(&[part(2, 1)]).is_err());
        assert!(validate_plan(&[part(1, MIN_PART_BYTES), part(3, 10)]).is_err());
        assert!(validate_plan(&[part(1, 0)]).is_err());
        let mut bad = part(1, 1);
        bad.checksum_sha256 = "x".into();
        assert!(validate_plan(&[bad]).is_err());
    }

    #[test]
    fn target_requires_https_valid_bucket_and_credentials() {
        assert!(S3Target::new("http://s3.example.vn", "r", "bucket", AK, SK).is_err());
        assert!(S3Target::new("http://127.0.0.1:9000", "r", "bucket", AK, SK).is_ok());
        assert!(S3Target::new("https://s3.example.vn/prefix", "r", "bucket", AK, SK).is_err());
        assert!(S3Target::new("https://s3.example.vn/#fragment", "r", "bucket", AK, SK).is_err());
        assert!(S3Target::new("https://:password@s3.example.vn", "r", "bucket", AK, SK).is_err());
        assert!(S3Target::new("https://s3.example.vn", "r", "Bucket", AK, SK).is_err());
        assert!(S3Target::new("https://s3.example.vn", "r", "bucket", "", SK).is_err());
        assert!(S3Target::new("https://s3.example.vn", "", "bucket", AK, SK).is_err());
    }

    /// A request the loopback fixture received.
    #[derive(Debug, Clone)]
    pub(crate) struct Seen {
        method: String,
        pub(crate) target: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl Seen {
        pub(crate) fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        }
    }

    /// One scripted answer: status, headers and body (`None` = never answer).
    pub(crate) type Scripted = Option<(u16, Vec<(&'static str, String)>, String)>;
    /// [`Scripted`] with a binary body.
    pub(crate) type ScriptedBytes = Option<(u16, Vec<(&'static str, String)>, Vec<u8>)>;

    /// Scripted loopback S3 endpoint: answers each connection with the next response
    /// (`None` = accept and never answer) and records what it received.
    pub(crate) async fn fixture(responses: Vec<Scripted>) -> (S3Client, Arc<Mutex<Vec<Seen>>>) {
        let bytes = responses
            .into_iter()
            .map(|r| r.map(|(s, h, b)| (s, h, b.into_bytes())));
        fixture_bytes(bytes.collect()).await
    }

    /// [`fixture`] with binary bodies.
    pub(crate) async fn fixture_bytes(
        responses: Vec<ScriptedBytes>,
    ) -> (S3Client, Arc<Mutex<Vec<Seen>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            for response in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut raw = Vec::new();
                let mut buffer = [0_u8; 4096];
                let header_end = loop {
                    let read = socket.read(&mut buffer).await.unwrap();
                    raw.extend_from_slice(&buffer[..read]);
                    if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at;
                    }
                };
                let head = String::from_utf8(raw[..header_end].to_vec()).unwrap();
                let mut lines = head.split("\r\n");
                let mut request_line = lines.next().unwrap().split(' ');
                let method = request_line.next().unwrap().to_owned();
                let target = request_line.next().unwrap().to_owned();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
                    .collect();
                let length: usize = headers
                    .iter()
                    .find(|(k, _)| k == "content-length")
                    .map_or(0, |(_, v)| v.parse().unwrap());
                while raw.len() < header_end + 4 + length {
                    let read = socket.read(&mut buffer).await.unwrap();
                    raw.extend_from_slice(&buffer[..read]);
                }
                let body = raw[header_end + 4..header_end + 4 + length].to_vec();
                log.lock().unwrap().push(Seen {
                    method: method.clone(),
                    target,
                    headers,
                    body,
                });
                let Some((status, extra, body)) = response else {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                };
                let mut reply = format!("HTTP/1.1 {status} X\r\nConnection: close\r\n");
                let declared = extra.iter().any(|(k, _)| *k == "content-length");
                for (name, value) in &extra {
                    reply.push_str(&format!("{name}: {value}\r\n"));
                }
                if !declared {
                    reply.push_str(&format!("content-length: {}\r\n", body.len()));
                }
                reply.push_str("\r\n");
                let mut reply = reply.into_bytes();
                if method != "HEAD" {
                    reply.extend_from_slice(&body);
                }
                socket.write_all(&reply).await.unwrap();
                socket.shutdown().await.ok();
            }
        });
        let target = S3Target::new(
            &format!("http://127.0.0.1:{port}"),
            "hn-1",
            "ovg-private",
            AK,
            SK,
        )
        .unwrap();
        let client = S3Client::with_timeout(target, Duration::from_millis(500)).unwrap();
        (client, seen)
    }

    /// The fixture re-derives the signature from what it received over the wire.
    fn assert_signed(client: &S3Client, seen: &Seen) {
        let (path, query) = seen
            .target
            .split_once('?')
            .unwrap_or((seen.target.as_str(), ""));
        let auth = seen.header("authorization").unwrap();
        let names = auth
            .split("SignedHeaders=")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let headers: Vec<(&str, String)> = names
            .split(';')
            .map(|name| (name, seen.header(name).unwrap().to_owned()))
            .collect();
        let payload = seen.header("x-amz-content-sha256").unwrap();
        assert_eq!(payload, hex(&Sha256::digest(&seen.body)));
        let mut params: Vec<(String, String)> = query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap_or((p, ""));
                (k.to_owned(), v.to_owned())
            })
            .collect();
        params.sort();
        let canonical = params
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        let expected = authorization(
            &seen.method,
            path,
            &canonical,
            &headers,
            payload,
            seen.header("x-amz-date").unwrap(),
            &client.target.scope(),
        );
        assert_eq!(auth, expected);
        assert!(!format!("{seen:?}").contains(SK));
    }

    pub(crate) fn key() -> TenantKey {
        TenantKey::new(Uuid::nil(), Uuid::nil(), Uuid::nil(), 1, "ortho.tif").unwrap()
    }

    #[tokio::test]
    async fn create_multipart_requests_sha256_parts_and_parses_upload_id() {
        let xml = "<?xml version=\"1.0\"?><InitiateMultipartUploadResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Bucket>ovg-private</Bucket><UploadId>up-1</UploadId></InitiateMultipartUploadResult>";
        let (client, seen) = fixture(vec![Some((200, vec![], xml.into()))]).await;
        assert_eq!(client.create_multipart(&key()).await.unwrap(), "up-1");
        let seen = seen.lock().unwrap()[0].clone();
        assert_eq!(seen.method, "POST");
        assert_eq!(
            seen.target,
            format!("/ovg-private/{}?uploads=", key().as_str())
        );
        assert_eq!(seen.header("x-amz-checksum-algorithm"), Some("SHA256"));
        assert!(seen
            .header("authorization")
            .unwrap()
            .contains("x-amz-checksum-algorithm"));
        assert_signed(&client, &seen);
    }

    fn list_xml(parts: &[(u32, u64, &str)], truncated: Option<u32>) -> String {
        let mut xml = String::from("<ListPartsResult>");
        for (number, size, sum) in parts {
            xml.push_str(&format!(
                "<Part><PartNumber>{number}</PartNumber><ETag>&quot;e{number}&quot;</ETag><Size>{size}</Size><ChecksumSHA256>{sum}</ChecksumSHA256></Part>"
            ));
        }
        match truncated {
            Some(next) => xml.push_str(&format!(
                "<IsTruncated>true</IsTruncated><NextPartNumberMarker>{next}</NextPartNumberMarker>"
            )),
            None => xml.push_str("<IsTruncated>false</IsTruncated>"),
        }
        xml.push_str("</ListPartsResult>");
        xml
    }

    #[tokio::test]
    async fn complete_verifies_parts_then_object_size() {
        let (a, b) = (checksum(b"a"), checksum(b"b"));
        let declared = vec![
            DeclaredPart {
                number: 1,
                size: MIN_PART_BYTES,
                checksum_sha256: a.clone(),
            },
            DeclaredPart {
                number: 2,
                size: 3,
                checksum_sha256: b.clone(),
            },
        ];
        let total = (MIN_PART_BYTES + 3).to_string();
        let (client, seen) = fixture(vec![
            Some((200, vec![], list_xml(&[(1, MIN_PART_BYTES, &a)], Some(1)))),
            Some((200, vec![], list_xml(&[(2, 3, &b)], None))),
            Some((200, vec![], "<CompleteMultipartUploadResult><ETag>&quot;m-2&quot;</ETag></CompleteMultipartUploadResult>".into())),
            Some((
                200,
                vec![("content-length", total), ("etag", "\"m-2\"".into())],
                String::new(),
            )),
        ])
        .await;
        let head = client
            .complete_multipart(&key(), "up-1", &declared)
            .await
            .unwrap();
        assert_eq!(head.size, MIN_PART_BYTES + 3);
        assert_eq!(head.etag.as_deref(), Some("\"m-2\""));
        let seen = seen.lock().unwrap().clone();
        assert!(seen[1].target.contains("part-number-marker=1"));
        let body = String::from_utf8(seen[2].body.clone()).unwrap();
        assert!(body.contains("<PartNumber>2</PartNumber><ETag>&quot;e2&quot;</ETag>"));
        assert!(body.contains(&format!("<ChecksumSHA256>{b}</ChecksumSHA256>")));
        assert_eq!(seen[3].method, "HEAD");
        for request in &seen {
            assert_signed(&client, request);
        }
    }

    #[tokio::test]
    async fn complete_refuses_mismatched_or_unverifiable_parts() {
        let a = checksum(b"a");
        let declared = vec![DeclaredPart {
            number: 1,
            size: 3,
            checksum_sha256: a.clone(),
        }];
        for listed in [
            list_xml(&[(1, 4, &a)], None),
            list_xml(&[(1, 3, &checksum(b"z"))], None),
            list_xml(&[], None),
        ] {
            let (client, seen) = fixture(vec![Some((200, vec![], listed))]).await;
            let error = client
                .complete_multipart(&key(), "up-1", &declared)
                .await
                .unwrap_err();
            assert!(matches!(
                error,
                TransferError::Coded {
                    code: "UPLOAD_INTEGRITY_FAILED",
                    ..
                }
            ));
            // Nothing was completed: only the ListParts request reached the provider.
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    /// SeaweedFS lists parts without checksums: the object's composite SHA-256 must prove them.
    #[tokio::test]
    async fn unlisted_part_checksums_are_proven_by_the_composite() {
        use base64::Engine;
        let a = checksum(b"a");
        let declared = vec![DeclaredPart {
            number: 1,
            size: 3,
            checksum_sha256: a.clone(),
        }];
        let engine = base64::engine::general_purpose::STANDARD;
        let composite = engine.encode(Sha256::digest(engine.decode(&a).unwrap()));
        let unlisted = "<ListPartsResult><Part><PartNumber>1</PartNumber><ETag>e</ETag><Size>3</Size></Part></ListPartsResult>";
        let done =
            "<CompleteMultipartUploadResult><ETag>m-1</ETag></CompleteMultipartUploadResult>";
        for (reported, ok) in [
            (Some(format!("{composite}-1")), true),
            (Some(composite.clone()), true),
            (Some(format!("{composite}-2")), false),
            (Some(checksum(b"z")), false),
            (None, false),
        ] {
            let mut head = vec![
                ("content-length", "3".to_owned()),
                ("etag", "m-1".to_owned()),
            ];
            head.extend(reported.map(|value| ("x-amz-checksum-sha256", value)));
            let (client, seen) = fixture(vec![
                Some((200, vec![], unlisted.into())),
                Some((200, vec![], done.into())),
                Some((200, head, String::new())),
            ])
            .await;
            let result = client.complete_multipart(&key(), "up-1", &declared).await;
            assert_eq!(result.is_ok(), ok, "{result:?}");
            if !ok {
                assert!(matches!(
                    result.unwrap_err(),
                    TransferError::Coded {
                        code: "UPLOAD_INTEGRITY_UNPROVEN",
                        ..
                    }
                ));
            }
            let seen = seen.lock().unwrap().clone();
            // The declared checksum, not the (absent) listed one, goes to the provider.
            let body = String::from_utf8(seen[1].body.clone()).unwrap();
            assert!(body.contains(&format!("<ChecksumSHA256>{a}</ChecksumSHA256>")));
            assert_eq!(seen[2].header("x-amz-checksum-mode"), Some("ENABLED"));
        }
    }

    #[tokio::test]
    async fn complete_refuses_head_with_different_etag() {
        let sum = checksum(b"a");
        let declared = vec![DeclaredPart {
            number: 1,
            size: 3,
            checksum_sha256: sum.clone(),
        }];
        let (client, _) = fixture(vec![
            Some((200, vec![], list_xml(&[(1, 3, &sum)], None))),
            Some((200, vec![], "<CompleteMultipartUploadResult><ETag>&quot;expected&quot;</ETag></CompleteMultipartUploadResult>".into())),
            Some((200, vec![("content-length", "3".into()), ("etag", "\"other\"".into())], String::new())),
        ]).await;
        let error = client
            .complete_multipart(&key(), "up-1", &declared)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            TransferError::Coded {
                code: "UPLOAD_INTEGRITY_FAILED",
                ..
            }
        ));
    }

    #[tokio::test]
    async fn list_rejects_nonadvancing_marker() {
        let sum = checksum(b"a");
        let (client, seen) = fixture(vec![
            Some((200, vec![], list_xml(&[(1, 3, &sum)], Some(1)))),
            Some((200, vec![], list_xml(&[(1, 3, &sum)], Some(1)))),
        ])
        .await;
        assert!(client.list_parts(&key(), "up-1").await.is_err());
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn complete_detects_error_document_with_http_200() {
        let a = checksum(b"a");
        let declared = vec![DeclaredPart {
            number: 1,
            size: 3,
            checksum_sha256: a.clone(),
        }];
        let (client, _) = fixture(vec![
            Some((200, vec![], list_xml(&[(1, 3, &a)], None))),
            Some((
                200,
                vec![],
                "<Error><Code>InternalError</Code><Message>x</Message></Error>".into(),
            )),
        ])
        .await;
        let error = client
            .complete_multipart(&key(), "up-1", &declared)
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            TransferError::Coded {
                code: "OBJECT_STORE_UNAVAILABLE",
                ..
            }
        ));
    }

    #[tokio::test]
    async fn abort_is_idempotent_and_errors_are_credential_free() {
        let gone = "<Error><Code>NoSuchUpload</Code><Message>gone</Message></Error>";
        let denied = "<Error><Code>SignatureDoesNotMatch</Code><Message>AKIAIOSFODNN7EXAMPLE</Message></Error>";
        let (client, seen) = fixture(vec![
            Some((204, vec![], String::new())),
            Some((404, vec![], gone.into())),
            Some((403, vec![], denied.into())),
        ])
        .await;
        client.abort_multipart(&key(), "up-1").await.unwrap();
        client.abort_multipart(&key(), "up-1").await.unwrap();
        let error = client.abort_multipart(&key(), "up-1").await.unwrap_err();
        let TransferError::Coded {
            status,
            code,
            message,
        } = error
        else {
            panic!("expected a coded error");
        };
        assert_eq!((status, code), (502, "OBJECT_STORE_DENIED"));
        assert!(!message.contains(AK) && !message.contains(SK));
        assert!(!message.contains("orgs/"));
        let seen = seen.lock().unwrap().clone();
        assert!(seen.iter().all(|s| s.method == "DELETE"));
        assert!(seen[0].target.ends_with("?uploadId=up-1"));
    }

    #[tokio::test]
    async fn abort_cleanup_requires_missing_upload_and_object() {
        let gone = "<Error><Code>NoSuchUpload</Code></Error>";
        let (client, seen) = fixture(vec![
            Some((404, vec![], gone.into())),
            Some((404, vec![], String::new())),
        ])
        .await;
        client.verify_abort_cleanup(&key(), "up-1").await.unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].method, "GET");
        assert_eq!(seen[1].method, "HEAD");
    }

    #[tokio::test]
    async fn abort_cleanup_keeps_quota_if_upload_or_object_remains() {
        let gone = "<Error><Code>NoSuchUpload</Code></Error>";
        let (client, _) = fixture(vec![Some((200, vec![], list_xml(&[], None)))]).await;
        assert!(matches!(
            client.verify_abort_cleanup(&key(), "up-1").await,
            Err(TransferError::Coded {
                code: "CLOUD_UPLOAD_CLEANUP_PENDING",
                ..
            })
        ));
        let (client, _) = fixture(vec![
            Some((404, vec![], gone.into())),
            Some((200, vec![("content-length", "1".into())], String::new())),
        ])
        .await;
        assert!(matches!(
            client.verify_abort_cleanup(&key(), "up-1").await,
            Err(TransferError::Coded {
                code: "CLOUD_UPLOAD_OBJECT_PRESENT",
                ..
            })
        ));
    }

    #[tokio::test]
    async fn range_reads_are_bounded_pinned_and_exact() {
        let object = ObjectHead {
            size: 10,
            etag: Some("\"v1\"".into()),
        };
        let exact = |range: &str, body: &str| {
            Some((
                206,
                vec![
                    ("etag", "\"v1\"".to_owned()),
                    ("content-range", range.to_owned()),
                ],
                body.to_owned(),
            ))
        };
        let (client, seen) = fixture(vec![
            exact("bytes 2-5/10", "2345"),
            Some((412, vec![], String::new())),
            Some((
                200,
                vec![("etag", "\"v1\"".to_owned())],
                "0123456789".into(),
            )),
            exact("bytes 2-5/11", "2345"),
            Some((
                206,
                vec![
                    ("etag", "\"v2\"".to_owned()),
                    ("content-range", "bytes 2-5/10".to_owned()),
                ],
                "2345".into(),
            )),
            exact("bytes 2-5/10", "234"),
        ])
        .await;
        assert_eq!(
            client.read_range(&key(), &object, 2, 4).await.unwrap(),
            b"2345"
        );
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen[0].method, "GET");
            assert_eq!(seen[0].header("range"), Some("bytes=2-5"));
            assert_eq!(seen[0].header("if-match"), Some("\"v1\""));
            assert_signed(&client, &seen[0]);
        }
        let code = |error: TransferError| match error {
            TransferError::Coded { code, .. } => code,
            other => panic!("{other:?}"),
        };
        // A changed object, an ignored range, another size, another ETag and a short body.
        assert_eq!(
            code(client.read_range(&key(), &object, 2, 4).await.unwrap_err()),
            "CLOUD_OBJECT_CHANGED"
        );
        for _ in 0..4 {
            assert!(client.read_range(&key(), &object, 2, 4).await.is_err());
        }

        // Invalid ranges are refused before any request.
        let requests = seen.lock().unwrap().len();
        for (offset, length) in [(0, 0), (7, 4), (u64::MAX, 1), (0, MAX_RANGE_BYTES + 1)] {
            assert_eq!(
                code(
                    client
                        .read_range(&key(), &object, offset, length)
                        .await
                        .unwrap_err()
                ),
                "INVALID_RANGE"
            );
        }
        let unverified = ObjectHead {
            size: 10,
            etag: None,
        };
        assert!(client.read_range(&key(), &unverified, 0, 1).await.is_err());
        assert_eq!(seen.lock().unwrap().len(), requests);
    }

    #[tokio::test]
    async fn committed_objects_open_only_at_their_verified_version() {
        let head = |size: &str, etag: &str| {
            Some((
                200,
                vec![
                    ("content-length", size.to_owned()),
                    ("etag", etag.to_owned()),
                ],
                String::new(),
            ))
        };
        let code = |error: TransferError| match error {
            TransferError::Coded { code, .. } => code,
            other => panic!("{other:?}"),
        };
        // Same size and ETag: opened, and reads are pinned to that version.
        let (client, seen) = fixture(vec![
            head("10", "\"v1\""),
            Some((
                206,
                vec![
                    ("etag", "\"v1\"".to_owned()),
                    ("content-range", "bytes 0-3/10".to_owned()),
                ],
                "0123".into(),
            )),
        ])
        .await;
        let reader = CommittedObjectReader::open(client, key(), 10, "\"v1\"")
            .await
            .unwrap();
        assert_eq!(reader.size(), 10);
        assert_eq!(reader.read(0, 4).await.unwrap(), b"0123");
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen[0].method, "HEAD");
            assert_eq!(seen[1].header("if-match"), Some("\"v1\""));
        }
        // Another size, another ETag or a missing object never opens.
        for (answer, expected) in [
            (head("11", "\"v1\""), "CLOUD_OBJECT_CHANGED"),
            (head("10", "\"v2\""), "CLOUD_OBJECT_CHANGED"),
            (Some((404, vec![], String::new())), "CLOUD_OBJECT_MISSING"),
        ] {
            let (client, seen) = fixture(vec![answer]).await;
            let error = CommittedObjectReader::open(client, key(), 10, "\"v1\"")
                .await
                .err()
                .unwrap();
            assert_eq!(code(error), expected);
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn head_reports_missing_and_timeouts_are_bounded() {
        let (client, _) = fixture(vec![Some((404, vec![], String::new())), None]).await;
        assert_eq!(client.head(&key()).await.unwrap(), None);
        let started = std::time::Instant::now();
        let error = client.head(&key()).await.unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(matches!(
            error,
            TransferError::Coded {
                code: "OBJECT_STORE_UNAVAILABLE",
                ..
            }
        ));
    }
}
