import { useState } from "react";
import { createHouseNumberingExport, houseNumberingExportDownloadUrl, type HouseNumberingExport } from "./api";
import { hnClient, uiError, withCsrf } from "./client";

const publicFields = {
  building_id: "Mã công trình", house_number: "Số nhà", old_number: "Số cũ",
  proposed_number: "Số đề xuất", approved_number: "Số đã duyệt", route_name: "Tên tuyến",
  area_name: "Địa bàn", parcel_number: "Số thửa", state: "Trạng thái", crs: "Hệ tọa độ",
};
const restrictedFields = { name: "Tên người dân", contact: "Thông tin liên hệ" };
const formats = { csv: "CSV", geojson: "GeoJSON", dxf: "DXF", shapefile_zip: "Shapefile ZIP" };

export function ExportForm({ organizationId, projectId }: { organizationId: string; projectId: string }) {
  const [restricted, setRestricted] = useState(false);
  const [publicSelection, setPublicSelection] = useState(["building_id", "house_number", "route_name", "parcel_number"]);
  const [privateSelection, setPrivateSelection] = useState(["building_id"]);
  const [purpose, setPurpose] = useState("");
  const [format, setFormat] = useState<keyof typeof formats>("csv");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<HouseNumberingExport | null>(null);
  const [error, setError] = useState("");
  const fields = restricted ? privateSelection : publicSelection;
  const choices = restricted ? { ...publicFields, ...restrictedFields } : publicFields;

  function clearResult() {
    setResult(null);
    setError("");
  }
  async function submit() {
    if (busy || !fields.length || (restricted && !purpose.trim())) return;
    setBusy(true);
    clearResult();
    try {
      const file = await withCsrf(() => createHouseNumberingExport(hnClient, organizationId, projectId, {
        fields, output_format: format, include_private: restricted, purpose: restricted ? purpose.trim() : null,
      }));
      setResult(file);
    } catch (cause) {
      setError(await uiError(cause));
    } finally {
      setBusy(false);
    }
  }
  return <section className="hn-card" aria-labelledby="hn-export-heading">
    <h2 id="hn-export-heading">Xuất và bàn giao</h2>
    <form onSubmit={event => { event.preventDefault(); void submit(); }}>
      <fieldset disabled={busy}>
        <legend>Nội dung gói xuất</legend>
        <label><input type="checkbox" checked={restricted} onChange={event => {
          clearResult(); setRestricted(event.target.checked);
        }} /> Xuất dữ liệu hộ dân hạn chế</label>
        <div className="hn-checks">{Object.entries(choices).map(([key, label]) =>
          <label key={key}><input type="checkbox" checked={fields.includes(key)} onChange={event => {
            clearResult();
            const selected = event.target.checked;
            const update = restricted ? setPrivateSelection : setPublicSelection;
            update(current => selected ? [...current, key] : current.filter(field => field !== key));
          }} /> {label}</label>
        )}</div>
        <div className="hn-form">
          <label>Định dạng tệp<select value={format} onChange={event => {
            clearResult(); setFormat(event.target.value as keyof typeof formats);
          }}>{Object.entries(formats).map(([key, label]) => <option key={key} value={key}>{label}</option>)}</select></label>
          {restricted && <label>Mục đích xuất dữ liệu hạn chế<input required value={purpose}
            onChange={event => { clearResult(); setPurpose(event.target.value); }} /></label>}
          <button type="submit" className="hn-btn" disabled={!fields.length || (restricted && !purpose.trim())}>
            {busy ? "Đang tạo gói…" : "Tạo gói xuất"}
          </button>
        </div>
      </fieldset>
    </form>
    {restricted && format !== "csv" && <p className="hn-muted">Bản ghi hộ dân hạn chế không kèm tọa độ. Chọn CSV để bàn giao các trường đã chọn.</p>}
    {!restricted && format === "dxf" && <p className="hn-muted">DXF giữ tọa độ gốc. Chọn Số nhà hoặc Mã công trình để ghi nhãn bên cạnh điểm.</p>}
    {!restricted && format === "shapefile_zip" && <p className="hn-muted">Shapefile giữ tọa độ gốc của điểm đại diện cho từng nhà. Bảng DBF lưu tên cột tối đa 10 byte và giá trị văn bản tối đa 254 byte theo UTF-8.</p>}
    {error && <p role="alert" className="hn-error">{error}</p>}
    <div role="status">{result && <><p>Đã tạo gói {formats[format]} gồm {result.feature_count !== undefined
      ? `${result.feature_count} điểm từ ${result.record_count} bản ghi` : `${result.record_count} bản ghi`}.</p>
      <a className="hn-btn secondary" href={houseNumberingExportDownloadUrl(organizationId, projectId, result.artifact_id)}>
        Tải {result.filename}</a>
      <details><summary>Kiểm tra tệp tải xuống</summary><p>{result.byte_size} byte · SHA-256 <code>{result.sha256}</code></p></details>
    </>}</div>
  </section>;
}
