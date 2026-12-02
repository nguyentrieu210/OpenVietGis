//! HN019's module-scoped database and artifact evidence.

use crate::numbering_fixture::{approve, expect, setup};
use crate::support::{Env, Who};
use http::StatusCode;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use uuid::Uuid;

const TABLES: [&str; 8] = [
    "rules",
    "routes",
    "buildings",
    "address_numbers",
    "import_batches",
    "surveys",
    "documents",
    "access_log",
];

#[derive(Debug, PartialEq)]
pub struct ModuleState {
    pub counts: BTreeMap<&'static str, i64>,
    pub references: [Vec<String>; 3],
    pub core_versions: Vec<String>,
    pub module_versions: Vec<String>,
}

pub async fn state(db: &PgPool, org: Uuid, project: Uuid) -> ModuleState {
    let mut counts = BTreeMap::new();
    for table in TABLES {
        let statement = format!(
            "SELECT count(*) FROM house_numbering.{table}
             WHERE organization_id = $1 AND project_id = $2"
        );
        let count: i64 = sqlx::query_scalar(&statement)
            .bind(org)
            .bind(project)
            .fetch_one(db)
            .await
            .unwrap_or_else(|err| panic!("counting House Numbering {table}: {err}"));
        counts.insert(table, count);
    }
    let statements = [
        "SELECT original_artifact_id::text FROM house_numbering.import_batches
         WHERE organization_id = $1 AND project_id = $2 AND original_artifact_id IS NOT NULL
         ORDER BY id",
        "SELECT artifact_id::text FROM house_numbering.documents
         WHERE organization_id = $1 AND project_id = $2 AND artifact_id IS NOT NULL ORDER BY id",
        "SELECT photo.artifact FROM house_numbering.surveys AS survey CROSS JOIN LATERAL
         jsonb_array_elements_text(survey.photo_artifact_ids) WITH ORDINALITY AS photo(artifact, position)
         WHERE survey.organization_id = $1 AND survey.project_id = $2
         ORDER BY survey.id, photo.position",
    ];
    let mut references = [Vec::new(), Vec::new(), Vec::new()];
    for (output, statement) in references.iter_mut().zip(statements) {
        *output = sqlx::query_scalar(statement)
            .bind(org)
            .bind(project)
            .fetch_all(db)
            .await
            .expect("read scoped House Numbering artifact references");
    }
    let core_versions =
        sqlx::query_scalar("SELECT version_num FROM public.alembic_version ORDER BY version_num")
            .fetch_all(db)
            .await
            .expect("read Core migration history");
    let module_versions = sqlx::query_scalar(
        "SELECT version_num FROM public.alembic_version_house_numbering ORDER BY version_num",
    )
    .fetch_all(db)
    .await
    .expect("read House Numbering migration history");
    ModuleState {
        counts,
        references,
        core_versions,
        module_versions,
    }
}

pub struct CreatedArtifacts {
    document: Uuid,
    import: Uuid,
    photo: Uuid,
    export: Uuid,
}

impl CreatedArtifacts {
    pub fn ids(&self) -> [Uuid; 4] {
        [self.document, self.import, self.photo, self.export]
    }

    pub fn assert_references(&self, snapshot: &ModuleState) {
        assert_eq!(
            snapshot.references,
            [
                vec![self.import.to_string()],
                vec![self.document.to_string()],
                vec![self.photo.to_string()],
            ]
        );
        assert_eq!(snapshot.counts.len(), TABLES.len());
        for table in TABLES.into_iter().filter(|table| *table != "access_log") {
            assert_eq!(snapshot.counts[table], 1, "unexpected {table} count");
        }
        assert!(snapshot.counts["access_log"] > 0);
        assert_eq!(snapshot.core_versions.len(), 1);
        assert_eq!(snapshot.module_versions.len(), 1);
    }
}

fn artifact_id(value: &Value) -> Uuid {
    value
        .as_str()
        .expect("artifact ID")
        .parse()
        .expect("artifact UUID")
}

