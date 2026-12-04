import {useEffect, useMemo, useRef, useState} from "react";
import {getMap, getMapOperation, saveMap, type ProjectMap, type SaveMapInput, type DefaultViewpointIntent} from "../../../../../packages/client-sdk/src/maps";
import {ApiError} from "../../../../../packages/client-sdk/src/http";
import {getCurrentUser} from "../../../../../packages/client-sdk/src/auth";
import {loadCsrfToken, type SpatialLayer, type workspaceClient} from "../../project-data";
import {defaultLayerStyle} from "../../WorkbenchLayerTree";
import {mapReferences, type LayerPatch} from "./map-draft";

type Catalog = {map: ProjectMap; layers: SpatialLayer[]};
type Draft = {base: ProjectMap; edits: Map<string, LayerPatch>; order: string[]; viewpoint: DefaultViewpointIntent};

export function useMapDraft(client: ReturnType<typeof workspaceClient>, catalog: Catalog | null, storageKey: string,
  account: string, writable: boolean, refresh: () => void) {
  const [draft, setDraft] = useState<Draft | null>(null);
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  const mounted = useRef(false);
  useEffect(()=>{mounted.current=true;return ()=>{mounted.current=false;};},[]);
  const [message, setMessage] = useState("");
  const [pending, setPending] = useState(() => {
    try {return sessionStorage.getItem(storageKey);} catch {return null;}
  });
  const map = catalog?.map;
  const {known, baseOrder, order, references} = useMemo(()=>{
    const refs = catalog?.map.configuration.layers ?? [];
    const known = new Set(catalog?.layers.map(l => l.id));
    const configured = new Set(refs.map(ref => ref.layer_id));
    const baseOrder = [...refs.map(ref => ref.layer_id).filter(id => known.has(id)).reverse(),
      ...[...known].filter(id => !configured.has(id))];
    const prior = new Set(draft?.order);
    const order = draft ? [...draft.order.filter(id=>known.has(id)), ...baseOrder.filter(id=>!prior.has(id))] : baseOrder;
    const references = draft ? mapReferences(refs, order, draft.edits, defaultLayerStyle) : refs;
    return {known, baseOrder, order, references};
  },[catalog,draft]);
  const stale = useMemo(()=>!!draft && (!map || draft.base.map_id!==map.map_id ||
    draft.base.configuration_revision!==map.configuration_revision ||
    (draft.base!==map && JSON.stringify(draft.base.configuration)!==JSON.stringify(map.configuration))),[draft,map]);
  const editable = !busy && !pending && !!map && !stale;

  function change(update: (d: Draft) => Draft) {
    if (!editable || lock.current || !map) return;
    setMessage("");
    setDraft(d => update(d ?? {base:map, edits: new Map(), order: baseOrder, viewpoint:{mode:"preserve"}}));
  }
  function patchLayers(ids: string[], patch: LayerPatch) {
    change(d => {
      const edits = new Map(d.edits);
      for (const id of ids.filter(id=>known.has(id))) {
        const old = edits.get(id);
        edits.set(id, {...old, ...patch, ...(patch.display && {display: {...old?.display, ...patch.display}})});
      }
      return {...d, edits};
    });
  }

  async function save() {
    if (!map || !writable || lock.current || (!pending && (!draft || stale))) return;
    lock.current = true;
    setBusy(true);
    setMessage("");
    let sent = false;
    try {
      const {organization_id: org, project_id: pid} = map;
      // Keep only receipt identity in tab storage. Protected attributes and styles stay in memory.
      const prior = sessionStorage.getItem(storageKey);
      let operation: string, revision: number;
      if (prior) {
        const p = JSON.parse(prior);
        if (p.map !== map.map_id || typeof p.operation !== "string" || !Number.isSafeInteger(p.revision)) throw Error("Sai phạm vi biên nhận.");
        operation = p.operation;
        revision = p.revision;
      } else {
        if (pending || !draft || stale) throw Error("Chưa xác định giao dịch bản đồ.");
        operation = crypto.randomUUID();
        revision = draft.base.configuration_revision;
      }
      const intent: SaveMapInput = {operation_id: operation, expected_revision: revision,
        basemap: map.configuration.basemap, default_viewpoint: draft?.viewpoint ?? {mode:"preserve"}, layers: references};
      if (!prior) {
        const [fresh,actor] = await Promise.all([getMap(client, org, pid),getCurrentUser(client)]);
        if(actor.id!==account || actor.status!=="active")throw Error("Phiên tài khoản đã đổi.");
        if (fresh.map_id !== map.map_id || fresh.organization_id !== org || fresh.project_id !== pid ||
          fresh.configuration_revision !== revision || JSON.stringify(fresh.configuration) !== JSON.stringify(map.configuration)) {
          refresh();
          throw Error("Phạm vi hoặc revision bản đồ đã thay đổi. Kiểm tra bản nháp trước khi lưu.");
        }
        await loadCsrfToken(client);
        if(!mounted.current)return;
        const record = JSON.stringify({map: map.map_id, operation, revision});
        sessionStorage.setItem(storageKey, record);
        setPending(record);
        sent = true;
      }
      const receipt = prior ? await getMapOperation(client, org, pid, operation) : await saveMap(client, org, pid, intent);
      if (receipt.map_id !== map.map_id || receipt.operation_id !== operation || receipt.configuration_revision !== revision + 1)
        throw Error("Biên nhận bản đồ không khớp.");
      sessionStorage.removeItem(storageKey);
      setPending(null);
      setDraft(null);
      setMessage("Đã xác nhận revision " + receipt.configuration_revision);
      refresh();
    } catch (error) {
      if (sent && error instanceof ApiError && [400,403,404,409,422].includes(error.status)) {
        sessionStorage.removeItem(storageKey);
        setPending(null);
        if(error.status===409 || error.status===403)refresh();
      }
      setMessage(error instanceof Error ? error.message : "Chưa xác nhận được kết quả.");
    } finally {lock.current = false; setBusy(false);}
  }
  return {order, references, stale, dirty: !!draft, pending, busy, writable, message, editable, patchLayers,
    viewpoint:draft?.viewpoint, setViewpoint:(viewpoint:DefaultViewpointIntent)=>{if(writable)change(d=>({...d,viewpoint}));},
    reorder: (next: string[]) => change(d => ({...d, order: next})),
    discard: () => {if (!lock.current && !pending) {setDraft(null); setMessage("");}}, save};
}
