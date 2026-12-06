import { useState } from "react";
import type { Bounds, Draft, Feature, Geometry, Point } from "./offline-store";

export function OfflineMap({ bounds, view, setView, features, drafts, selection, select }: {
  bounds: Bounds; features: Feature[]; drafts: Draft[]; selection: string; select: (id: string) => void;
  view: Bounds; setView: (bounds: Bounds) => void;
}) {
  const [visible, setVisible] = useState(true);
  const [draftsVisible, setDraftsVisible] = useState(true);
  const points = drafts.filter(d => d.op_type === "create" && d.geometry);
  const width = view.max_x - view.min_x, height = view.max_y - view.min_y;
  function move(dx: number, dy: number) {
    setView({ min_x: view.min_x + dx * width, max_x: view.max_x + dx * width,
      min_y: view.min_y + dy * height, max_y: view.max_y + dy * height });
  }
  function zoom(factor: number) {
    const cx = (view.max_x + view.min_x) / 2, cy = (view.max_y + view.min_y) / 2;
    setView({ min_x: cx - width * factor / 2, max_x: cx + width * factor / 2,
      min_y: cy - height * factor / 2, max_y: cy + height * factor / 2 });
  }
  const point = ([x, y]: Point) => `${x},${-y}`;
  function shape(geometry: Geometry, color: string) {
    if (geometry.type === "Point") {
      const [x, y] = geometry.coordinates;
      return <circle cx={x} cy={-y} r={Math.min(width, height) / 80} style={{fill: color, stroke: "var(--ovg-ui-surface)"}} vectorEffect="non-scaling-stroke"/>;
    }
    if (geometry.type === "LineString") return <polyline points={geometry.coordinates.map(point).join(" ")} style={{stroke: color}} strokeWidth="3" fill="none" vectorEffect="non-scaling-stroke"/>;
    return <path d={geometry.coordinates.map(ring => "M" + ring.map(point).join(" L") + " Z").join(" ")}
      style={{stroke: color, fill: color}} strokeWidth="1.5" fillOpacity=".25" fillRule="evenodd" vectorEffect="non-scaling-stroke"/>;
  }
  return <section>
    <h3>Bản đồ khảo sát</h3>
    <div className="offline-controls">
      <button type="button" onClick={() => zoom(.5)}>Phóng to +</button>
      <button type="button" onClick={() => zoom(2)}>Thu nhỏ −</button>
      <button type="button" aria-label="Dịch sang trái" onClick={() => move(-.25, 0)}>←</button>
      <button type="button" aria-label="Dịch sang phải" onClick={() => move(.25, 0)}>→</button>
      <button type="button" aria-label="Dịch lên trên" onClick={() => move(0, .25)}>↑</button>
      <button type="button" aria-label="Dịch xuống dưới" onClick={() => move(0, -.25)}>↓</button>
      <button type="button" onClick={() => setView(bounds)}>Toàn vùng</button>
      <label><input type="checkbox" checked={visible} onChange={e => setVisible(e.target.checked)}/> Lớp đã tải</label>
      {points.length > 0 && <label><input type="checkbox" checked={draftsVisible} onChange={e=>setDraftsVisible(e.target.checked)}/> Điểm thêm trên thiết bị ({points.length})</label>}
    </div>
    <svg role="img" aria-label="Bản đồ đối tượng gói ngoại tuyến" data-testid="offline-map"
      viewBox={`${view.min_x} ${-view.max_y} ${width} ${height}`} className="offline-map">
      {visible && features.map(f => <g key={f.feature_id} onClick={() => select(f.feature_id)} style={{ cursor: "pointer" }}>
        <title>{f.feature_id}</title>{shape(f.geometry, selection === f.feature_id ? "var(--ovg-ui-warning)" : "var(--ovg-ui-success)")}
      </g>)}
      {draftsVisible && points.map(d => {
        const [x,y] = d.geometry!.coordinates;
        const r = Math.min(width, height) / 64;
        return <g key={d.feature_id} onClick={()=>select(d.feature_id)} style={{cursor:"pointer"}}>
          <title>{`Điểm thêm trên thiết bị · ${d.feature_id}`}</title>
          <path d={`M ${x} ${-y-r} l ${r} ${r} l ${-r} ${r} l ${-r} ${-r} Z`}
            style={{fill: selection===d.feature_id?"var(--ovg-ui-warning)":"var(--ovg-ui-primary)", stroke: "var(--ovg-ui-surface)"}} strokeWidth="1.5" vectorEffect="non-scaling-stroke"/>
        </g>;
      })}
    </svg>
  </section>;
}