pub async fn seed(env: &Env) -> CreatedArtifacts {
    let world = setup(env).await;
    approve(env, &world).await;
    let base = &world.base;
    let document = expect(
        env.post(
            Who::Owner,
            &format!("{base}/documents"),
            json!({
                "building_id": world.building,
                "doc_type": "certificate",
                "output_format": "pdf",
                "template_revision": "recovery-template-v1",
                "template_verified": true,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    let csv = format!(
        "building_id,route_id,raw_number,source_reference\n{},{},2,RECOVERY-CERT\n",
        world.building, world.route
    );
    let import = expect(
        env.multipart(
            Who::Owner,
            &format!("{base}/imports"),
            &[
                ("source_format", "csv"),
                ("origin", "certificate"),
                (
                    "mapping_json",
                    r#"{"building_id":"building_id","route_id":"route_id","raw_number":"raw_number","source_reference":"source_reference"}"#,
                ),
                ("default_source_reference", "recovery.csv"),
                ("default_confidence", "authoritative"),
            ],
            ("recovery.csv", "text/csv", csv.as_bytes()),
        )
        .await,
        StatusCode::CREATED,
    );
    let photo = expect(
        env.multipart(
            Who::Owner,
            &format!("{base}/survey/photos"),
            &[],
            ("field.jpg", "image/jpeg", b"synthetic-photo-bytes"),
        )
        .await,
        StatusCode::CREATED,
    );
    let photo = artifact_id(&photo["id"]);
    expect(
        env.post(
            Who::Owner,
            &format!("{base}/survey/sync"),
            json!({"operations":[{
                "client_uuid": Uuid::new_v4(),
                "building_id": world.building,
                "condition": "house",
                "photo_artifact_ids": [photo],
            }]}),
        )
        .await,
        StatusCode::OK,
    );
    let export = expect(
        env.post(
            Who::Owner,
            &format!("{base}/exports"),
            json!({
                "fields": ["building_id", "house_number", "route_name"],
                "output_format": "csv",
                "include_private": false,
            }),
        )
        .await,
        StatusCode::CREATED,
    );
    CreatedArtifacts {
        document: artifact_id(&document["artifact_id"]),
        import: artifact_id(&import["batch"]["original_artifact_id"]),
        photo,
        export: artifact_id(&export["artifact_id"]),
    }
}

#[derive(Debug, Eq, PartialEq)]
pub struct FileDigest {
    pub sha256: String,
    pub bytes: u64,
}

pub fn digest(path: &Path) -> FileDigest {
    let mut file = File::open(path).expect("open evidence file");
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 32 * 1024];
    let mut bytes = 0;
    loop {
        let count = file.read(&mut buffer).expect("read evidence file");
        if count == 0 {
            break;
        }
        bytes += count as u64;
        hash.update(&buffer[..count]);
    }
    FileDigest {
        sha256: format!("{:x}", hash.finalize()),
        bytes,
    }
}

fn inventory(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, FileDigest>) {
    for entry in fs::read_dir(dir).expect("read artifact directory") {
        let entry = entry.expect("read artifact entry");
        let kind = entry.file_type().expect("read artifact file type");
        let path = entry.path();
        if kind.is_dir() {
            inventory(root, &path, files);
        } else {
            assert!(kind.is_file(), "artifact tree requires regular files");
            let key = path.strip_prefix(root).expect("scoped artifact key");
            files.insert(key.to_path_buf(), digest(&path));
        }
    }
}

pub fn artifact_tree(
    root: &Path,
    org: Uuid,
    project: Uuid,
    artifacts: &CreatedArtifacts,
) -> BTreeMap<PathBuf, FileDigest> {
    let mut files = BTreeMap::new();
    inventory(root, root, &mut files);
    assert_eq!(files.len(), 8, "four metadata and payload pairs");
    let scope = PathBuf::from("extensions")
        .join(org.to_string())
        .join(project.to_string());
    for id in artifacts.ids() {
        let id = id.to_string();
        let mut metadata = files.keys().filter(|key| {
            key.starts_with(&scope)
                && key.extension().and_then(|ext| ext.to_str()) == Some("json")
                && key
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|dir| dir.to_str())
                    == Some(id.as_str())
        });
        let metadata_key = metadata.next().expect("one metadata file for artifact ID");
        assert!(
            metadata.next().is_none(),
            "ambiguous metadata for artifact ID"
        );
        let content: Value =
            serde_json::from_reader(File::open(root.join(metadata_key)).expect("open metadata"))
                .expect("decode artifact metadata");
        assert_eq!(content["id"], id);
        let filename = content["filename"].as_str().expect("artifact payload name");
        assert_eq!(
            Path::new(filename)
                .file_name()
                .and_then(|name| name.to_str()),
            Some(filename)
        );
        let key = metadata_key.with_file_name(filename);
        assert_eq!(
            content["storage_key"],
            key.to_str().expect("artifact key text")
        );
        let hash = &files[&key];
        assert_eq!(content["sha256"], hash.sha256);
        assert_eq!(content["byte_size"].as_u64(), Some(hash.bytes));
    }
    files
}
