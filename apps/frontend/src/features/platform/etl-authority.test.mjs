import {test} from "node:test";
import assert from "node:assert/strict";
import {matchEtlInstallations,etlRuntimePin,etlInput} from "./etl-authority.ts";
const permission="ext.partner_example.professional_preview",digest="a".repeat(64);
const meta={release_digest:digest,envelope:{extension_key:"partner_example",version:"1.0.0",permissions:[permission],platforms:["web"]}};
const catalog={web_read_only_enabled:true,host_availability:{platform:"web",profile:"web_read_only",online_execution:true},items:[meta]};
const manifest={id:"m",extension_key:"partner_example",version:"1.0.0",enabled:true};
const activation={id:"a",extension_key:"partner_example",manifest_id:"m",manifest_version:"1.0.0",status:"active",runtime_compatible:true,revision:2};
const runtime={manifest_id:"m",profile:"web_read_only",granted:true,grant_revision:"1",release_digest:digest,activation_revision:2,
  lock_digest:"f".repeat(64),catalog_epoch:4,permissions:[permission],dependency_lock:[{key:manifest.extension_key,version:"1.0.0",manifest_id:"m",activation_id:"a",
    release_digest:digest,activation_revision:2}],document:{actions:[{id:"preview",command_id:"gis_professional_preview",permission,consent:"read",input:{request:{kind:"text",required:true}}}]}};
test("only a current signed and activated ETL command supplies import authority",()=>{
  const [installed]=matchEtlInstallations(catalog,[manifest],[activation]);
  const pin=etlRuntimePin(runtime,installed);
  assert.equal(pin.action,"preview");
  for(const delta of [{granted:false},{activation_revision:3},{release_digest:"x"},{profile:"metadata_only"},{permissions:[]}])
    assert.equal(etlRuntimePin({...runtime,...delta},installed),null);
  for(const delta of [{grant_revision:"2"},{catalog_epoch:5},{lock_digest:"b".repeat(64)}])
    assert.notEqual(etlRuntimePin({...runtime,...delta},installed).identity,pin.identity);
  assert.equal(matchEtlInstallations({...catalog,web_read_only_enabled:false},[manifest],[activation]).length,0);
  assert.equal(matchEtlInstallations(catalog,[manifest],[{...activation,manifest_version:"9"}]).length,0);
});
test("only etl_transform inputs enter the plugin action",()=>{
  assert.equal(JSON.parse(etlInput('{"operation":"etl_transform","mapping":[],"features":[]}')).operation,"etl_transform");
  for(const s of ['{"operation":"etl_map"}','{"schema":"openvietgis.etl.review.v1"}',"x".repeat(4100)])
    assert.throws(()=>etlInput(s));
});
