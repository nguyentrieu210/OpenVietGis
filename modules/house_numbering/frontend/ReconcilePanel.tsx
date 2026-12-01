import {
  importHouseNumberingEvidence,
  listHouseNumberingReconciliation,
  rebuildHouseNumberingReconciliation,
  resolveHouseNumberingCase,
  type HouseNumberingReconcileCase
} from "./api";
import { useState } from "react";
import { hnClient, uiError, withCsrf } from "./client";
import { useReloadable } from "./hooks";

type Props = { organizationId: string; projectId: string };

const importFormats = new Map([
  ["csv", "csv"], ["xlsx", "xlsx"], ["json", "geojson"], ["geojson", "geojson"],
  ["dxf", "dxf"], ["zip", "shapefile_zip"]
]);
const columns = {
  raw_number: "Cột số nhà", source_reference: "Cột tham chiếu nguồn",
  building_id: "Cột mã công trình", route_id: "Cột mã tuyến"
};
const reasons: Record<string, string> = {
  missing_number: "Thiếu số nhà", missing_source_reference: "Thiếu tham chiếu nguồn",
  invalid_confidence: "Mức tin cậy không hợp lệ", invalid_building_id: "Mã công trình không hợp lệ",
  invalid_route_id: "Mã tuyến không hợp lệ"
};
function parseMapping(value: string | Record<string,string>): Record<string,string> {
  if (typeof value !== "string") return value;
  try {
    const map = JSON.parse(value);
    if (map && typeof map === "object" && !Array.isArray(map) &&
        Object.values(map).every(v => typeof v === "string")) return map;
  } catch { /* Display the same correction for invalid syntax and invalid values. */ }
  throw new Error("Mỗi khóa trong bảng ghép cột cần ghép với một tên cột nguồn trong dấu ngoặc kép.");
}

export function ReconcilePanel(props: Props) {
  return <ProjectReconciliation key={`${props.organizationId}/${props.projectId}`} {...props} />;
}

