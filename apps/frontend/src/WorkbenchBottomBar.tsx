import {useEffect, useId, useRef, useState, type KeyboardEvent, type RefObject} from "react";
import type {ApiClient} from "../../../packages/client-sdk/src/http";
import type {Map as MapSurface} from "../../web-next/src/map-surface";
import {geocodePlaces,goToPlace,placeTerm} from "./features/gis/map-tools/geocode";
import type {Place} from "../../web-next/src/navigation/navigation";
import {Input} from "@openvietgis/ui-react/arco";
import {IconFolder, IconSearch, IconStorage} from "@openvietgis/ui-react/arco-icons";
import "./workbench-bottom-bar.css";

type Entry = {id: string; name: string; open: () => void};
type MapView = {
  longitude: number;
  latitude: number;
  zoom: number;
  bearing: number;
  scale?: number;
  setZoom: (value: number) => void;
  setBearing: (value: number) => void;
};

type Props = {
  lang: "vi" | "en";
  projects: readonly Entry[];
  layers: readonly Entry[];
  map?: MapView;
  placeSearch?: {client: ApiClient; surface: RefObject<MapSurface|null>};
};

function searchText(value: string) {
  return value.toLowerCase().normalize("NFD").replace(/\p{Diacritic}/gu, "").replaceAll("đ", "d").trim();
}

