import {describe, expect, it} from "vitest";
import {addProcessingRefs, maxProcessingFeatures, processingRequest, processingSignature, reprojectLayerName, supportsGroupField, validProcessingDistance, validateProcessingRequest} from "./processing-form";

const cap = (id: string) => ({id, enabled: true});

describe("SPEC 081 standalone processing form", () => {
  const left=[{layer:"layer-1", feature:"feature-1"}];
  const right=[{layer:"layer-2", feature:"feature-2"}];
  it("validates projected buffer distance and rejects empty or oversized values",()=>{
    expect(validProcessingDistance("100")).toBe(100);
    for(const invalid of ["", "  ", "-1", "0", "Infinity", "NaN", "100001"]) {
      expect(validProcessingDistance(invalid)).toBeNull();
    }
    expect(validateProcessingRequest(processingRequest("buffer",left,[],"Buffer","100"),cap("buffer"))).toBeNull();
    expect(validateProcessingRequest(processingRequest("buffer",left,[],"Buffer","0"),cap("buffer"))).toContain("Khoảng đệm");
  });
  it("requires set B for overlay and refuses it for buffer or dissolve",()=>{
    for (const op of ["clip","union","intersect","spatial_join"] as const) {
      expect(validateProcessingRequest(processingRequest(op,left,[],"Result",""),cap(op))).toContain("đối tượng B");
      expect(validateProcessingRequest(processingRequest(op,left,right,"Result",""),cap(op))).toBeNull();
    }
    expect(validateProcessingRequest(processingRequest("dissolve",left,right,"Result",""),cap("dissolve"))).toContain("không nhận");
  });
  it("rejects duplicate features, missing names and unavailable providers",()=>{
    expect(validateProcessingRequest(processingRequest("buffer",left.concat(left),[],"Result","5"),cap("buffer"))).toContain("bị lặp");
    const many=Array.from({length:17},(_,i)=>({layer:"layer",feature:String(i)}));
    expect(validateProcessingRequest(processingRequest("buffer",many,[],"Result","5"),cap("buffer"))).toContain("16");
    expect(validateProcessingRequest(processingRequest("buffer",left,[]," ","5"),cap("buffer"))).toContain("Tên lớp");
    expect(validateProcessingRequest(processingRequest("buffer",left,[],"Đ".repeat(129),"5"),cap("buffer"))).toContain("Tên lớp");
    expect(validateProcessingRequest(processingRequest("buffer",left,[],"Result","5"),{id:"buffer",enabled:false})).toContain("chưa khả dụng");
  });
  it("binds previews to project, revision and exact request values",()=>{
    const a=processingRequest("buffer",left,[],"Result","10");
    expect(processingSignature("one","10",a)).toBe(processingSignature("one","10",{...a}));
    expect(processingSignature("two","10",a)).not.toBe(processingSignature("one","10",a));
    expect(processingSignature("one","11",a)).not.toBe(processingSignature("one","10",a));
    expect(processingSignature("one","10",processingRequest("buffer",left,[],"Result","20"))).not.toBe(processingSignature("one","10",a));
  });
});

describe("SPEC 088 GeoPackage processing through the shared registry", () => {
  const gpkg = (id: string, extra: Record<string, unknown> = {}) => ({id, enabled: true, max_features: 128, ...extra});
  const refs = (n: number, layer = "root") => Array.from({length: n}, (_, i) => ({layer, feature: "f" + i}));
  it("uses the host bound instead of the old 16 feature cap", () => {
    expect(validateProcessingRequest(processingRequest("dissolve", refs(100), [], "R", ""), gpkg("dissolve"))).toBeNull();
    expect(validateProcessingRequest(processingRequest("dissolve", refs(129), [], "R", ""), gpkg("dissolve"))).toContain("128");
    expect(maxProcessingFeatures({id: "x", enabled: true})).toBe(16);
    expect(maxProcessingFeatures({id: "x", enabled: true, max_features: -1})).toBe(16);
  });
  it("applies overlay rules to the registry ids", () => {
    for (const op of ["difference", "intersection"] as const) {
      expect(validateProcessingRequest(processingRequest(op, refs(1), [], "R", ""), gpkg(op))).toContain("đối tượng B");
      expect(validateProcessingRequest(processingRequest(op, refs(1), refs(1, "mask"), "R", ""), gpkg(op))).toBeNull();
    }
    expect(validateProcessingRequest(processingRequest("reproject", refs(1), refs(1, "m"), "R", ""), gpkg("reproject"))).toContain("không nhận");
  });
  it("SPEC 101 Reproject: a target CRS and one layer, whole or selected", () => {
    const whole = processingRequest("reproject", refs(3), [], "Lớp mặc định (EPSG:5897)", "", "", {target_srid: "5897"}, "root");
    expect(whole).toEqual({operation: "reproject", left: [], right: [], distance: null, name: "Lớp mặc định (EPSG:5897)", parameters: {target_srid: 5897}, layer: "root"});
    expect(validateProcessingRequest(whole, gpkg("reproject"))).toBeNull();
    // UTM 48N/49N are Desktop layer CRSs; a CRS outside the exchange set is not.
    expect(validateProcessingRequest(processingRequest("reproject", refs(2), [], "R", "", "", {target_srid: "32648"}), gpkg("reproject"))).toBeNull();
    expect(validateProcessingRequest(processingRequest("reproject", refs(2), [], "R", "", "", {target_srid: "2154"}), gpkg("reproject"))).toBe("Chọn CRS đích.");
    expect(validateProcessingRequest(processingRequest("reproject", refs(2), [], "R", ""), gpkg("reproject"))).toBe("Chọn CRS đích.");
    expect(validateProcessingRequest(processingRequest("reproject", [...refs(1), ...refs(1, "other")], [], "R", "", "", {target_srid: "5897"}), gpkg("reproject"))).toContain("một lớp");
    // Whole layers are not bound by the 128-feature set and belong to Reproject only.
    expect(validateProcessingRequest({...whole, left: refs(129)}, gpkg("reproject"))).toContain("Chỉ Reproject");
    expect(validateProcessingRequest({...processingRequest("buffer", [], [], "R", "5"), layer: "root"}, gpkg("buffer"))).toContain("Chỉ Reproject");
  });
  it("sends a dissolve field only to hosts that advertise it", () => {
    const withField = processingRequest("dissolve", refs(2), [], "R", "", " zone ");
    expect(withField.field).toBe("zone");
    expect(processingRequest("buffer", refs(1), [], "R", "5", "zone")).not.toHaveProperty("field");
    expect(validateProcessingRequest(withField, gpkg("dissolve", {parameters_schema: {group_by_field: {}}}))).toBeNull();
    expect(supportsGroupField({id: "dissolve", enabled: true})).toBe(false);
    expect(validateProcessingRequest(withField, gpkg("dissolve"))).toContain("trường nhóm");
  });
  it("adds whole-layer rows without duplicates and within the bound", () => {
    const current = refs(2);
    const next = addProcessingRefs(current, refs(5), 4);
    expect(next.map(r => r.feature)).toEqual(["f0", "f1", "f2", "f3"]);
    expect(addProcessingRefs(next, refs(1, "other"), 4)).toHaveLength(4);
  });
});