function ProjectReconciliation({ organizationId, projectId }: Props) {
  const cases = useReloadable(() => listHouseNumberingReconciliation(hnClient, organizationId, projectId), [organizationId, projectId]);
  const [file, setFile] = useState<File | null>(null);
  const [origin, setOrigin] = useState("certificate");
  const [mapping, setMapping] = useState<string | Record<string,string>>(() =>
    Object.fromEntries(Object.keys(columns).map(key => [key,key])));
  const [sourceRef, setSourceRef] = useState("Nguồn nhập liệu");
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sourceCrs, setSourceCrs] = useState("");
  const [importing, setImporting] = useState(false);
  const [importNotice, setImportNotice] = useState("");
  const [importError, setImportError] = useState("");
  const [rejections, setRejections] = useState<Array<{row:number; reasons:string[]}>>([]);
  const [rejectionPage, setRejectionPage] = useState(0);
  const format = importFormats.get(file?.name.split(".").pop()?.toLowerCase() ?? "");
  const spatial = ["geojson", "shapefile_zip", "dxf"].includes(format ?? "");

  async function submitImport() {
    if (!file || !format || importing) return;
    setImportError(""); setImportNotice(""); setRejectionPage(0); setImporting(true);
    try {
      const sourceColumns = parseMapping(mapping);
      const result = await withCsrf(() => importHouseNumberingEvidence(hnClient, organizationId, projectId, {
        file, source_format: format, origin, mapping: sourceColumns, default_source_reference: sourceRef,
        ...(spatial ? {source_crs: Number(sourceCrs)} : {})
      }));
      const batch = result.batch;
      if (!result.replayed) setRejections(result.rejections);
      setImportNotice(`${result.replayed ? "Tệp đã được nhập trước đó." : "Đã nhập tệp."} Đã đọc ${batch.read_count} dòng, nhận ${batch.accepted_count}, loại ${batch.rejected_count}.`);
    } catch (err) {
      setImportError(await uiError(err));
    } finally { setImporting(false); }
  }

  async function mutation(action: () => Promise<void>) {
    setError(null); setNotice(null);
    try { await withCsrf(action); } catch (err) { setError(await uiError(err)); }
  }
  async function resolve(item: HouseNumberingReconcileCase, status: "resolved" | "ignored") {
    await mutation(async () => {
      await resolveHouseNumberingCase(hnClient, organizationId, projectId, item.id, {
        expected_revision: item.revision, status, resolution: status === "resolved" ? "Đã đối chiếu thủ công" : "Bỏ qua có chủ đích"
      });
      await cases.reload();
    });
  }

  return <>
    <section className="hn-card" aria-label="Nhập nguồn chứng cứ">
      <h2>Nhập nguồn chứng cứ</h2>
      <form onSubmit={(e) => { e.preventDefault(); void submitImport(); }} onChange={() => { setImportNotice(""); setImportError(""); setRejections([]); }}>
      <fieldset className="hn-form hn-import-fields" disabled={importing}>
        <label>Tệp chứng cứ<input type="file" accept=".csv,.xlsx,.geojson,.json,.dxf,.zip" required onChange={(e) => { setFile(e.target.files?.[0] ?? null); setSourceCrs(""); }} /></label>
        {file && !format && <p role="alert">Chọn tệp CSV, XLSX, GeoJSON, DXF hoặc Shapefile ZIP.</p>}
        {format === "csv" && <p>Ghép cột theo tên ở dòng đầu của CSV. Khi một ô chứa nhiều dòng văn bản, số dòng báo lỗi là dòng bắt đầu bản ghi trong tệp.</p>}
        {format === "dxf" && <p>Với TEXT và MTEXT trong không gian mô hình, ghép cột số nhà với raw_number. Với block INSERT, dùng tên thẻ ATTRIB của bản vẽ. Hai cột _x và _y giữ tọa độ chèn trong hệ nguồn.</p>}
        {format === "shapefile_zip" && <p>Ghép theo tên cột trong bảng DBF, ví dụ HOUSE_NUMB cho số nhà trong gói xuất từ Workbench. Với lớp điểm, có thể ghép _x hoặc _y để lấy tọa độ nguồn. Gửi kèm tệp CPG khi bảng thuộc tính dùng Windows-1258.</p>}
        {format === "xlsx" && <p>Nhập trang tính đầu tiên theo thứ tự trong Excel. Dùng tên cột ở dòng tiêu đề. Ô công thức dùng kết quả đã lưu trong tệp.</p>}
        {spatial && <label>Mã EPSG của tệp nguồn<input type="number" min="1" max="2147483647" step="1" required value={sourceCrs}
          placeholder="Ví dụ 4326" onChange={(e) => setSourceCrs(e.target.value)} /></label>}
        <label>Nguồn<select aria-label="Nguồn" value={origin} onChange={(e) => setOrigin(e.target.value)}><option value="certificate">Giấy chứng nhận</option><option value="cad">CAD</option><option value="survey">Khảo sát</option><option value="legacy">Dữ liệu cũ</option></select></label>
        <label>Tham chiếu nguồn<input value={sourceRef} onChange={(e) => setSourceRef(e.target.value)} /></label>
        {typeof mapping === "string"
          ? <label>Ghép cột nguồn (JSON)<textarea value={mapping} onChange={e => setMapping(e.target.value)} /></label>
          : Object.entries(columns).map(([key,label]) => <label key={key}>{label}<input value={mapping[key] ?? ""} onChange={e => {
              const next = {...mapping};
              if (e.target.value) next[key] = e.target.value; else delete next[key];
              setMapping(next);
            }} /></label>)}
        <button className="hn-btn secondary" type="button" onClick={() => {
          try {
            setMapping(typeof mapping === "string" ? parseMapping(mapping) : JSON.stringify(mapping, null, 2));
            setImportError("");
          } catch (err) { setImportError(err instanceof Error ? err.message : "Kiểm tra bảng ghép cột."); }
        }}>{typeof mapping === "string" ? "Ghép cột bằng biểu mẫu" : "Chỉnh bảng ghép bằng JSON"}</button>
        <button className="hn-btn" type="submit" disabled={!file || !format}>{importing ? "Đang nhập…" : "Nhập vào dự án"}</button>
      </fieldset></form>
      <div role="status">{importNotice}</div>
      {rejections.length > 0 && <details><summary>Dòng cần sửa ({rejections.length})</summary>
        <ul>{rejections.slice(rejectionPage * 20, (rejectionPage + 1) * 20).map(item =>
          <li key={item.row}>{spatial ? `Đối tượng ${item.row - 1}` : `Dòng ${item.row}`} · {item.reasons.map(code => reasons[code] ?? code).join(", ")}</li>)}</ul>
        {rejections.length > 20 && <div className="hn-actions">
          <button type="button" disabled={rejectionPage === 0} onClick={() => setRejectionPage(rejectionPage - 1)}>Trang trước</button>
          <span>Trang {rejectionPage + 1} / {Math.ceil(rejections.length / 20)}</span>
          <button type="button" disabled={(rejectionPage + 1) * 20 >= rejections.length} onClick={() => setRejectionPage(rejectionPage + 1)}>Trang sau</button>
        </div>}</details>}
      {importError && <p className="hn-error" role="alert">{importError}</p>}
    </section>
    <section className="hn-card">
      <div className="hn-actions"><h2 style={{marginRight:"auto"}}>Hàng đợi đối chiếu</h2><button className="hn-btn" type="button" onClick={() => void mutation(async () => { await rebuildHouseNumberingReconciliation(hnClient, organizationId, projectId, {}); await cases.reload(); setNotice("Đã rebuild hàng đợi."); })}>Rebuild</button></div>
      <table className="hn-table"><thead><tr><th>Nhóm</th><th>Building</th><th>Estimated</th><th>Trạng thái</th><th>Xử lý</th></tr></thead><tbody>{(cases.data?.items ?? []).map((item) => <tr key={item.id}><td>{item.case_class}</td><td>{item.building_id?.slice(0,8) ?? "Chưa ghép"}</td><td>{item.estimated ? "Có" : "Không"}</td><td>{item.status}</td><td>{item.status === "open" && <div className="hn-actions"><button className="hn-btn" type="button" onClick={() => void resolve(item,"resolved")}>Đã xử lý</button><button className="hn-btn secondary" type="button" onClick={() => void resolve(item,"ignored")}>Bỏ qua</button></div>}</td></tr>)}</tbody></table>
      {notice && <div className="hn-ok">{notice}</div>}{error && <div className="hn-error">{error}</div>}
    </section>
  </>;
}
