//! Real S3-compatible QA for the ADR-010 adapter (SPEC 103 FR-007).
//!
//! Runs only against the job-local, disposable SeaweedFS that the rehearsal workflow starts on
//! loopback with synthetic keys; never against a managed provider. Ignored by default:
//! `cargo test -p openvietgis-api-rust --lib s3_qa -- --ignored --test-threads=1`.

use base64::Engine;
use ovg_storage::transfers::TransferError;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::cloud::object_client;
use super::object_s3::{
    CommittedObjectReader, DeclaredPart, ObjectHead, Operation, S3Target, TenantKey,
    MAX_RANGE_BYTES,
};

const PART: usize = 5 * 1024 * 1024;

/// The production builder (`OPENVIETGIS_OBJECT_STORE_*`), refused unless it points at the
/// loopback fixture, so a shell holding real provider settings is never used.
fn target() -> S3Target {
    let endpoint = std::env::var("OPENVIETGIS_OBJECT_STORE_ENDPOINT").unwrap_or_default();
    let url = url::Url::parse(&endpoint).expect("OPENVIETGIS_OBJECT_STORE_ENDPOINT must be set");
    assert!(
        url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && url.port().is_some(),
        "S3 QA runs only against the loopback fixture"
    );
    assert_eq!(
        std::env::var("OVG_S3_QA").as_deref(),
        Ok("disposable"),
        "S3 QA writes and deletes objects; set OVG_S3_QA=disposable only for the job-local fixture"
    );
    S3Target::from_env()
        .expect("object storage configured")
        .expect("valid object storage target")
}

fn checksum(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(data))
}

fn code(error: TransferError) -> &'static str {
    match error {
        TransferError::Coded { code, .. } => code,
        other => panic!("expected a coded transfer error, got {other:?}"),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after 1970")
        .as_secs() as i64
}

/// Upload `body` with a URL presigned for `signed` (its length and SHA-256), as a browser does.
async fn put_part(
    target: &S3Target,
    key: &TenantKey,
    upload_id: &str,
    number: u32,
    signed: &[u8],
    body: Vec<u8>,
) -> u16 {
    let presigned = target
        .presign(
            &Operation::UploadPart {
                upload_id,
                part_number: number,
                content_length: signed.len() as u64,
                checksum_sha256: &checksum(signed),
            },
            key,
            now(),
            300,
        )
        .expect("presign part");
    let mut request = reqwest::Client::new().put(&presigned.url).body(body);
    for (name, value) in &presigned.headers {
        // reqwest derives content-length from the body; sending it twice is invalid.
        if *name != "content-length" {
            request = request.header(*name, value.as_str());
        }
    }
    request
        .send()
        .await
        .expect("fixture reachable")
        .status()
        .as_u16()
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| ((i % 251) as u8) ^ seed).collect()
}

