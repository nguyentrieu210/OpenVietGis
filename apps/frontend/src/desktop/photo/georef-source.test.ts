import {describe,it,expect} from "vitest";
import {heightLabel,productSource,runLabel} from "./georef-source";
import type {GeorefReceipt,PhotoProduct} from "../../platform/desktop";

const sha="ab".repeat(32);
describe("SPEC 100 dense source labels",()=>{
 it("names the height kind and geoid of each recorded datum",()=>{
  expect(heightLabel("WGS84 ellipsoidal")).toBe("Cao ellipsoid");
  expect(heightLabel("orthometric, geoid grid "+sha)).toBe("Cao thủy chuẩn (lưới geoid abababababab…)");
  expect(heightLabel("orthometric")).toBe("Cao thủy chuẩn");
  expect(heightLabel("Hòn Dấu")).toBe("Độ cao: Hòn Dấu");
 });
 it("states the run or the GCP alignment of a product",()=>{
  const p={job_id:"p",alignment_id:null,optimized_id:"12345678-aaaa",epsg:32648,vertical_datum:"WGS84 ellipsoidal"} as PhotoProduct;
  expect(productSource(p)).toBe("Tối ưu camera 12345678 · EPSG:32648 · Cao ellipsoid");
  expect(productSource({...p,alignment_id:"a",optimized_id:null,vertical_datum:"Hòn Dấu"})).toBe("Căn chỉnh GCP · EPSG:32648 · Độ cao: Hòn Dấu");
 });
 it("labels a run with its output CRS and height kind",()=>{
  const r={job_id:"87654321-bbbb",report:{output_crs:{epsg:32648,height:"orthometric"},geoid_sha256:sha}} as unknown as GeorefReceipt;
  expect(runLabel(r)).toBe("Tối ưu camera 87654321 · EPSG:32648 · Cao thủy chuẩn (lưới geoid)");
 });
});
