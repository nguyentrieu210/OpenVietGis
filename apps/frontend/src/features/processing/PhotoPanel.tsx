import {useEffect, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import {photoProviders} from "./PhotoCapabilities";

export function PhotoPanel({lang}: WorkbenchFeatureContext) {
  const vi = lang === "vi";
  const [check, setCheck] = useState(0);
  const [status, setStatus] = useState<"loading" | "web" | "failed" | "native">("loading");
  const [result, setResult] = useState<ReturnType<typeof photoProviders>>();
  useEffect(() => {
    let active = true;
    if (!("__TAURI__" in window)) {
      setStatus("web");
      return;
    }
    setStatus("loading");
    import("../../../../web-next/src/desktop/transport")
      .then(({desktop}) => desktop.capabilities()).then(photoProviders)
      .then(caps => {
        if (active) { setResult(caps); setStatus("native"); }
      }).catch(() => { if (active) setStatus("failed"); });
    return () => { active = false; };
  }, [check]);
  const availability = (supported: boolean) => supported
    ? (vi ? "Sẵn sàng" : "Available") : (vi ? "Chưa khả dụng" : "Unavailable");
  return <section className="desk-toolbox-runner">
    <h3>{vi ? "Tái dựng ảnh UAV" : "UAV reconstruction"}</h3>
    {status === "loading" && <p role="status">{vi ? "Đang kiểm tra Desktop…" : "Checking Desktop…"}</p>}
    {status === "web" && <p>{vi ? "Mở tài liệu dự án ảnh trong Desktop Studio để chọn ảnh cục bộ, đặt GCP và chạy tái dựng." : "Open a photo project document in Desktop Studio to select local images, place GCPs and run reconstruction."}</p>}
    {status === "failed" && <p role="alert">{vi ? "Không xác minh được capability của cửa sổ Desktop." : "Could not verify capabilities for this Desktop window."}</p>}
    {status === "native" && result && <>
      <dl className="desk-toolbox-result">
        <dt>Sparse</dt><dd>{availability(result.sparse.available)} {result.sparse.reason}</dd>
        <dt>Dense</dt><dd>{availability(result.dense.available)} {result.dense.reason}</dd>
        <dt>{vi ? "Nhập sparse" : "Import sparse"}</dt><dd>{availability(result.importSparse)}</dd>
      </dl>
      <p>{vi ? "Chọn tài liệu ảnh đang mở trong Desktop Studio để xử lý bằng handle của dự án cục bộ." : "Select the open photo document in Desktop Studio to process images with its local project handle."}</p>
    </>}
    {(status === "native" || status === "failed") && <Button size="small" onClick={() => setCheck(n => n + 1)}>
      {vi ? "Kiểm tra lại" : "Check again"}
    </Button>}
  </section>;
}
