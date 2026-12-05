export type PhotoReference = {
 id:string; role:"control"|"checkpoint"; target:[number,number,number]; sigma_m:number;
};

const columns=["id","role","E","N","Z","sigma_m"];
export const exampleReferenceTable=[columns.join("\t"),"G01\tcontrol\t500000\t1200000\t12.45\t0.03","K01\tcheckpoint\t500120\t1200080\t13.10\t0.03"].join("\n");
const validDatum=(datum:string)=>!!datum.trim() && new TextEncoder().encode(datum.trim()).length<=128 && !/[\x00-\x1f\x7f-\x9f]/.test(datum);
const utm=(epsg:string)=>/^(326|327)(0[1-9]|[1-5]\d|60)$/.test(epsg);
export const validPhotoFrame=(epsg:string,datum:string)=>utm(epsg) && validDatum(datum);
// CRS accepted by "Tối ưu camera": UTM, native VN-2000 zones, geographic WGS 84 / VN-2000.
export const VN2000_ZONES=[3405,3406,5896,5897,5898,5899,9205,9206,9207,9208,9209,9210,9211,9212,9213,9214,9215,9216,9217,9218];
export const geographicFrame=(epsg:string)=>epsg==="4326"||epsg==="4756";
export const validSurveyFrame=(epsg:string,datum:string)=>(utm(epsg)||geographicFrame(epsg)||VN2000_ZONES.some(z=>String(z)===epsg)) && validDatum(datum);

export function reference(id:unknown,role:unknown,e:unknown,n:unknown,z:unknown,sigma:unknown,where:string,geographic=false):PhotoReference {
 if(typeof id!=="string"||!/^[A-Za-z0-9_-]{1,128}$/.test(id))throw Error(where+" · Mã mốc phải dùng 1–128 chữ A–Z, chữ số, dấu - hoặc _.");
 if(role!=="control"&&role!=="checkpoint")throw Error(where+" · Vai trò phải là control hoặc checkpoint.");
 if(geographic?typeof e!=="number"||!(Math.abs(e)<=180)||typeof n!=="number"||!(Math.abs(n)<=90)
  :typeof e!=="number"||!Number.isFinite(e)||e<100000||e>900000||typeof n!=="number"||!Number.isFinite(n)||n<0||n>10000000)
  throw Error(where+(geographic?" · Kiểm tra kinh độ (E) và vĩ độ (N) theo độ thập phân.":" · Kiểm tra E và N theo mét."));
 if(typeof z!=="number"||!Number.isFinite(z)||typeof sigma!=="number"||!Number.isFinite(sigma)||sigma<=0||sigma>1e6)
  throw Error(where+" · Kiểm tra Z và độ lệch chuẩn theo mét.");
 return {id,role,target:[e,n,z],sigma_m:sigma};
}

function add(rows:PhotoReference[],seen:Set<string>,row:PhotoReference,where:string){
 if(seen.has(row.id))throw Error(where+" · Mã điểm trùng: "+row.id);
 if(rows.length>=512)throw Error("Một mô hình hỗ trợ tối đa 512 mốc.");
 seen.add(row.id);
 rows.push(row);
}

/** Tab, comma or semicolon separated (decided by the header row). Geographic
 * tables give longitude as E and latitude as N in decimal degrees. */
export function readReferenceTable(text:string,geographic=false){
 if(text.length>262144)throw Error("Bảng quá lớn. Chia bảng thành các đợt nhập nhỏ hơn.");
 const lines=text.replace(/^\uFEFF/,"").split(/\r?\n/);
 const header=lines.shift()??"";
 const sep=["\t",",",";"].find(s=>header.split(s).map(v=>v.trim()).join("\t")===columns.join("\t"));
 if(!sep)throw Error("Dòng 1 cần sáu tên cột như mẫu, phân cách bằng tab, dấu phẩy hoặc chấm phẩy.");
 const rows:PhotoReference[]=[];
 const seen=new Set<string>();
 for(const [index,line] of lines.entries()){
  if(!line.trim())continue;
  const where="Dòng "+(index+2);
  const cells=line.split(sep).map(v=>v.trim());
  if(cells.length!==columns.length)throw Error(where+" · Cần đủ sáu cột.");
  const [e,n,z,sigma]=cells.slice(2).map(v=>/^[-+]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[-+]?\d+)?$/i.test(v)?Number(v):NaN);
  add(rows,seen,reference(cells[0],cells[1],e,n,z,sigma,where,geographic),where);
 }
 if(!rows.length)throw Error("Cần ít nhất một dòng điểm sau tiêu đề.");
 return rows;
}

export function readMobileSurveyBook(text:string,epsg:string,datum:string) {
 let data;
 try{data=JSON.parse(text.replace(/^\uFEFF/,""))}catch{throw Error("Tệp GeoJSON không hợp lệ.")}
 if(data?.type!=="FeatureCollection"||!Array.isArray(data.features)||data.features.length>4096)throw Error("Cần bản xuất GeoJSON Mobile, tối đa 4.096 đối tượng.");
 const rows:PhotoReference[]=[];
 const seen=new Set<string>();
 for(const [i,f] of data.features.entries()){
  const p=f?.properties;
  if(p?.photo_ref_version===undefined)continue;
  const where="Đối tượng "+(i+1);
  if(f.type!=="Feature"||f.geometry?.type!=="Point"||p.photo_ref_version!==1)throw Error(where+" · Loại mốc hoặc phiên bản không được hỗ trợ.");
  const xy=f.geometry.coordinates;
  if(!Array.isArray(xy)||xy.length!==2||!xy.every(Number.isFinite)||Math.abs(xy[0])>180||Math.abs(xy[1])>90)
   throw Error(where+" · Vị trí điểm bản đồ WGS 84 không hợp lệ.");
  if(typeof p.photo_epsg!=="number"||!Number.isInteger(p.photo_epsg)||typeof p.photo_datum!=="string"||!validPhotoFrame(String(p.photo_epsg),p.photo_datum))
   throw Error(where+" · Hệ tọa độ hoặc mốc cao độ trong sổ không hợp lệ.");
  if(String(p.photo_epsg)!==epsg||p.photo_datum.trim()!==datum.trim())throw Error(where+" · Mốc "+p.photo_id+" dùng EPSG:"+p.photo_epsg+" · "+p.photo_datum+". Kiểm tra hệ tọa độ và mốc cao độ của mô hình.");
  add(rows,seen,reference(p.photo_id,p.photo_role,p.photo_e,p.photo_n,p.photo_z,p.photo_sigma_m,where),where);
 }
 if(!rows.length)throw Error("Chưa có mốc đo ảnh. Trên bản đồ Mobile, chọn một điểm rồi mở Mốc đo ảnh để nhập số liệu khảo sát.");
 return {rows,skipped:data.features.length-rows.length};
}
