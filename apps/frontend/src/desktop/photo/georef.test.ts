import {afterEach,describe,expect,it,vi} from "vitest";
import {photoGeoref,type PhotoGcpDraft} from "../../platform/desktop";
import {readReferenceTable,validPhotoFrame,validSurveyFrame} from "../photoSurveyBook";
import {SURVEY_CRS,defaultForm,draftGcps,explainWarning,georefRequest,supportedGcpCrs} from "./georef";

const marks:PhotoGcpDraft["marks"]=[
 {id:"G1",role:"control",target:[583174.6,2323049.8,0.74],sigma_m:0.02,images:[{view_id:3,pixel:[10.5,20.25],sigma_px:0.5}]},
 {id:"G2",role:"checkpoint",target:[583122.1,null,-5.8],sigma_m:0.02,images:[]},
 {id:"G3",role:"checkpoint",target:[583179.2,2322975.5,0.65],sigma_m:null,images:[]},
];
describe("photo georeference request",()=>{
 afterEach(()=>vi.unstubAllGlobals());
 it("keeps only surveyed marks and their image observations",()=>{
  const {gcps,incomplete}=draftGcps(marks);
  expect(incomplete).toEqual(["G2","G3"]);
  expect(gcps).toEqual([{id:"G1",role:"control",target:[583174.6,2323049.8,0.74],sigma_xy_m:0.02,sigma_z_m:0.02,marks:[{view_id:3,pixel:[10.5,20.25],sigma_px:0.5}]}]);
 });
 it("builds bounded settings in the chosen frames",()=>{
  const r=georefRequest({...defaultForm(5897),priorSource:"ppk",geoid:"a".repeat(64)},draftGcps(marks).gcps);
  expect(r.settings).toEqual({gcp_crs:{epsg:5897,height:"orthometric"},output_crs:{epsg:5897,height:"orthometric"},free:[true,true,true,false,false,false,false,false],camera_priors:true,tie_sigma_px:1,max_iterations:30,max_points:200000});
  expect([r.prior_source,r.metadata_height,r.geoid_sha256]).toEqual(["ppk",null,"a".repeat(64)]);
  expect(georefRequest(defaultForm(4326),[]).settings.output_crs.epsg).toBe(5897);
  expect(()=>georefRequest({...defaultForm(),outEpsg:4756},[])).toThrow();
  expect(()=>georefRequest({...defaultForm(),iterations:0},[])).toThrow();
  expect(georefRequest({...defaultForm(),priorSource:"none"},[]).settings.camera_priors).toBe(false);
 });
 it("accepts VN-2000 and geographic GCP tables but keeps the legacy export UTM-only",()=>{
  for(const epsg of ["5897","9210","3405","4326","4756","32648"]){expect(validSurveyFrame(epsg,"Hòn Dấu")).toBe(true);expect(supportedGcpCrs(epsg)).toBe(true)}
  expect(validSurveyFrame("3857","Hòn Dấu")).toBe(false);
  expect(validSurveyFrame("5897","")).toBe(false);
  expect(validPhotoFrame("5897","Hòn Dấu")).toBe(false);
  expect(SURVEY_CRS.find(c=>c.epsg===5899)?.label).toBe("VN-2000 TM-3 KTT 107°45'");
  const csv="id,role,E,N,Z,sigma_m\nG1,control,583174.6,2323049.8,0.74,0.02\n";
  expect(readReferenceTable(csv)[0].target).toEqual([583174.6,2323049.8,0.74]);
  expect(readReferenceTable(csv.replaceAll(",",";"))[0].id).toBe("G1");
  const geo="id\trole\tE\tN\tZ\tsigma_m\nG1\tcheckpoint\t105.81234567\t21.0298765\t12.5\t0.03";
  expect(readReferenceTable(geo,true)[0].target).toEqual([105.81234567,21.0298765,12.5]);
  expect(()=>readReferenceTable(geo)).toThrow();
  expect(()=>readReferenceTable(csv,true)).toThrow();
 });
 it("explains datum and height warnings",()=>{
  expect(explainWarning("CAMERA_Z_PRIOR_DROPPED:48")).toMatch(/^48 camera/);
  expect(explainWarning("OUTPUT_DATUM_SHIFT_EPSG_6960")).toMatch(/EPSG:6960/);
  expect(explainWarning("OTHER")).toBe("OTHER");
 });
 it("uses the allowlisted georeference commands",async()=>{
  const invoke=vi.fn().mockResolvedValue(null);
  vi.stubGlobal("window",{__TAURI__:{core:{invoke}}});
  const request=georefRequest(defaultForm(),[]);
  await photoGeoref.optimize("workspace","job","sparse",request);
  await photoGeoref.cancel("workspace","job");
  await photoGeoref.ppk("workspace","sparse",{mrk:true,offset_s:0,allow_float:false,max_gap_s:1.5});
  await photoGeoref.suggest("workspace","sparse",request);
  expect(invoke.mock.calls).toEqual([
   ["desktop_photo_georef_optimize",{handle:"workspace",id:"job",sparseId:"sparse",request}],
   ["desktop_photo_georef_cancel",{handle:"workspace",id:"job"}],
   ["desktop_photo_georef_ppk",{handle:"workspace",sparseId:"sparse",options:{mrk:true,offset_s:0,allow_float:false,max_gap_s:1.5}}],
   ["desktop_photo_georef_suggest",{handle:"workspace",sparseId:"sparse",request}],
  ]);
 });
});