describe("GeoPackage analysis tools through the shared Web parameter table", () => {
  const gpkg = (id: string) => ({id, enabled: true, max_features: 128});
  const refs = (n: number, layer = "root") => Array.from({length: n}, (_, i) => ({layer, feature: "f" + i}));
  it("sends typed registry parameters only for analysis tools", () => {
    const simplify = processingRequest("simplify", refs(1), [], "R", "", "", {tolerance: " 0.0001 "});
    expect(simplify.parameters).toEqual({tolerance: 0.0001});
    expect(validateProcessingRequest(simplify, gpkg("simplify"))).toBeNull();
    expect(processingRequest("centroids", refs(1), [], "R", "").parameters).toEqual({});
    expect(processingRequest("clip", refs(1), refs(1, "m"), "R", "", "", {tolerance: "1"})).not.toHaveProperty("parameters");
    // Split values are matched exactly, so they are not trimmed.
    expect(processingRequest("split_by_attribute", refs(1), [], "R", "", "", {field: " k ", value: " x "}).parameters).toEqual({field: "k", value: " x "});
  });
  it("rejects missing, out-of-range or foreign parameters with the registry hint", () => {
    expect(validateProcessingRequest(processingRequest("simplify", refs(1), [], "R", ""), gpkg("simplify"))).toContain("Dung sai");
    expect(validateProcessingRequest(processingRequest("simplify", refs(1), [], "R", "", "", {tolerance: "0"}), gpkg("simplify"))).toContain("Dung sai");
    expect(validateProcessingRequest(processingRequest("smooth", refs(1), [], "R", "", "", {iterations: "1.5"}), gpkg("smooth"))).toContain("số nguyên");
    expect(validateProcessingRequest(processingRequest("hotspot", refs(3), [], "R", "", "", {field: "v"}), gpkg("hotspot"))).not.toBeNull();
    expect(validateProcessingRequest(processingRequest("hotspot", refs(3), [], "R", "", "", {field: "v", weights: "k_nearest"}), gpkg("hotspot"))).toBeNull();
    expect(validateProcessingRequest({...processingRequest("clip", refs(1), refs(1, "m"), "R", ""), parameters: {x: 1}}, gpkg("clip"))).toContain("tham số");
  });
  it("derives set B rules from the tool overlay", () => {
    expect(validateProcessingRequest(processingRequest("count_points_in_polygon", refs(1), [], "R", ""), gpkg("count_points_in_polygon"))).toContain("đối tượng B");
    expect(validateProcessingRequest(processingRequest("count_points_in_polygon", refs(1), refs(2, "pts"), "R", ""), gpkg("count_points_in_polygon"))).toBeNull();
    expect(validateProcessingRequest(processingRequest("centroids", refs(1), refs(1, "m"), "R", ""), gpkg("centroids"))).toContain("không nhận");
  });
});

describe("SPEC 101 reproject layer name", () => {
  it("keeps the name within 256 UTF-8 bytes, cut at a code point", () => {
    expect(reprojectLayerName("Thửa đất", 5897)).toBe("Thửa đất (EPSG:5897)");
    const long = reprojectLayerName("Thửa đất phường Phúc Xá ".repeat(20), 5897);
    expect(new TextEncoder().encode(long).byteLength).toBeLessThanOrEqual(256);
    expect(long.endsWith(" (EPSG:5897)")).toBe(true);
    expect(reprojectLayerName("Phủ", 5897)).toBe("Phủ (EPSG:5897)");
    expect(long.includes("�")).toBe(false);
  });
});
