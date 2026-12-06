import {renderToString} from "react-dom/server";
import {describe,it,expect} from "vitest";
import {ReportBody,NOT_RUN,NOT_RECORDED} from "./PhotoProcessingReport";
import type {PhotoReportModel} from "../platform/desktop";

const sparseOnly:PhotoReportModel={schema:"openvietgis.photo.report.v1",created_utc:"2026-12-05T00:00:00Z",sparse_id:"11111111-1111-4111-8111-111111111111",
 input_sha256:"a".repeat(64),model_sha256:"b".repeat(64),
 summary:{images_total:120,images_aligned:118,images_with_gps:120,flying_altitude_m:null,gsd_m:null,coverage_area_m2:null},
 cameras:[{id:1,model:"OPENCV",width:5472,height:3648,images:118,params:[{name:"fx",value:3650.5,sigma:null}]}],
 camera_locations:null,control:null,
 tie_points:{points:52000,observations:310000,per_point:5.96,per_image:2627.1,reprojection_mean_px:0.61,reprojection_rms_px:0.72,reprojection_max_px:3.9,bundle_rmse_px:null},
 parameters:[],timings:null,crs:null,products:null,mesh:null,
 overlap:{frame:"local",origin:[0,2],cell:1,width:2,height:2,counts:[1,0,3,12],cameras:[[0.5,1.5]]}};

const text=(m:PhotoReportModel)=>renderToString(<ReportBody m={m}/>).replaceAll("<!-- -->","").replace(/<[^>]+>/g," ");

describe("SPEC 099 processing report preview",()=>{
 it("says which stages did not run and prints no placeholder number",()=>{
  const t=text(sparseOnly);
  for(const s of ["Tổng quan khảo sát","Hiệu chỉnh camera","Điểm nối","Lưới tam giác (mesh)"])expect(t).toContain(s);
  expect(t.match(new RegExp(NOT_RUN,"g"))?.length).toBeGreaterThanOrEqual(7);
  expect(t).toContain("3.650,500 px");
  expect(t).toContain("Chưa tính");
  expect(t).not.toMatch(/NaN|undefined|null/);
 });
 it("shows checkpoint residuals and marks missing control residuals as not recorded",()=>{
  const t=text({...sparseOnly,
   control:{alignment_id:"a",marks:[{id:"G1",role:"control",target:[1,2,3],sigma_m:0.03,images:5}],rejected_controls:[],control_residuals:null,control_rmse_m:null,
    check_count:1,check_xy_rmse_m:0.02,check_z_rmse_m:0.03,check_max_3d_m:0.04,check_residuals:[{id:"K1",delta_m:[0.012,-0.02,0.031],distance_m:0.039}],
    check_rmse_m:{x:0.012,y:0.02,z:0.031,xy:0.0233,total:0.039}},
   products:[{id:"p",kind:"dense_cloud",epsg:null,vertical_datum:"",gsd_m:null,size_px:null,extent:null,points:1234567,bytes:9}]});
  expect(t).toContain("K1");
  expect(t).toContain("0,039");
  expect(t).toContain("Sai số điểm khống chế: "+NOT_RECORDED);
  expect(t).toContain("Hệ dựng hình cục bộ");
  expect(t).toContain("1.234.567");
 });
 it("SPEC 100: a camera-optimization run without checkpoints shows no check number",()=>{
  const t=text({...sparseOnly,
   control:{alignment_id:"r",marks:[{id:"G1",role:"control",target:[583145.072,2322355.667,17],sigma_m:0.03,images:3}],rejected_controls:[],
    control_residuals:[{id:"G1",delta_m:[0.01,-0.01,0.02],distance_m:0.0245}],control_rmse_m:{x:0.01,y:0.01,z:0.02,xy:0.0141,total:0.0245},
    check_count:0,check_xy_rmse_m:0,check_z_rmse_m:0,check_max_3d_m:0,check_residuals:[],check_rmse_m:{x:null,y:null,z:null,xy:null,total:null}}});
  expect(t).toMatch(new RegExp("Sai số 3D lớn nhất\\s+"+NOT_RECORDED));
  expect(t).not.toMatch(/0,000 m/);
 });
});