#[tokio::test]
#[ignore = "needs the job-local SeaweedFS fixture (rauthy-migration-trial.yml)"]
async fn s3_qa_multipart_commit_and_pinned_ranges() {
    let target = target();
    let client = object_client().expect("client");
    let (org, project, artifact) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    let key = TenantKey::new(org, project, artifact, 1, "ortho.tif").expect("key");
    let first = pattern(PART, 0);
    let second = pattern(300_000, 0x5a);
    let total = (first.len() + second.len()) as u64;
    let mut whole = first.clone();
    whole.extend_from_slice(&second);

    let upload_id = client
        .create_multipart(&key)
        .await
        .expect("create multipart");
    assert_eq!(
        put_part(&target, &key, &upload_id, 1, &first, first.clone()).await,
        200
    );
    assert_eq!(
        put_part(&target, &key, &upload_id, 2, &second, second.clone()).await,
        200
    );
    let declared = vec![
        DeclaredPart {
            number: 1,
            size: first.len() as u64,
            checksum_sha256: checksum(&first),
        },
        DeclaredPart {
            number: 2,
            size: second.len() as u64,
            checksum_sha256: checksum(&second),
        },
    ];
    // A plan other than what the provider holds is refused: another size before anything
    // mutates, another SHA-256 at the latest by the completion, which then stores nothing.
    let mut wrong = declared.clone();
    wrong[1].size += 1;
    assert_eq!(
        code(
            client
                .verify_parts(&key, &upload_id, &wrong)
                .await
                .unwrap_err()
        ),
        "UPLOAD_INTEGRITY_FAILED"
    );
    let uploaded = client
        .verify_parts(&key, &upload_id, &declared)
        .await
        .expect("provider parts match the plan");
    let mut wrong = declared.clone();
    wrong[1].checksum_sha256 = checksum(b"other bytes");
    assert!(client
        .complete_verified(&key, &upload_id, &uploaded, &wrong)
        .await
        .is_err());
    assert_eq!(client.head(&key).await.expect("head"), None);
    let head = client
        .complete_verified(&key, &upload_id, &uploaded, &declared)
        .await
        .expect("completion proven by part checksums or the composite SHA-256");
    assert_eq!(head.size, total);
    let etag = head.etag.clone().expect("completed object has an ETag");
    assert_eq!(client.head(&key).await.expect("head"), Some(head));

    // Version-pinned reads: exact bytes, across the part boundary, capped at 1 MiB.
    let reader = CommittedObjectReader::open(object_client().unwrap(), key.clone(), total, &etag)
        .await
        .expect("open at the verified version");
    assert_eq!(reader.size(), total);
    let offset = PART - 1000;
    assert_eq!(
        reader.read(offset as u64, 4096).await.expect("range"),
        whole[offset..offset + 4096]
    );
    assert_eq!(
        reader.read(0, MAX_RANGE_BYTES).await.expect("1 MiB range"),
        whole[..MAX_RANGE_BYTES as usize]
    );
    assert_eq!(
        reader.read(total - 10, 10).await.expect("tail"),
        whole[whole.len() - 10..]
    );
    for (offset, length) in [(total - 10, 11), (0, MAX_RANGE_BYTES + 1), (0, 0)] {
        assert_eq!(
            code(reader.read(offset, length).await.unwrap_err()),
            "INVALID_RANGE"
        );
    }

    // Another version is refused by the provider's If-Match (412) ...
    let stale = ObjectHead {
        size: total,
        etag: Some("\"0123456789abcdef0123456789abcdef\"".to_owned()),
    };
    assert_eq!(
        code(client.read_range(&key, &stale, 0, 16).await.unwrap_err()),
        "CLOUD_OBJECT_CHANGED"
    );
    // ... and by the reader before any range is read.
    for (bytes, pinned) in [(total, "\"other\""), (total + 1, etag.as_str())] {
        let refused =
            CommittedObjectReader::open(object_client().unwrap(), key.clone(), bytes, pinned)
                .await
                .err()
                .expect("a different size or ETag is refused");
        assert_eq!(code(refused), "CLOUD_OBJECT_CHANGED");
    }

    // Another tenant's scope cannot name or reach the object.
    let other_org = Uuid::new_v4();
    assert!(TenantKey::stored(other_org, project, key.as_str()).is_err());
    assert!(TenantKey::stored(org, Uuid::new_v4(), key.as_str()).is_err());
    let foreign = TenantKey::new(other_org, project, artifact, 1, "ortho.tif").expect("key");
    let refused = CommittedObjectReader::open(object_client().unwrap(), foreign, total, &etag)
        .await
        .err()
        .expect("no object exists under another tenant's key");
    assert_eq!(code(refused), "CLOUD_OBJECT_MISSING");

    // The bucket is private: an unsigned read is denied, a presigned one reads one range.
    let endpoint = std::env::var("OPENVIETGIS_OBJECT_STORE_ENDPOINT").unwrap();
    let bucket = std::env::var("OPENVIETGIS_OBJECT_STORE_BUCKET").unwrap();
    let anonymous = reqwest::get(format!(
        "{}/{bucket}/{}",
        endpoint.trim_end_matches('/'),
        key.as_str()
    ))
    .await
    .expect("fixture reachable")
    .status()
    .as_u16();
    assert!(
        matches!(anonymous, 401 | 403),
        "anonymous read answered {anonymous}"
    );
    let get = target
        .presign(&Operation::Get, &key, now(), 60)
        .expect("presign get");
    let ranged = reqwest::Client::new()
        .get(&get.url)
        .header("range", "bytes=10-19")
        .send()
        .await
        .expect("fixture reachable");
    assert_eq!(ranged.status().as_u16(), 206);
    assert_eq!(ranged.bytes().await.unwrap()[..], whole[10..20]);
    let tampered = get.url.replacen("X-Amz-Signature=", "X-Amz-Signature=0", 1);
    let denied = reqwest::get(tampered)
        .await
        .expect("fixture reachable")
        .status();
    assert!(
        matches!(denied.as_u16(), 400 | 403),
        "tampered signature answered {denied}"
    );
}

