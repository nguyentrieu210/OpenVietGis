import {useEffect, useRef, useState} from "react";
import {Button} from "@openvietgis/ui-react/arco";
import {IconArrowLeft} from "@openvietgis/ui-react/arco-icons";
import {Brand} from "./Brand";
import * as maplibregl from "maplibre-gl";
import "maplibre-gl/dist/maplibre-gl.css";

// Shared presentation entry: local web development now; Tauri host adapter later.
const initialCenter: [number, number] = [106.7, 11];
export default function App({onHome}: {onHome: () => void}) {
  const canvas = useRef<HTMLDivElement>(null);
  const map = useRef<maplibregl.Map | null>(null);
  const [layerPanel, setLayerPanel] = useState(true);
  const [camera, setCamera] = useState({lon: initialCenter[0], lat: initialCenter[1], zoom: 6});
  const [mapReady, setMapReady] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!canvas.current) return;
    let instance: maplibregl.Map | undefined;
    try {
      instance = new maplibregl.Map({
        container: canvas.current,
        center: initialCenter, zoom: 6,
        style: {version: 8, sources: {}, layers: [{id: "background", type: "background", paint: {"background-color": "#dce7eb"}}]},
        attributionControl: false,
      });
      map.current = instance;
      instance.addControl(new maplibregl.NavigationControl(), "top-right");
      const update = () => {
        const p = instance!.getCenter();
        setCamera({lon: p.lng, lat: p.lat, zoom: instance!.getZoom()});
      };
      instance.on("move", update);
      instance.on("load", () => setMapReady(true));
      const resize = new ResizeObserver(() => instance?.resize());
      resize.observe(canvas.current);
      return () => {resize.disconnect(); instance?.remove(); map.current = null;};
    } catch {
      instance?.remove();
      map.current = null;
      setError("WebGL không khả dụng trên thiết bị này.");
    }
  }, []);
  return (
    <main className="lab-shell">
      <header className="topbar">
        <Button type="text" icon={<IconArrowLeft />} onClick={onHome}>Trang chủ</Button><Brand compact /><span className="lab-label">Frontend Lab</span>
        <span className="spacer" />
        <span className="dev-indicator">LOCAL · 8080</span>
      </header>
      <nav className="toolbar" aria-label="Công cụ bản đồ">
        <Button type={layerPanel ? "primary" : "secondary"} aria-pressed={layerPanel} onClick={() => setLayerPanel(v => !v)}>Lớp dữ liệu</Button>
        <Button disabled={!mapReady} onClick={() => map.current?.easeTo({center: initialCenter, zoom: 6, bearing: 0, pitch: 0})}>Về vị trí mặc định</Button>
        <span className="muted">Không gian thử nghiệm UI Web / Desktop</span>
      </nav>
      <section className="workspace">
        {layerPanel && <aside className="sidebar"><h2>Lớp dữ liệu</h2><p>Chưa kết nối dự án hoặc nguồn bản đồ.</p><p className="muted">Frontend mới độc lập, chưa thay thế hệ thống hiện tại.</p></aside>}
        <section className="map-shell" aria-label="Bản đồ thử nghiệm">
          <div ref={canvas} className="map-canvas" />
          <div className="map-notice">{error || "Bản đồ nền trống · Sẵn sàng tích hợp nguồn dữ liệu"}</div>
        </section>
      </section>
      <footer className="statusbar"><span>EPSG:4326 · tọa độ hiển thị</span><span>{camera.lon.toFixed(5)}, {camera.lat.toFixed(5)} · Zoom {camera.zoom.toFixed(1)}</span></footer>
    </main>
  );
}
