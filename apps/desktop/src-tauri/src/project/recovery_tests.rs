//! Recovery and integration tests for the standalone shared store.
use crate::host::Host;
use ovg_local_storage::{LocalStore, Mutation};
use serde_json::json;
use uuid::Uuid;
use std::path::PathBuf;
fn point(x:f64,y:f64)->Vec<u8>{ovg_mobile_engine::edit::draft("point",&[x,y]).unwrap()}

pub(crate) fn qgis_save_features(input: &str, output: &std::path::Path) {
    qgis_process_layer("native:savefeatures", input, output, &[]);
}

fn qgis_process_layer(algorithm: &str, input: &str, output: &std::path::Path, options: &[&str]) {
    let qgis = std::env::var_os("QGIS_PROCESS").unwrap_or_else(|| "qgis_process".into());
    let result = std::process::Command::new(qgis)
        .args(["run", algorithm, "--"])
        .arg(format!("INPUT={input}"))
        .args(options)
        .arg(format!("OUTPUT={}", output.display()))
        .output().unwrap();
    assert!(result.status.success(), "{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
}

#[test]
#[ignore = "requires QGIS Processing with GeoPackage and GeoJSON providers"]
fn qgis_geopackage_edit_reopen_and_export() {
    verify_qgis_geopackage(false);
}

#[test]
#[ignore = "requires QGIS Processing, the built desktop web bundle and Playwright Chromium"]
fn studio_prints_reopened_geopackage_as_a4() {
    verify_qgis_geopackage(true);
}

fn verify_qgis_geopackage(print: bool) {
    let dir = tempfile::tempdir().unwrap();
    let seed = dir.path().join("survey.geojson");
    let gpkg = dir.path().join("survey.gpkg");
    let source = json!({"type":"FeatureCollection","features":[{"type":"Feature",
        "geometry":{"type":"Point","coordinates":[106.0,11.0]},
        "properties":{"name":"Đo đạc","rank":3,"area":2.5}},
        {"type":"Feature","geometry":{"type":"Point","coordinates":[105.0,10.0]},
         "properties":{"name":"Đối chứng","rank":3,"area":2.5}}]});
    std::fs::write(&seed, source.to_string()).unwrap();
    qgis_save_features(seed.to_str().unwrap(), &gpkg);
    {
        let db=rusqlite::Connection::open(&gpkg).unwrap();
        db.execute_batch("ALTER TABLE survey ADD COLUMN accuracy REAL; ALTER TABLE survey ADD COLUMN checked BOOLEAN NOT NULL DEFAULT 0; ALTER TABLE survey ADD COLUMN note TEXT(40)").unwrap();
    }
    let host = Host::new(dir.path().join("projects")).unwrap();
    let project = host.create().unwrap();
    let root = host.open(project.id).unwrap();
    let catalog = host.inspect_gpkg(root.handle, &gpkg).unwrap();
    let grant = Uuid::parse_str(catalog["id"].as_str().unwrap()).unwrap();
    let layer = host.create_layer(root.handle, "Survey".into(), Some((grant, "survey".into(), true))).unwrap();
    let open = host.open_layer(root.handle, layer.id).unwrap();
    let page = host.attributes(open.handle, "0".into(), 10, "Đo đạc".into()).unwrap();
    let row = &page["rows"][0];
    assert_eq!(row["attributes"]["name"], "Đo đạc");
    let id = Uuid::parse_str(row["id"].as_str().unwrap()).unwrap();
    let revised = json!({"type":"Point","coordinates":[106.5,11.25]});
    host.reshape(open.handle, id, "1".into(), revised.clone(),None).unwrap();
    assert!(host.reshape(open.handle, id, "1".into(), source["features"][0]["geometry"].clone(),None).is_err());
    let mut edited_attrs = row["attributes"].clone();
    edited_attrs["rank"] = json!(7);
    host.update_attributes(open.handle, id, "2".into(), edited_attrs.clone()).unwrap();
    host.close(open.handle).unwrap();
    host.close(root.handle).unwrap();
    drop(host);

    let host = Host::new(dir.path().join("projects")).unwrap();
    let root = host.open(project.id).unwrap();
    let reopened = host.open_layer(root.handle, layer.id).unwrap();
    let saved = host.feature(reopened.handle, id).unwrap();
    assert_eq!(saved["geometry"], revised);
    assert_eq!(saved["revision"], "3");
    let snapshot = dir.path().join("edited.gpkg");
    host.snapshot(reopened.handle, &snapshot).unwrap();
    let exchange = dir.path().join("exchange.gpkg");
    host.export_feature_layer(reopened.handle, &exchange).unwrap();
    assert!(host.export_feature_layer(reopened.handle, &exchange).is_err());
    {
        let db=rusqlite::Connection::open(&exchange).unwrap();
        for (name,ty,required) in [("accuracy","REAL",false),("note","TEXT(40)",false),("checked","BOOLEAN",true)] {
            let definition:(String,bool)=db.query_row("SELECT type,\"notnull\" FROM pragma_table_info('features') WHERE name=?1",[name],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
            assert_eq!(definition,(ty.to_owned(),required));
        }
        let history:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name LIKE 'ovg_%')",[],|r|r.get(0)).unwrap();
        assert!(!history);
    }
    if print {
        let fixture = json!({
            "root":root, "opened":reopened, "layer":layer,
            "viewport":host.viewport(reopened.handle,[100.,5.,110.,16.],&[]).unwrap(),
            "attributes":host.attributes(reopened.handle,"0".into(),100,"".into()).unwrap()
        });
        std::fs::write(dir.path().join("print-source.json"), fixture.to_string()).unwrap();
        verify_studio_print(&host, reopened.handle, dir.path());
    }
    host.close(reopened.handle).unwrap();
    let output = dir.path().join("independent.geojson");
    qgis_save_features(&format!("{}|layername=features", snapshot.display()), &output);
    let oracle: serde_json::Value = serde_json::from_slice(&std::fs::read(output).unwrap()).unwrap();
    let rows = oracle["features"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let matched = rows.iter().find(|r| r["properties"]["stable_id"] == id.to_string()).unwrap();
    assert_eq!(matched["geometry"], revised);
    let properties = &matched["properties"];
    assert_eq!(properties["stable_id"], id.to_string());
    assert_eq!(properties["revision"], 3);
    // GeoPackage stores arbitrary source attributes as one JSON column.
    let attrs: serde_json::Value = match &properties["attributes"] {
        serde_json::Value::String(raw) => serde_json::from_str(raw).unwrap(),
        value => value.clone(),
    };
    assert_eq!(attrs, edited_attrs);
    let filtered = dir.path().join("filtered.geojson");
    qgis_process_layer("native:extractbyexpression", exchange.to_str().unwrap(), &filtered,
        &["EXPRESSION=rank = 7 AND area = 2.5"]);
    let result: serde_json::Value = serde_json::from_slice(&std::fs::read(filtered).unwrap()).unwrap();
    let hits = result["features"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["geometry"], revised);
    for (key, value) in edited_attrs.as_object().unwrap() {
        assert_eq!(&hits[0]["properties"][key], value);
    }
}

fn verify_studio_print(host: &Host, active: Uuid, dir: &std::path::Path) {
    #[derive(serde::Deserialize)]
    struct PrintRequest {
        handle: Uuid,
        layers: Vec<(Uuid, String)>,
        jpeg: Vec<u8>,
    }
    let web = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../frontend");
    let result = std::process::Command::new("node").current_dir(web)
        .arg("spec083-studio-print.mjs").arg(dir).output().unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    for (orientation, size) in [("landscape","841.889764 595.275591"),("portrait","595.275591 841.889764")] {
        let bytes = std::fs::read(dir.join(format!("{orientation}.json"))).unwrap();
        let request: PrintRequest = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(request.handle,active);
        let pdf = crate::layout_pdf::encode(&request.jpeg).unwrap();
        assert!(String::from_utf8_lossy(&pdf).contains(&format!("/MediaBox [0 0 {size}]")));
        let file = dir.join(format!("{orientation}.pdf"));
        host.with_layout_layers(active,&request.layers,||crate::layout_pdf::save_new(&file,&pdf)).unwrap();
        assert!(crate::layout_pdf::save_new(&file,b"different").is_err());
        assert_eq!(std::fs::read(&file).unwrap(),pdf);
        if let Some(dest) = std::env::var_os("OVG_STUDIO_PRINT_EVIDENCE") {
            crate::layout_pdf::save_new(&PathBuf::from(dest).join(format!("map-{orientation}.pdf")),&pdf).unwrap();
        }
    }
}

#[test]
fn layout_requires_live_generations_in_one_project() {
    let dir = tempfile::tempdir().unwrap();
    let host = Host::new(dir.path().to_owned()).unwrap();
    let active = host.open(host.create().unwrap().id).unwrap().handle;
    let layer = host.create_layer(active,"Survey".into(),None).unwrap();
    let child = host.open_layer(active,layer.id).unwrap().handle;
    let other = host.open(host.create().unwrap().id).unwrap().handle;
    let pin = |handle| (handle,host.generation(handle).unwrap());
    let pins = [pin(active),pin(child)];
    host.with_layout_layers(active,&pins,||Ok(())).unwrap();
    for invalid in [vec![pin(active),pin(other)],vec![pin(active),pin(active)],vec![pin(child)]] {
        assert!(host.with_layout_layers::<()>(active,&invalid,||panic!("published invalid layer set")).is_err());
    }
    host.edit(child,Uuid::new_v4(),Uuid::new_v4(),"0".into(),Some("point".into()),vec![106.,11.],json!({})).unwrap();
    assert!(host.with_layout_layers::<()>(active,&pins,||panic!("published stale map")).is_err());
    let closed = [pin(active),pin(child)];
    host.close(child).unwrap();
    assert!(host.with_layout_layers::<()>(active,&closed,||panic!("published closed layer")).is_err());
}
#[test]
fn child_commits_then_exits_without_drop(){
 let Some(root)=std::env::var_os("OVG_CRASH_TEST_ROOT")else{return};
 let store=LocalStore::open(&PathBuf::from(root).join("crash.gpkg"),8*1024*1024).unwrap();
 store.apply(&Mutation{operation_id:Uuid::new_v4(),feature_id:Uuid::from_u128(1),expected_revision:0,wkb:Some(point(106.,11.)),attributes:json!({"recovery":true})}).unwrap();
 // Deliberately bypass Rust destructors, including LocalStore/SQLite close.
 std::process::exit(77)
}
#[test]
fn committed_edit_survives_process_exit(){
 let dir=tempfile::tempdir().unwrap();
 let status=std::process::Command::new(std::env::current_exe().unwrap())
   .args(["--exact","recovery_tests::child_commits_then_exits_without_drop","--nocapture"])
   .env("OVG_CRASH_TEST_ROOT",dir.path()).status().unwrap();
 assert_eq!(status.code(),Some(77));
 let store=LocalStore::open(&dir.path().join("crash.gpkg"),8*1024*1024).unwrap();
 let rows=store.query([105.,10.,107.,12.],0,2).unwrap();
 assert_eq!(rows.len(),1);assert_eq!(rows[0].1.attributes["recovery"],true);
}
#[test]
fn corrupt_file_fails_closed(){
 let dir=tempfile::tempdir().unwrap();let path=dir.path().join("bad.gpkg");
 std::fs::write(&path,b"not SQLite").unwrap();
 assert!(LocalStore::open(&path,4*1024*1024).is_err());
 assert_eq!(std::fs::read(path).unwrap(),b"not SQLite");
}
#[test]
fn quota_failure_does_not_commit_partial_feature(){
 let dir=tempfile::tempdir().unwrap();let store=LocalStore::open(&dir.path().join("quota.gpkg"),4*1024*1024).unwrap();
 let mut committed=0;let mut refused=false;
 for _ in 0..128{
   let id=Uuid::new_v4();let m=Mutation{operation_id:Uuid::new_v4(),feature_id:id,expected_revision:0,wkb:Some(point(106.,11.)),attributes:json!({"payload":"x".repeat(120_000)})};
   match store.apply(&m){Ok(_)=>committed+=1,Err(_)=>{assert!(store.feature_json(id).is_err());refused=true;break}}
 }
 assert!(refused);assert!(committed>0);
 let mut after=0;let mut rows=0;
 loop{let page=store.query([105.,10.,107.,12.],after,10).unwrap();if page.is_empty(){break}after=page.last().unwrap().0;rows+=page.len();}
 assert_eq!(rows,committed);
}
#[test]
fn combined_feature_edit_rejects_invalid_and_stale_drafts_without_partial_writes(){
    let dir=tempfile::tempdir().unwrap();
    let host=Host::new(dir.path().into()).unwrap();
    let workspace=host.open(host.create().unwrap().id).unwrap().handle;
    let id=Uuid::new_v4();
    host.edit(workspace,Uuid::new_v4(),id,"0".into(),Some("point".into()),vec![106.,11.],json!({"name":"A"})).unwrap();
    let original=host.feature(workspace,id).unwrap();
    let target=json!({"type":"Point","coordinates":[107.,12.]});
    let attributes=json!({"name":"B"});
    for (revision,geometry,properties) in [
        ("0",target.clone(),attributes.clone()),
        ("1",json!({"type":"Point","coordinates":[107.,12.,1.]}),attributes.clone()),
        ("1",target.clone(),json!([])),
    ]{
        assert!(host.reshape(workspace,id,revision.into(),geometry,Some(properties)).is_err());
        assert_eq!(host.feature(workspace,id).unwrap(),original);
    }
    host.reshape(workspace,id,"1".into(),target.clone(),Some(attributes.clone())).unwrap();
    let saved=host.feature(workspace,id).unwrap();
    assert_eq!(saved["revision"],"2");
    assert_eq!(saved["attributes"],attributes);
    assert_eq!(saved["geometry"],target);
    assert!(host.history(workspace,false).unwrap());
    let undone=host.feature(workspace,id).unwrap();
    assert_eq!(undone["attributes"],original["attributes"]);
    assert_eq!(undone["geometry"],original["geometry"]);
}

#[test]
fn mvt_revision_cache_and_workspace_isolation(){
 let dir=tempfile::tempdir().unwrap();let h=Host::new(dir.path().to_path_buf()).unwrap();let p=h.create().unwrap();let w=h.open(p.id).unwrap();let id=Uuid::new_v4();
 h.edit(w.handle,Uuid::new_v4(),id,"0".into(),Some("point".into()),vec![106.,11.],json!({})).unwrap();
 let tile=h.vector_tile(w.handle,w.handle,1,0,0,0).unwrap();
 assert_eq!(tile,h.vector_tile(w.handle,w.handle,1,0,0,0).unwrap());
 assert!(h.vector_tile(w.handle,Uuid::new_v4(),1,0,0,0).is_err());
 assert!(h.attributes(w.handle,"0".into(),1,"".into()).unwrap()["next"].is_null());
 h.edit(w.handle,Uuid::new_v4(),Uuid::new_v4(),"0".into(),Some("point".into()),vec![104.,10.],json!({})).unwrap();
 let p=h.attributes(w.handle,"0".into(),1,"".into()).unwrap();
 let cursor=p["next"].as_str().unwrap().to_string();
 h.reshape(w.handle,id,"1".into(),json!({"type":"Point","coordinates":[107.,12.]}),None).unwrap();
 assert!(h.vector_tile(w.handle,w.handle,1,0,0,0).is_err());
 assert!(h.attributes(w.handle,cursor,100,"".into()).is_err());
 assert_ne!(tile,h.vector_tile(w.handle,w.handle,3,0,0,0).unwrap());
 h.close(w.handle).unwrap();assert!(h.vector_tile(w.handle,w.handle,3,0,0,0).is_err());
}
#[test]
fn standard_external_gpkg_import_roundtrip(){
 use rusqlite::{Connection,params};
 let dir=tempfile::tempdir().unwrap();let src=dir.path().join("external.gpkg");
 let db=Connection::open(&src).unwrap();
 db.execute_batch("PRAGMA application_id=1196444487; CREATE TABLE gpkg_spatial_ref_sys(srs_id INTEGER,organization TEXT,organization_coordsys_id INTEGER); INSERT INTO gpkg_spatial_ref_sys VALUES(4326,'EPSG',4326),(3857,'EPSG',3857); CREATE TABLE gpkg_contents(table_name TEXT,data_type TEXT); CREATE TABLE gpkg_geometry_columns(table_name TEXT,column_name TEXT,srs_id INTEGER,z INTEGER,m INTEGER); CREATE TABLE survey(fid INTEGER PRIMARY KEY,geom BLOB,name TEXT); INSERT INTO gpkg_contents VALUES('survey','features'); INSERT INTO gpkg_geometry_columns VALUES('survey','geom',4326,0,0);").unwrap();
 let mut blob=vec![b'G',b'P',0,1];blob.extend(4326_i32.to_le_bytes());blob.extend(point(106.,11.));
 db.execute("INSERT INTO survey VALUES(1,?1,'sample')",params![blob]).unwrap();drop(db);
 let target=LocalStore::open(&dir.path().join("target.gpkg"),8*1024*1024).unwrap();
 assert_eq!(crate::gpkg_import::import(&target,&src).unwrap(),1);
 let rows=target.query([105.,10.,107.,12.],0,2).unwrap();assert_eq!(rows.len(),1);assert_eq!(rows[0].1.attributes["name"],"sample");
}

#[test]
fn restore_snapshot_preserves_revision_and_undo_history(){
 let dir=tempfile::tempdir().unwrap();let h=Host::new(dir.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();let id=Uuid::new_v4();
 h.edit(w.handle,Uuid::new_v4(),id,"0".into(),Some("point".into()),vec![106.,11.],json!({"name":"before"})).unwrap();
 h.update_attributes(w.handle,id,"1".into(),json!({"name":"after"})).unwrap();
 let snap=dir.path().join("backup.gpkg");h.snapshot(w.handle,&snap).unwrap();
 let restored=h.restore_snapshot(&snap).unwrap();assert_ne!(restored.id,p.id);
 let r=h.open(restored.id).unwrap();assert_eq!(h.feature(r.handle,id).unwrap()["revision"],"2");
 assert!(h.history(r.handle,false).unwrap());assert_eq!(h.feature(r.handle,id).unwrap()["attributes"]["name"],"before");
 assert_eq!(h.feature(w.handle,id).unwrap()["attributes"]["name"],"after");
 h.close(r.handle).unwrap();h.close(w.handle).unwrap();
}
#[test]
fn rejects_snapshot_with_untrusted_trigger(){
 let dir=tempfile::tempdir().unwrap();let h=Host::new(dir.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();let snap=dir.path().join("backup.gpkg");h.snapshot(w.handle,&snap).unwrap();
 let db=rusqlite::Connection::open(&snap).unwrap();
 db.execute_batch("CREATE TRIGGER unexpected AFTER INSERT ON features BEGIN DELETE FROM features; END;").unwrap();drop(db);
 assert!(h.restore_snapshot(&snap).is_err());assert_eq!(h.list().unwrap().len(),1);
}

#[test]
fn named_layers_persist_and_remain_isolated(){
 let d=tempfile::tempdir().unwrap();let h=Host::new(d.path().to_path_buf()).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();let layer=h.create_layer(w.handle,"Survey".into(),None).unwrap();
 let child=h.open_layer(w.handle,layer.id).unwrap();let id=Uuid::new_v4();
 h.edit(child.handle,Uuid::new_v4(),id,"0".into(),Some("point".into()),vec![106.,11.],json!({"layer":"survey"})).unwrap();
 assert!(h.feature(w.handle,id).is_err());assert_eq!(h.list_layers(w.handle).unwrap().len(),1);
 h.close(w.handle).unwrap();assert!(h.feature(child.handle,id).is_err());
 let w=h.open(p.id).unwrap();assert_eq!(h.list_layers(w.handle).unwrap()[0].name,"Survey");
 let child=h.open_layer(w.handle,layer.id).unwrap();assert_eq!(h.feature(child.handle,id).unwrap()["attributes"]["layer"],"survey");
 h.close(w.handle).unwrap();
}
#[test]
fn multi_table_catalog_imports_only_selected_layer_and_reprojects(){
 use rusqlite::{Connection,params};
 let d=tempfile::tempdir().unwrap();let src=d.path().join("multi.gpkg");
 let db=Connection::open(&src).unwrap();
 db.execute_batch("PRAGMA application_id=1196444487; CREATE TABLE gpkg_spatial_ref_sys(srs_id INTEGER,organization TEXT,organization_coordsys_id INTEGER); INSERT INTO gpkg_spatial_ref_sys VALUES(4326,'EPSG',4326),(3857,'EPSG',3857); CREATE TABLE gpkg_contents(table_name TEXT,data_type TEXT); CREATE TABLE gpkg_geometry_columns(table_name TEXT,column_name TEXT,srs_id INTEGER,z INTEGER,m INTEGER); CREATE TABLE a(fid INTEGER PRIMARY KEY,geom BLOB,name TEXT); CREATE TABLE b(fid INTEGER PRIMARY KEY,geom BLOB,name TEXT); INSERT INTO gpkg_contents VALUES('a','features'),('b','features'); INSERT INTO gpkg_geometry_columns VALUES('a','geom',4326,0,0),('b','geom',3857,0,0);").unwrap();
 let mut blob=vec![b'G',b'P',0,1];blob.extend(3857_i32.to_le_bytes());
 let mut point_wkb=vec![1,1,0,0,0];point_wkb.extend(111319.49079327357_f64.to_le_bytes());point_wkb.extend(0_f64.to_le_bytes());blob.extend(point_wkb);
 db.execute("INSERT INTO b VALUES(1,?1,'mercator')",params![blob]).unwrap();drop(db);
 let h=Host::new(d.path().join("projects")).unwrap();let p=h.create().unwrap();let w=h.open(p.id).unwrap();
 let c=h.inspect_gpkg(w.handle,&src).unwrap();assert_eq!(c["layers"].as_array().unwrap().len(),2);
 let grant=Uuid::parse_str(c["id"].as_str().unwrap()).unwrap();
 let layer=h.create_layer(w.handle,"B".into(),Some((grant,"b".into(),false))).unwrap();
 assert_eq!(layer.source_epsg,Some(3857));
 let child=h.open_layer(w.handle,layer.id).unwrap();
 let v=h.viewport(child.handle,[0.9,-0.1,1.1,0.1],&[]).unwrap();assert_eq!(v.data["features"].as_array().unwrap().len(),1);
 assert!(h.viewport(w.handle,[0.9,-0.1,1.1,0.1],&[]).unwrap().data["features"].as_array().unwrap().is_empty());
 h.close(w.handle).unwrap();
}

#[test]
fn complete_project_bundle_preserves_root_and_layer_journals(){
 let d=tempfile::tempdir().unwrap();let h=Host::new(d.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();
 let l=h.create_layer(w.handle,"survey".into(),None).unwrap();let child=h.open_layer(w.handle,l.id).unwrap();
 let root_id=Uuid::new_v4();let child_id=Uuid::new_v4();
 h.edit(w.handle,Uuid::new_v4(),root_id,"0".into(),Some("point".into()),vec![106.,11.],json!({})).unwrap();
 h.edit(child.handle,Uuid::new_v4(),child_id,"0".into(),Some("point".into()),vec![107.,12.],json!({"a":1})).unwrap();
 h.update_attributes(child.handle,child_id,"1".into(),json!({"a":2})).unwrap();
 let file=d.path().join("project.ovgproject");h.backup_project(w.handle,&file).unwrap();
 assert!(h.backup_project(w.handle,&file).is_err());
 let p2=h.restore_project(&file).unwrap();assert_ne!(p.id,p2.id);
 let w2=h.open(p2.id).unwrap();assert_eq!(h.list_layers(w2.handle).unwrap()[0].id,l.id);
 let c2=h.open_layer(w2.handle,l.id).unwrap();
 assert_eq!(h.feature(c2.handle,child_id).unwrap()["revision"],"2");
 assert!(h.history(c2.handle,false).unwrap());assert_eq!(h.feature(c2.handle,child_id).unwrap()["attributes"]["a"],1);
 assert!(h.feature(w2.handle,root_id).is_ok());
 assert_eq!(h.feature(child.handle,child_id).unwrap()["attributes"]["a"],2);
 h.close(w.handle).unwrap();h.close(w2.handle).unwrap();
}

#[test]
fn direct_read_detects_source_change_without_import(){
 use rusqlite::{Connection,params};
 let d=tempfile::tempdir().unwrap();let path=d.path().join("source.gpkg");
 let db=Connection::open(&path).unwrap();
 db.execute_batch("PRAGMA application_id=1196444487;CREATE TABLE gpkg_spatial_ref_sys(srs_id INTEGER,organization TEXT,organization_coordsys_id INTEGER);INSERT INTO gpkg_spatial_ref_sys VALUES(4326,'EPSG',4326);CREATE TABLE gpkg_contents(table_name TEXT,data_type TEXT);CREATE TABLE gpkg_geometry_columns(table_name TEXT,column_name TEXT,srs_id INTEGER,z INTEGER,m INTEGER);CREATE TABLE a(fid INTEGER PRIMARY KEY,geom BLOB);CREATE VIRTUAL TABLE rtree_a_geom USING rtree(id,minx,maxx,miny,maxy);INSERT INTO gpkg_contents VALUES('a','features');INSERT INTO gpkg_geometry_columns VALUES('a','geom',4326,0,0);").unwrap();
 let mut blob=vec![b'G',b'P',0,1];blob.extend(4326_i32.to_le_bytes());blob.extend(point(106.,11.));
 db.execute("INSERT INTO a VALUES(1,?1)",params![blob]).unwrap();
 db.execute_batch("INSERT INTO rtree_a_geom VALUES(1,106,106,11,11)").unwrap();
 let direct=crate::gpkg_import::Direct::open(&path).unwrap();
 assert_eq!(direct.page("a",[105.,10.,107.,12.],"").unwrap().data["features"].as_array().unwrap().len(),1);
 db.execute("DELETE FROM a",[]).unwrap();assert!(direct.page("a",[105.,10.,107.,12.],"").is_err());
}
#[test]
fn project_state_backup_roundtrip(){
 let d=tempfile::tempdir().unwrap();let h=Host::new(d.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();
 let mut s=h.project_state(w.handle).unwrap();s.view.zoom=13.;s.layers[0].style.color="#123456".into();
 let saved=h.save_project_state(w.handle,s,0).unwrap();
 let file=d.path().join("state.ovgproject");h.backup_project(w.handle,&file).unwrap();
 let p2=h.restore_project(&file).unwrap();let w2=h.open(p2.id).unwrap();
 assert_eq!(h.project_state(w2.handle).unwrap(),saved);h.close(w2.handle).unwrap();h.close(w.handle).unwrap();
}

#[test]
fn unified_export_keeps_original_project_authoritative(){
 let d=tempfile::tempdir().unwrap();let h=Host::new(d.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();let l=h.create_layer(w.handle,"Survey".into(),None).unwrap();let child=h.open_layer(w.handle,l.id).unwrap();
 let a=Uuid::new_v4();let b=Uuid::new_v4();
 h.edit(w.handle,Uuid::new_v4(),a,"0".into(),Some("point".into()),vec![106.,11.],json!({})).unwrap();
 h.edit(child.handle,Uuid::new_v4(),b,"0".into(),Some("point".into()),vec![107.,12.],json!({"name":"old"})).unwrap();
 h.update_attributes(child.handle,b,"1".into(),json!({"name":"new"})).unwrap();
 let file=d.path().join("unified.sqlite");let reports=h.export_unified_candidate(w.handle,&file).unwrap();
 assert_eq!(reports.len(),2);assert_eq!(reports.iter().map(|r|r.live).sum::<u64>(),2);
 let s=ovg_project_store::Store::reopen(&file).unwrap();assert!(s.integrity().unwrap());
 assert_eq!(s.query(l.id,[0.,0.,180.,90.],0,10,1).unwrap().rows[0].revision,2);
 assert!(h.export_unified_candidate(w.handle,&file).is_err());
 assert!(h.history(child.handle,false).unwrap());assert_eq!(h.feature(child.handle,b).unwrap()["attributes"]["name"],"old");
 assert_eq!(s.query(l.id,[0.,0.,180.,90.],0,10,1).unwrap().rows[0].image.attributes["name"],"new");
 h.close(w.handle).unwrap();
}

#[test]
fn csv_import_and_compact_copy_preserve_authoritative_data(){
 let d=tempfile::tempdir().unwrap();let h=Host::new(d.path().join("projects")).unwrap();
 let p=h.create().unwrap();let w=h.open(p.id).unwrap();
 let file=d.path().join("survey.csv");std::fs::write(&file,"lon,lat,name\n106,11,A\n107,12,B\n").unwrap();
 assert_eq!(h.import_csv(w.handle,&file,"lon","lat",4326,b',').unwrap(),2);
 let out=d.path().join("compact.gpkg");h.compact_layer_copy(w.handle,&out).unwrap();
 assert!(h.compact_layer_copy(w.handle,&out).is_err());
 let copy=LocalStore::open(&out,32*1024*1024).unwrap();
 assert_eq!(copy.query([105.,10.,108.,13.],0,10).unwrap().len(),2);
 assert_eq!(h.viewport(w.handle,[105.,10.,108.,13.],&[]).unwrap().data["features"].as_array().unwrap().len(),2);
 h.close(w.handle).unwrap();
}