#[tokio::test]
#[ignore = "needs the job-local SeaweedFS fixture (rauthy-migration-trial.yml)"]
async fn s3_qa_rejects_mismatched_parts_and_aborts_cleanly() {
    let target = target();
    let client = object_client().expect("client");
    let key =
        TenantKey::new(Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), 1, "dsm.tif").expect("key");
    let signed = pattern(64 * 1024, 0x11);
    let upload_id = client
        .create_multipart(&key)
        .await
        .expect("create multipart");

    // Same length, different bytes: the provider must refuse the signed SHA-256.
    let mut tampered = signed.clone();
    tampered[100] ^= 0xff;
    let status = put_part(&target, &key, &upload_id, 1, &signed, tampered).await;
    assert!(
        (400..500).contains(&status),
        "provider accepted a part whose bytes differ from its signed SHA-256 ({status})"
    );
    // A body of another length does not match the signed content-length.
    let status = put_part(&target, &key, &upload_id, 1, &signed, signed[1..].to_vec()).await;
    assert!((400..500).contains(&status), "short part answered {status}");
    assert!(client
        .list_parts(&key, &upload_id)
        .await
        .expect("list parts")
        .is_empty());

    // The declared part, then abort: the upload and object are gone, and abort is idempotent.
    assert_eq!(
        put_part(&target, &key, &upload_id, 1, &signed, signed.clone()).await,
        200
    );
    let declared = [DeclaredPart {
        number: 1,
        size: signed.len() as u64,
        checksum_sha256: checksum(&signed),
    }];
    client
        .verify_parts(&key, &upload_id, &declared)
        .await
        .expect("declared part verifies");
    assert_eq!(
        code(
            client
                .verify_abort_cleanup(&key, &upload_id)
                .await
                .unwrap_err()
        ),
        "CLOUD_UPLOAD_CLEANUP_PENDING"
    );
    client
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort");
    client
        .verify_abort_cleanup(&key, &upload_id)
        .await
        .expect("abort confirmed by NoSuchUpload and no object");
    client
        .abort_multipart(&key, &upload_id)
        .await
        .expect("abort is idempotent");
    assert_eq!(
        code(
            client
                .verify_parts(&key, &upload_id, &declared)
                .await
                .unwrap_err()
        ),
        "UPLOAD_NOT_FOUND"
    );
    assert_eq!(client.head(&key).await.expect("head"), None);
}

#[tokio::test]
#[ignore = "needs the job-local SeaweedFS fixture (rauthy-migration-trial.yml)"]
async fn s3_qa_derived_artifact_is_stored_verified_and_deleted() {
    let _ = target();
    let client = object_client().expect("client");
    let key = TenantKey::new(
        Uuid::new_v4(),
        Uuid::new_v4(),
        Uuid::new_v4(),
        1,
        "tiles.pmtiles",
    )
    .expect("key");
    // Two server-side parts: 8 MiB and the rest.
    let body = pattern(9 * 1024 * 1024 + 123, 0x33);
    let path = std::env::temp_dir().join(format!("ovg-s3-qa-{}.pmtiles", Uuid::new_v4()));
    std::fs::write(&path, &body).expect("write");
    let stored = client.put_file(&key, &path).await;
    let _ = std::fs::remove_file(&path);
    let head = stored.expect("stored and proven");
    assert_eq!(head.size, body.len() as u64);
    let etag = head.etag.clone().expect("etag");
    let reader =
        CommittedObjectReader::open(object_client().unwrap(), key.clone(), head.size, &etag)
            .await
            .expect("open at the stored version");
    let offset = 8 * 1024 * 1024 - 7;
    assert_eq!(
        reader.read(offset as u64, 100).await.expect("range"),
        body[offset..offset + 100]
    );
    client.delete_object(&key).await.expect("delete");
    assert_eq!(client.head(&key).await.expect("head"), None);
    client
        .delete_object(&key)
        .await
        .expect("deleting an absent object succeeds");
}
