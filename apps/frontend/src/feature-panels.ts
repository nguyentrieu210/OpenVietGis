import type {ComponentType} from "react";
import type {PanelSpec} from "@openvietgis/ui-react/workbench";
import type {Project, ProjectMap, SpatialLayer, workspaceClient} from "./project-data";

/** Presentation-only integration boundary for existing typed SDK/host consumers.
 * It does not grant permission, create a second command registry or own domain state. */
export type WorkbenchFeatureContext = {
  client: ReturnType<typeof workspaceClient>;
  project: Project;
  accountId: string;
  lang: "vi" | "en";
  map?: ProjectMap;
  layers: readonly SpatialLayer[];
  activeLayerId: string | null;
  selectedFeatureId?: string | null;
  selectLayer: (id: string) => void;
  refreshLayers: () => void;
  openPanel: (id: string) => void;
  closePanel: (id: string) => void;
};

export type WorkbenchFeaturePanel = {
  id: string;
  title: Record<"vi" | "en", string>;
  component: ComponentType<WorkbenchFeatureContext>;
  placement?: PanelSpec["placement"];
  referencePanel?: string;
  initialWidth?: number;
  initialHeight?: number;
  document?: boolean;
};

export type WorkbenchPanelRequest = {id: string};
