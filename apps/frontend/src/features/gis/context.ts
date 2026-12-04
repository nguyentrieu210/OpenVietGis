import {createContext, useContext, type RefObject} from "react";
import type {WorkbenchFeatureContext} from "../../feature-panels";
import type {SpatialLayer} from "../../project-data";
import type {WorkbenchLayer} from "../../WorkbenchLayerTree";
import type {Map as MapSurface} from "../../../../web-next/src/map-surface";
import type {useMapDraft} from "./use-map-draft";
import type {FormValues} from "../../../../web-next/src/attributes/attribute-form-layout";
import type {DraftHistory} from "../../../../web-next/src/editing/sketch-history";
import type {StudioRow} from "../../../../web-next/src/studio-contract";
import type {MapSelectionMode} from "../../../../web-next/src/map-selection";

export type EditDraft = {layer: string; source: string; fid: string; content: string; schema: string;
  values: FormValues; point: string; originalPoint: string; original: FormValues;
  shape?: DraftHistory<NonNullable<StudioRow["geometry"]>>; originalShape?: NonNullable<StudioRow["geometry"]>};
export type PrintSettings = {id:string;title:string;paper:string;orientation:string;format:"pdf"|"png";dpi:150|300;coverage:string;ids:string};
export const initialPrintSettings: PrintSettings = {id:"",title:"",paper:"A4",orientation:"landscape",format:"pdf",dpi:150,coverage:"",ids:""};
export type GeometryAction="create"|"split"|"merge"|"move_batch"|"rotate"|"offset";
export type EditToolRequest={pin:string;kind:GeometryAction|"vertex"|"stop";fid?:string};
export type MapToolMode="distance"|"area"|"identify"|"navigation"|"compare"|"temporal";
export type GisWorkspace = WorkbenchFeatureContext & {
  mapToolMode: MapToolMode|null;
  editToolRequest:EditToolRequest|null;
  consumeEditToolRequest:(request:EditToolRequest)=>void;
  snapEnabled:boolean;
  setSnapEnabled:(enabled:boolean)=>void;
  reportGeometryHistory:(actions:DraftCommands|null)=>void;
  reportGeometryMode:(mode:GeometryAction|null)=>void;
  setMapToolMode: (mode:MapToolMode|null)=>void;
  navigationImport: File|null;
  stageNavigationImport: (file:File|null)=>void;
  preferTiles:boolean;
  setPreferTiles:(value:boolean)=>void;
  access: {full: boolean; write: boolean};
  entries: ReadonlyMap<string, WorkbenchLayer>;
  pick: (layer: string, fid: string, mode?: MapSelectionMode) => void;
  clearSelection: () => void;
  selectFeatures: (layer:string,fids:string[],mode:MapSelectionMode)=>void;
  selection: ReadonlySet<string>;
  applySelection: (layer: SpatialLayer, before: ReadonlySet<string>, next: Set<string>) => void;
  surface: RefObject<MapSurface | null>;
  snapRows: RefObject<ReadonlyMap<string,StudioRow>>;
  reportHistory: (actions:DraftCommands|null)=>void;
  mapDraft: ReturnType<typeof useMapDraft>;
  editDraft: EditDraft | null;
  setEditDraft: (draft: EditDraft | null) => void;
  editBusy: boolean;
  setEditBusy: (busy: boolean) => void;
  printSettings: RefObject<PrintSettings>;
  printInFlight: RefObject<boolean>;
};
export type DraftCommands = {account:string;org:string;project:string;undo?:()=>void;redo?:()=>void};
export const GisContext = createContext<GisWorkspace | null>(null);
export const GeometryEditorVisible=createContext(false);
export function useGis() {
  const state = useContext(GisContext);
  if (!state) throw Error("Chưa mở dự án.");
  return state;
}
export const canRead = (entry: WorkbenchLayer | undefined) =>
  !!entry?.layer.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized);
export const pinKey = (entry: WorkbenchLayer) => JSON.stringify([entry.layer.id, entry.layer.source_id,
  entry.layer.source.content_revision, entry.layer.source.schema_revision]);
export function readPins(entry: WorkbenchLayer) {
  return {content_revision: entry.layer.source.content_revision, schema_revision: entry.layer.source.schema_revision,
    include_geometry: true, response_crs: 4326} as const;
}
export const errorText = (reason: unknown) => reason instanceof Error ? reason.message : String(reason);
