//! Local built-in declarative adapter. Existing extension manifest vocabulary,
//! no arbitrary code or protected/managed data access. Bundled inspections
//! execute in Wasmtime when the native sandbox feature is linked.
use serde_json::{json,Value};
use ovg_project_store::Store;
type R<T>=Result<T,&'static str>;
const VERSION:&str="1.0.0";
const PLUGIN:&str="workspace_inspection";
const SUMMARY:&str="workspace_summary";
const SCHEMA:&str="schema_summary";
pub fn manifest()->Value{
 json!({"extension_key":PLUGIN,"version":VERSION,"api_compatibility":"1.x",
 "display_name":"Kiểm tra dự án offline","description":"Đọc thống kê cấu trúc dự án; không sửa dữ liệu, không truy cập mạng.",
 "permissions":["ext.workspace_inspection.read"],
 "commands":[{"id":SUMMARY,"label":"Tổng quan dự án","required_permission":"ext.workspace_inspection.read"},{"id":SCHEMA,"label":"Kiểm tra schema","required_permission":"ext.workspace_inspection.read"}],
 "capabilities":["local_catalog_summary"],"entity_schemas":{},"ui_contributions":[]})
}
pub fn run(store:&Store,expected:u64,key:&str,version:&str,command:&str,consent:bool)->R<Value>{
 if !consent{return Err("PLUGIN_CONSENT_REQUIRED")}
 if key!=PLUGIN||version!=VERSION||!matches!(command,SUMMARY|SCHEMA){return Err("PLUGIN_UNAVAILABLE")}
 // Revision is bound to the same catalog snapshot used for the result.
 let catalog=store.catalog().map_err(|_|"STORE_QUERY_FAILED")?;
 if catalog.revision!=expected.to_string(){return Err("REVISION_CONFLICT")}
 let data=match command{
  SUMMARY=>{
   #[cfg(feature="native-sandbox")]
   let typed_layers={
    if catalog.layers.len()>4096{return Err("PLUGIN_OUTPUT_LIMIT")}
    let flags:Vec<u8>=catalog.layers.iter().map(|l|u8::from(l.fields.is_some())).collect();
    ovg_native_accelerator_candidates::sandbox::workspace_typed_count(&flags)?
   };
   #[cfg(not(feature="native-sandbox"))]
   let typed_layers:usize={return Err("PLUGIN_SANDBOX_NOT_LINKED")};
   json!({"layers":catalog.layers.len(),"relations":catalog.relations.len(),"typed_layers":typed_layers})
  },
  SCHEMA=>{
   let fields:Vec<_>=catalog.layers.iter().map(|layer|layer.fields.as_ref().map(Vec::len)).collect();
   #[cfg(feature="native-sandbox")]
   let summaries=ovg_native_accelerator_candidates::sandbox::workspace_schema_fields(&fields)?
    .into_iter().map(|layer|(layer.typed,layer.fields));
   #[cfg(not(feature="native-sandbox"))]
   let summaries=fields.into_iter().map(|count|(count.is_some(),count.unwrap_or(0)));
   json!({"layers":catalog.layers.iter().zip(summaries).map(|(layer,(typed,fields))|json!({
    "id":layer.id,"name":layer.name,"typed":typed,"fields":fields
   })).collect::<Vec<_>>()})
  },
  _=>return Err("PLUGIN_UNAVAILABLE")
 };
 let r=json!({"extension_key":PLUGIN,"version":VERSION,"command":command,"revision":catalog.revision,"data":data});
 if r.to_string().len()>128*1024{return Err("PLUGIN_OUTPUT_LIMIT")}Ok(r)
}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn command_scope_consent_and_revision(){
  let d=tempfile::tempdir().unwrap();let s=Store::create(&d.path().join("p.sqlite")).unwrap();
  let layer=uuid::Uuid::new_v4();
  s.add_layer(layer,"Fields",0).unwrap();
  let r=run(&s,1,PLUGIN,VERSION,SUMMARY,true).unwrap();assert_eq!(r["data"]["layers"],1);
  assert_eq!(run(&s,0,PLUGIN,VERSION,SUMMARY,true),Err("REVISION_CONFLICT"));
  assert_eq!(run(&s,1,PLUGIN,VERSION,SUMMARY,false),Err("PLUGIN_CONSENT_REQUIRED"));
  assert_eq!(run(&s,1,"partner_any",VERSION,SUMMARY,true),Err("PLUGIN_UNAVAILABLE"));
  assert_eq!(run(&s,1,PLUGIN,"2.0.0",SUMMARY,true),Err("PLUGIN_UNAVAILABLE"));
  assert_eq!(run(&s,1,PLUGIN,VERSION,"shell",true),Err("PLUGIN_UNAVAILABLE"));
  let untyped=run(&s,1,PLUGIN,VERSION,SCHEMA,true).unwrap();
  assert_eq!(untyped["data"]["layers"],json!([{"id":layer,"name":"Fields","typed":false,"fields":0}]));
  s.set_schema(layer,&[],1).unwrap();
  let typed=run(&s,2,PLUGIN,VERSION,SCHEMA,true).unwrap();
  assert_eq!(typed["data"]["layers"],json!([{"id":layer,"name":"Fields","typed":true,"fields":0}]));
  assert_eq!(s.revision().unwrap(),2);
 }
}
