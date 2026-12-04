import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {createHash} from "node:crypto";
import {expect} from "@playwright/test";

export async function exerciseEtlReview(page,root){
  const [org,project]=[root.split("/organizations/")[1].split("/")[0],root.split("/projects/")[1]];
  const fixture=JSON.parse(await readFile(new URL("../../../../../fixtures/spec075/wave1-contributions.json",import.meta.url),"utf8")).find(x=>x.id==="PLG-010");
  const {key,permissions,document}=fixture,version="1.0.0",release="a".repeat(64),lock="b".repeat(64);
  const m="10000000-0000-4000-8000-000000000000",a="20000000-0000-4000-8000-000000000000";
  const receipt="30000000-0000-4000-8000-000000000000",asset="40000000-0000-4000-8000-000000000000";
  const envelope={extension_key:key,publisher_id:"fixture",version,permissions,platforms:["web"]};
  const catalog={items:[{envelope,release_digest:release}],profile:"metadata_only",web_read_only_enabled:true,
    host_availability:{platform:"web",profile:"web_read_only",online_execution:true,offline_execution:false,reason:"fixture"}};
  const manifest={id:m,extension_key:key,version,enabled:true,permissions,display_name:key};
  const activation={id:a,manifest_id:m,manifest_version:version,extension_key:key,status:"active",revision:2};
  const output={schema:"openvietgis.etl.review.v1",effect:"preview_only",schema_roundtrip_verified:true,target_crs:4326,row_count:1,
    field_schema:[{field_id:"quantity",type:"integer",nullable:false}],export_geojson:{type:"FeatureCollection",
      features:[{type:"Feature",id:"point_a",geometry:{type:"Point",coordinates:[1,0]},properties:{quantity:3}}]}};
  const sha=createHash("sha256").update(JSON.stringify(output.export_geojson)).digest("hex");
  let grant="1",uploads=0,confirms=0;
  const projectExtensions=root+"/extensions/",orgExtensions=root.split("/projects/")[0]+"/extensions/";
  const patterns=["**/marketplace/v2/catalog?**","**"+orgExtensions+"*","**"+projectExtensions+"**","**"+root+"/imports/*"];
  async function api(route) {
    const path=new URL(route.request().url()).pathname,reply=json=>route.fulfill({json});
    if(path.endsWith("/v2/catalog"))return reply(catalog);
    if(path===orgExtensions+"official")return reply({items:[]});
    if(path===orgExtensions+"manifests")return reply({items:[manifest]});
    if(path===projectExtensions+"activations")return reply({items:[activation]});
    if(path===projectExtensions+m+"/v2-runtime")return reply({profile:"web_read_only",manifest_id:m,document,release_digest:release,
      lock_digest:lock,activation_revision:2,granted:true,grant_revision:grant,permissions,catalog_epoch:4,
      dependency_lock:[{key,version,manifest_id:m,activation_id:a,release_digest:release,activation_revision:2}]});
    if(route.request().method()!=="POST")return route.fallback();
    assert.equal(route.request().headers()["x-openvietgis-csrf"],"fixture");
    if(path.endsWith("/v2-runtime/invoke")){
      const body=route.request().postDataJSON();
      assert.equal(body.release_digest,release);assert.equal(body.lock_digest,lock);assert.equal(body.grant_revision,grant);
      assert.equal(body.action_id,"preview");assert.equal(JSON.parse(body.input.request).operation,"etl_transform");
      return reply({receipt_id:receipt,command_id:"gis_professional_preview",output});
    }
    if(path.endsWith("/imports/upload")){
      uploads++;return reply({asset:{id:asset,organization_id:org,project_id:project,sha256:sha},inspection:{
        asset_sha256:sha,inspection_fingerprint:"c".repeat(64),confirmable:true,sample_only:false,detected_format:"geojson",
        feature_count:1,geometry_family:"Point",dimensions:"XY",resolved_source_crs:4326,target_crs:4326,selected_member:"default",
        resolved_encoding:"UTF-8",findings:[],conversions:[],fields:[{field_id:"quantity",source_name:"quantity",type:"integer",nullable:false}]}});
    }
    if(path.endsWith("/imports/confirm")){
      const body=route.request().postDataJSON();assert.equal(body.source_asset_id,asset);assert.equal(body.inspection_fingerprint,"c".repeat(64));confirms++;
      return reply({id:receipt,organization_id:org,project_id:project,kind:"import",status:"queued",attempt_count:1,
        operation_id:body.operation_id,source_asset_id:asset});
    }
    return route.fallback();
  }
  for(const pattern of patterns)await page.route(pattern,api);
  const pluginClose=page.getByRole("button",{name:"Đóng Quản lý plugin",exact:true});
  async function review(){
    await page.locator("#desk-trigger-plugins").click();await page.locator("#desk-menu-plugins").getByRole("button",{name:"Plugin & công cụ mở rộng",exact:true}).click();
    await page.getByText("ETL · chuyển đổi và duyệt dữ liệu điểm",{exact:true}).click();
    await page.getByLabel("Plugin đã kích hoạt").selectOption(release);
    await page.getByRole("button",{name:"Gửi yêu cầu và xem trước ETL"}).click();
    await expect(page.getByText(new RegExp("Biên nhận "+receipt))).toBeVisible();
    await expect(page.getByRole("button",{name:"Tải tệp lên và kiểm tra Core"})).toHaveCount(0);
    await page.getByRole("button",{name:/Đã duyệt kết quả/}).click();
  }
  try{
    await review();grant="2";
    await page.getByRole("button",{name:"Tải tệp lên và kiểm tra Core"}).click();
    await expect(page.getByText("Quyền hoặc phiên bản plugin đã thay đổi.")).toBeVisible();assert.equal(uploads,0);
    await pluginClose.click();
    await review();await page.getByRole("button",{name:"Tải tệp lên và kiểm tra Core"}).click();
    const confirm=page.getByRole("button",{name:/Xác nhận import/});
    await expect(confirm).toBeVisible();assert.equal(uploads,1);assert.equal(confirms,0);
    await confirm.click();await expect(page.getByText(new RegExp("Job "+receipt))).toBeVisible();assert.equal(confirms,1);
    await pluginClose.click();
  }finally{for(const pattern of patterns)await page.unroute(pattern,api);}
}
