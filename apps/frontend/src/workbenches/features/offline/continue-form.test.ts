import {describe, expect, it} from "vitest";
import type {OfflinePackage, SpatialLayer} from "@openvietgis/client-sdk";
import type {FormValues} from "../../../attributes/attribute-form-layout";
import {continueOfflineForm} from "./continue-form";
import {makeRecord, sha256, type Bounds, type Snapshot} from "./offline-store";

const view: Bounds = {min_x:105.25,min_y:20.25,max_x:105.75,max_y:20.75};
const input = (): FormValues => ({
  amount:{raw:"-12.",nil:false},
  enabled:{raw:"false",nil:true}
});

async function fixture(overrides: Partial<Snapshot> = {}) {
  const snapshot: Snapshot = {
    version:1,package_id:"package",actor_id:"actor",organization_id:"org",project_id:"project",
    layer_id:"layer",layer_name:"Survey",source_id:"source",
    content_revision:"content",schema_revision:"schema",crs_code:4326,geometry_family:"Point",
    aoi_bbox:{min_x:105,min_y:20,max_x:106,max_y:21},
    created_at:new Date().toISOString(),expires_at:new Date(Date.now()+3_600_000).toISOString(),
    fields:[
      {field_id:"amount",name:"Amount",type:"decimal",nullable:false},
      {field_id:"enabled",name:"Enabled",type:"boolean",nullable:true}
    ],
    features:[{feature_id:"p1",properties:{amount:"12.5",enabled:false},
      geometry:{type:"Point",coordinates:[105.5,20.5]}}],
    ...overrides
  };
  const snapshotBytes = new TextEncoder().encode(JSON.stringify(snapshot)).buffer;
  const gpkgBytes = new TextEncoder().encode("SQLite format 3\0synthetic immutable package").buffer;
  const pkg: OfflinePackage = {
    id:snapshot.package_id,name:"Survey",profile:"standard_pwa",crs_code:snapshot.crs_code,
    feature_count:snapshot.features.length,sha256:await sha256(gpkgBytes),byte_size:gpkgBytes.byteLength,
    revoked_at:null,expires_at:snapshot.expires_at,
    layer_pins:[{layer_id:snapshot.layer_id,source_id:snapshot.source_id,
      content_revision:snapshot.content_revision,schema_revision:snapshot.schema_revision,
      snapshot_sha256:await sha256(snapshotBytes)}]
  };
  const record = await makeRecord(pkg,snapshotBytes,gpkgBytes,"actor","org","project");
  const layer = {
    id:"layer",organization_id:"org",project_id:"project",source_id:"source",name:"Survey",lifecycle:"active",
    source:{stored_crs:{authority:"EPSG",code:4326},content_revision:"content",schema_revision:"schema",
      schema:{fields:snapshot.fields}},
    capabilities:[{name:"edit",available:true,actor_authorized:true}]
  } as unknown as SpatialLayer;
  return {record,pkg,layer,snapshot};
}

