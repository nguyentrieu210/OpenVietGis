import type {GeorefReceipt,PhotoProduct} from "../../platform/desktop";

/** SPEC 100: the vertical datum a dense receipt records, in Vietnamese. */
export function heightLabel(datum:string){
  if(datum==="WGS84 ellipsoidal")return "Cao ellipsoid";
  const geoid=/^orthometric, geoid grid ([0-9a-f]{64})$/.exec(datum);
  if(geoid)return `Cao thủy chuẩn (lưới geoid ${geoid[1]!.slice(0,12)}…)`;
  if(datum==="orthometric")return "Cao thủy chuẩn";
  // A GCP alignment carries the datum its user declared.
  return "Độ cao: "+datum;
}

/** The georeference of a dense product: its "Tối ưu camera" run or the GCP alignment. */
export function productSource(p:PhotoProduct){
  const source=p.optimized_id?"Tối ưu camera "+p.optimized_id.slice(0,8):"Căn chỉnh GCP";
  return `${source} · EPSG:${p.epsg} · ${heightLabel(p.vertical_datum)}`;
}

export function runLabel(r:GeorefReceipt){
  const {epsg,height}=r.report.output_crs;
  const kind=height==="ellipsoidal"?"Cao ellipsoid":r.report.geoid_sha256?"Cao thủy chuẩn (lưới geoid)":"Cao thủy chuẩn";
  return `Tối ưu camera ${r.job_id.slice(0,8)} · EPSG:${epsg} · ${kind}`;
}
