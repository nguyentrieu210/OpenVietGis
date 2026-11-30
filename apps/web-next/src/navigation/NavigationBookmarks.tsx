import {useEffect, useRef, useState} from "react";
import {
  ApiError, getNavigationBookmarks, navigationBookmarkLimit, saveNavigationBookmarks,
  type ApiClient, type NavigationBookmark, type NavigationBookmarkSnapshot,
} from "@openvietgis/client-sdk";
import type {ProjectScope} from "@openvietgis/spatial-workspace/session";
import {placeTarget, type Place} from "./navigation";

function samePlace(bookmark: NavigationBookmark, place: Place): boolean {
  return bookmark.label === place.label && bookmark.source === place.source &&
    bookmark.point[0] === place.point[0] && bookmark.point[1] === place.point[1];
}

function newBookmark(place: Place): NavigationBookmark {
  const extent = placeTarget(place)?.extent;
  return {
    id: crypto.randomUUID(), label: place.label, point: place.point, source: place.source,
    ...(extent ? {extent: [...extent]} : {}),
    ...(place.attribution ? {attribution: place.attribution} : {}),
    ...(typeof place.osm_id === "number" && Number.isSafeInteger(place.osm_id) && place.osm_id > 0 ? {osm_id: place.osm_id} : {}),
    ...(place.osm_type ? {osm_type: place.osm_type} : {}),
  };
}

export function NavigationBookmarks({client, scope, place, onChoose}: {
  client: ApiClient;
  scope: ProjectScope;
  place: Place | null;
  onChoose: (place: Place) => void;
}) {
  const {organizationId, projectId} = scope;
  const [expanded, setExpanded] = useState(false);
  const [snapshot, setSnapshot] = useState<NavigationBookmarkSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);

  function accept(snapshot: NavigationBookmarkSnapshot, signal: AbortSignal) {
    signal.throwIfAborted();
    const owner = snapshot.scope;
    if (owner?.account_id !== scope.accountId || owner.organization_id !== organizationId ||
      owner.project_id !== projectId || snapshot.crs !== "EPSG:4326" || !Array.isArray(snapshot.items)) {
      throw Error("Navigation bookmark scope mismatch");
    }
    setSnapshot(snapshot);
  }

  async function run(action: (snapshot: NavigationBookmarkSnapshot) => NavigationBookmark[] | undefined) {
    if (pending.current) return;
    const controller = new AbortController();
    const {signal} = controller;
    pending.current = controller;
    setBusy(true);
    setMessage("");
    try {
      const current = await getNavigationBookmarks(client, organizationId, projectId, signal);
      accept(current, signal);
      const items = action(current);
      if (!items) return;
      try {
        const saved = await saveNavigationBookmarks(client, organizationId, projectId, {...current, items}, signal);
        accept(saved, signal);
        setMessage("Đã cập nhật địa điểm đã lưu.");
      } catch (error) {
        if (!(error instanceof ApiError && error.status === 409)) throw error;
        setSnapshot(null);
        const latest = await getNavigationBookmarks(client, organizationId, projectId, signal);
        accept(latest, signal);
        setMessage("Danh sách đã thay đổi ở phiên khác. Đã tải bản mới nhất.");
      }
    } catch (error) {
      if (signal.aborted) return;
      setSnapshot(null);
      setMessage(error instanceof ApiError && error.status === 422
        ? "Thông tin địa điểm vượt giới hạn lưu."
        : "Không thể truy cập địa điểm đã lưu trong dự án.");
    } finally {
      if (pending.current === controller) pending.current = null;
      if (!signal.aborted) setBusy(false);
    }
  }

  function save(candidate: Place) {
    void run(current => {
      if (current.items.some(bookmark => samePlace(bookmark, candidate))) {
        setMessage("Địa điểm này đã được lưu.");
        return;
      }
      if (current.items.length >= navigationBookmarkLimit) {
        setMessage("Bạn đã lưu tối đa 100 địa điểm trong dự án này.");
        return;
      }
      return [...current.items, newBookmark(candidate)];
    });
  }

  return <section className="ovg-navigation-bookmarks" aria-label="Dấu trang địa điểm cá nhân">
    <div className="live-actions">
      {place && <button type="button" disabled={busy} onClick={() => save(place)}>Lưu địa điểm</button>}
      <button type="button" aria-expanded={expanded} onClick={() => {
        setExpanded(!expanded);
        if (!expanded) void run(() => undefined);
      }}>Địa điểm đã lưu</button>
    </div>
    {busy && <small role="status">Đang tải danh sách địa điểm…</small>}
    {message && <small role="status">{message}</small>}
    {expanded && snapshot && (snapshot.items.length
      ? <ul aria-label="Địa điểm đã lưu">
        {snapshot.items.map(bookmark => <li key={bookmark.id}>
          <button type="button" className="live-search-result" disabled={busy} onClick={() => void run(current => {
            const saved = current.items.find(item => item.id === bookmark.id);
            if (saved) onChoose(saved);
          })}>{bookmark.label}</button>
          <button type="button" aria-label={"Xóa địa điểm " + bookmark.label} disabled={busy}
            onClick={() => void run(current => current.items.some(item => item.id === bookmark.id)
              ? current.items.filter(item => item.id !== bookmark.id) : undefined)}>Xóa</button>
        </li>)}
      </ul>
      : <small>Chưa lưu địa điểm nào trong dự án này.</small>)}
  </section>;
}