describe("continue the live form in a verified offline package",()=>{
  it("preserves the feature, incomplete typed strings, NULL flags and viewport without sharing mutable inputs",async()=>{
    const {record,pkg,layer}=await fixture();
    const fields=input(),viewport={...view},started=Date.now();
    const next=await continueOfflineForm([record],[pkg],layer,"p1",fields,viewport);
    expect(next.workingForms).toEqual([{featureId:"p1",
      values:{amount:"-12.",enabled:"false"},nulls:{amount:false,enabled:true},x:"",y:""}]);
    expect(next.resume).toMatchObject({featureId:"p1",view});
    expect(next.resume!.savedAt).toBeGreaterThanOrEqual(started);
    expect(next.resume!.savedAt).toBeLessThanOrEqual(Date.now());
    expect(record.workingForms).toBeUndefined();
    expect(record.resume).toBeUndefined();
    expect(next.drafts).toEqual([]);
    expect(next.batch).toBeNull();
    fields.amount!.raw="999";
    fields.enabled!.nil=false;
    viewport.min_x=0;
    expect(next.workingForms![0]!.values.amount).toBe("-12.");
    expect(next.workingForms![0]!.nulls.enabled).toBe(true);
    expect(next.resume!.view).toEqual(view);
  });

  it("continues from the previously verified package while the network is absent",async()=>{
    const {record,layer}=await fixture();
    const next=await continueOfflineForm([record],undefined,layer,"p1",input(),view);
    expect(next.id).toBe(record.id);
    expect(next.resume?.featureId).toBe("p1");
  });

  it.each([
    {min_x:NaN}, {max_x:Infinity}, {max_x:105.25}, {min_y:20.75}, {max_y:20}
  ])("rejects unusable geographic viewport %j",async patch=>{
    const {record,pkg,layer}=await fixture();
    await expect(continueOfflineForm([record],[pkg],layer,"p1",input(),{...view,...patch})).rejects.toThrow();
  });

  it("rejects projected source/package CRS rather than storing geographic bounds as projected metres",async()=>{
    const {record,pkg,layer}=await fixture({crs_code:3857 as const});
    await expect(continueOfflineForm([record],[pkg],layer,"p1",input(),view)).rejects.toThrow();
    const projected={...layer,source:{...layer.source,stored_crs:{...layer.source.stored_crs!,code:3857 as const}}};
    await expect(continueOfflineForm([record],[pkg],projected,"p1",input(),view)).rejects.toThrow();
    const geographic=await fixture();
    await expect(continueOfflineForm([geographic.record],[geographic.pkg],
      {...geographic.layer,source:{...geographic.layer.source,stored_crs:{...geographic.layer.source.stored_crs!,code:3857 as const}}},
      "p1",input(),view)).rejects.toThrow();
  });

  it.each(["source_id","content_revision","schema_revision"] as const)("requires the current %s pin",async pin=>{
    const {record,pkg,layer}=await fixture();
    const stale=pin==="source_id"?{...layer,source_id:"other"}:
      {...layer,source:{...layer.source,[pin]:"other"}};
    await expect(continueOfflineForm([record],[pkg],stale,"p1",input(),view)).rejects.toThrow();
  });

  it("requires the same layer, packaged object and exact field identities",async()=>{
    const {record,pkg,layer}=await fixture();
    await expect(continueOfflineForm([record],[pkg],{...layer,id:"other"},"p1",input(),view)).rejects.toThrow();
    await expect(continueOfflineForm([record],[pkg],layer,"unpackaged",input(),view)).rejects.toThrow();
    await expect(continueOfflineForm([record],[pkg],layer,"p1",{amount:input().amount!},view)).rejects.toThrow();
    await expect(continueOfflineForm([record],[pkg],layer,"p1",{amount:input().amount!,other:input().enabled!},view)).rejects.toThrow();
  });

  it("rejects locked, expired and already attempted packages",async()=>{
    const {record,pkg,layer}=await fixture();
    await expect(continueOfflineForm([{...record,locked:true}],[pkg],layer,"p1",input(),view)).rejects.toThrow();
    await expect(continueOfflineForm([{...record,expiresAt:"2020-01-01T00:00:00Z"}],[pkg],layer,"p1",input(),view)).rejects.toThrow();
    await expect(continueOfflineForm([{...record,batch:{id:"attempt",attempted:true}}],[pkg],layer,"p1",input(),view)).rejects.toThrow();
  });

  it("rejects absent, revoked, expired or altered server manifests",async()=>{
    const {record,pkg,layer}=await fixture();
    const altered:OfflinePackage[]=[
      {...pkg,revoked_at:new Date().toISOString()},
      {...pkg,expires_at:"2020-01-01T00:00:00Z"},
      {...pkg,sha256:"0".repeat(64)},
      {...pkg,layer_pins:[{...pkg.layer_pins[0]!,snapshot_sha256:"0".repeat(64)}]},
      {...pkg,layer_pins:[{...pkg.layer_pins[0]!,content_revision:"other"}]},
      {...pkg,layer_pins:[{...pkg.layer_pins[0]!,schema_revision:"other"}]},
      {...pkg,layer_pins:[{...pkg.layer_pins[0]!,source_id:"other"}]},
      {...pkg,layer_pins:[{...pkg.layer_pins[0]!,layer_id:"other"}]}
    ];
    await expect(continueOfflineForm([record],[],layer,"p1",input(),view)).rejects.toThrow();
    for(const manifest of altered)
      await expect(continueOfflineForm([record],[manifest],layer,"p1",input(),view)).rejects.toThrow();
  });

  it("does not overwrite an existing local draft or unfinished form",async()=>{
    const {record,pkg,layer}=await fixture();
    const draft={op_type:"update" as const,feature_id:"p1",properties:{amount:"77",enabled:true}};
    const working={featureId:"p1",values:{amount:"old"},nulls:{amount:false},x:"",y:""};
    await expect(continueOfflineForm([{...record,drafts:[draft]}],[pkg],layer,"p1",input(),view)).rejects.toThrow();
    await expect(continueOfflineForm([{...record,workingForms:[working]}],[pkg],layer,"p1",input(),view)).rejects.toThrow();
  });
});
