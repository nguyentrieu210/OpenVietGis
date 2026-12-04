import test from "node:test";
import assert from "node:assert/strict";
import {dxfLayerPin} from "./dxf-export.ts";
const source={id:"s",organization_id:"o",project_id:"p",lifecycle:"active",validation_state:"ready",content_revision:"c",schema_revision:"v",stored_crs:{code:3857}};
const layer={id:"l",source,source_id:"s",organization_id:"o",project_id:"p",layer_revision:3,lifecycle:"active",
  capabilities:[{name:"export",technical_supported:true,actor_authorized:true,available:true}]};
const pin={layer_id:"l",source_id:"s",layer_revision:3,content_revision:"c",schema_revision:"v",stored_crs_code:3857,
  crs_explicit:true,validation_state:"ready",export_permitted:true};
const profile={schema_version:1,organization_id:"o",project_id:"p",scoped_access:false,default_write_policy:"deny",
  adapter:{key:"autocad",actions:[{action:"data.export",allowed:true,executable_in_hub:true}]},execution_status:"read_only_profile_ready",layers:[pin]};
test("DXF requires both the project layer grant and a matching AutoCAD profile snapshot",()=>{
  assert.deepEqual(dxfLayerPin(profile,layer,"o","p"),pin);
  for(const delta of [{source_id:"other"},{layer_revision:4},{content_revision:"stale"},{schema_revision:"old"},
    {export_permitted:false},{crs_explicit:false},{stored_crs_code:4326}])
    assert.equal(dxfLayerPin({...profile,layers:[{...pin,...delta}]},layer,"o","p"),undefined);
  for(const delta of [{project_id:"q"},{scoped_access:true},{adapter:{key:"autocad",actions:[]}}])
    assert.equal(dxfLayerPin({...profile,...delta},layer,"o","p"),undefined);
  assert.equal(dxfLayerPin(profile,{...layer,capabilities:[]},"o","p"),undefined);
});