function CameraInput({label, value, step, onApply}: {
  label: string; value: number; step: number; onApply: (value: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  function apply() {
    if (draft === null) return;
    const parsed = Number(draft);
    setDraft(null);
    if (draft.trim() && Number.isFinite(parsed) && parsed !== value) onApply(parsed);
  }
  return <label className="ovg-workbench-camera-control">
    <span>{label}</span>
    <input type="number" step={step} inputMode="decimal" value={draft ?? value.toFixed(2)}
      onChange={event => setDraft(event.currentTarget.value)} onBlur={apply}
      onKeyDown={event => {
        if (event.key === "Enter") {
          event.preventDefault();
          event.currentTarget.blur();
        } else if (event.key === "Escape" && draft !== null) {
          event.preventDefault();
          event.stopPropagation();
          setDraft(null);
        }
      }} />
  </label>;
}

export function WorkbenchBottomBar({lang, projects, layers, map, placeSearch}: Props) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const baseId = useId();
  const listId = `${baseId}-results`;
  const [expanded, setExpanded] = useState(false);
  const [query, setQuery] = useState("");
  const [focusedResult, setFocusedResult] = useState(0);
  const search = searchText(query);
  const term=placeSearch?placeTerm(query):null;
  const [places,setPlaces]=useState<Place[]>([]);
  const [placeStatus,setPlaceStatus]=useState("");
  const request=useRef<AbortController|null>(null);
  useEffect(()=>{
    setPlaces([]);setPlaceStatus("");
    return ()=>{request.current?.abort();request.current=null;};
  },[placeSearch?.client,placeSearch?.surface]);
  async function searchAddress(){
    if(term===null || !placeSearch || request.current)return;
    const controller=new AbortController();request.current=controller;
    setPlaces([]);setPlaceStatus(t("Đang tra địa chỉ…","Looking up address…"));
    try{
      const found=await geocodePlaces(placeSearch.client,term,controller.signal);
      if(controller.signal.aborted)return;
      setPlaces(found.items);setPlaceStatus(found.items.length?found.attribution:t("Không tìm thấy địa chỉ.","No matching address."));
    }catch{if(!controller.signal.aborted)setPlaceStatus(t("Kiểm tra địa chỉ (2–200 ký tự) hoặc thử lại dịch vụ.","Check the address (2–200 characters) or retry the service."));}
    finally{if(request.current===controller)request.current=null;}
  }
  const results = term!==null ? places.map((place,index)=>({id:String(index),kind:"place" as const,name:place.label,
    open:()=>{const m=placeSearch?.surface.current;if(m)goToPlace(m,place);}})) : [
    ...projects.map(project => ({...project, kind: "project" as const})),
    ...layers.map(layer => ({...layer, kind: "layer" as const}))
  ].filter(entry => searchText(entry.name).includes(search)).slice(0, 8);
  const active = Math.min(focusedResult, Math.max(0, results.length - 1));

  function openEntry(entry: Entry) {
    request.current?.abort();request.current=null;setPlaces([]);setPlaceStatus("");
    setExpanded(false);
    setQuery("");
    setFocusedResult(0);
    entry.open();
  }

  function locatorKey(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape" && expanded) {
      event.preventDefault();
      event.stopPropagation();
      setExpanded(false);
    } else if (event.key === "Enter" && expanded && results[active]) {
      event.preventDefault();
      openEntry(results[active]);
    } else if(event.key==="Enter" && expanded && term!==null){
      event.preventDefault();void searchAddress();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!expanded) {
        setExpanded(true);
        setFocusedResult(event.key === "ArrowUp" ? Math.max(0, results.length - 1) : 0);
      } else if (results.length > 0) {
        setFocusedResult((active + (event.key === "ArrowUp" ? -1 : 1) + results.length) % results.length);
      }
    }
  }

  const locatorLabel = t("Tìm dự án hoặc lớp dữ liệu", "Find projects or layers");
  const coordinates = new Intl.NumberFormat(lang === "vi" ? "vi-VN" : "en", {
    minimumFractionDigits: 5, maximumFractionDigits: 5, useGrouping: false
  });
  return <div className="ovg-workbench-bottom" aria-label={t("Trạng thái không gian làm việc", "Workspace status")}>
    <div className="ovg-workbench-locator" onBlur={event => {
      if (!event.currentTarget.contains(event.relatedTarget)) setExpanded(false);
    }}>
      <Input id="desk-project-layer-locator" prefix={<IconSearch aria-hidden="true" />} size="mini" role="combobox"
        aria-label={locatorLabel} aria-autocomplete="list"
        aria-expanded={expanded} aria-controls={expanded ? listId : undefined}
        aria-activedescendant={expanded && results.length ? `${listId}-${active}` : undefined}
        placeholder={locatorLabel} autoComplete="off" value={query}
        onFocus={() => setExpanded(true)} onClick={() => setExpanded(true)} onKeyDown={locatorKey}
        onChange={value => {request.current?.abort();request.current=null;setPlaceStatus("");setPlaces([]);setQuery(value);setFocusedResult(0);setExpanded(true);}} />
      {expanded && <div className="ovg-workbench-locator-menu">
        <div role="listbox" id={listId} aria-label={locatorLabel}>
          {results.map((entry, index) => <button type="button" role="option" tabIndex={-1}
            key={`${entry.kind}:${entry.id}`} id={`${listId}-${index}`} aria-selected={index === active}
            onPointerDown={event => event.preventDefault()} onMouseEnter={() => setFocusedResult(index)}
            onClick={() => openEntry(entry)}>
            {entry.kind === "project" ? <IconFolder aria-hidden="true" /> : <IconStorage aria-hidden="true" />}
            <span>{entry.name}</span>
            <small>{entry.kind==="place"?t("Địa điểm","Place"):entry.kind === "project" ? t("Dự án", "Project") : t("Lớp", "Layer")}</small>
          </button>)}
        </div>
        {term!==null ? <p role="status">{placeStatus || t("Nhấn Enter để gửi địa chỉ đến dịch vụ tìm kiếm.","Press Enter to look up this address.")}</p>
          : results.length===0 && <p role="status">{t("Không có dự án hoặc lớp phù hợp.","No matching projects or layers.")}</p>}
        {placeSearch && query==="" && <p>{t("Nhập place: và địa chỉ để tìm địa điểm.","Type place: followed by an address to find places.")}</p>}
      </div>}
    </div>
    {map ? <div className="ovg-workbench-camera" role="group" aria-label={t("Góc nhìn bản đồ", "Map view")}>
      <span title={t("Kinh độ, vĩ độ tại tâm bản đồ", "Longitude, latitude at map center")}>
        {t("Tọa độ", "Coordinates")} <strong>{coordinates.format(map.longitude)} · {coordinates.format(map.latitude)}</strong>
      </span>
      {map.scale != null && Number.isFinite(map.scale) && map.scale > 0 && <span>
        {t("Tỷ lệ", "Scale")} <strong>1 : {Math.round(map.scale).toLocaleString(lang === "vi" ? "vi-VN" : "en")}</strong>
      </span>}
      <CameraInput label={t("Thu phóng", "Zoom")} value={map.zoom} step={0.25} onApply={map.setZoom} />
      <CameraInput label={t("Góc xoay (°)", "Rotation (°)")} value={map.bearing} step={1} onApply={map.setBearing} />
      <span title="EPSG:4326">WGS 84</span>
    </div> : <span className="ovg-workbench-ready">{t("Sẵn sàng", "Ready")}</span>}
  </div>;
}

export default WorkbenchBottomBar;
