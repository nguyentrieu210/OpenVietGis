import type {CatalogCommandId} from "@openvietgis/ui-react/commands";

export const semanticByAlias: Readonly<Partial<Record<string,CatalogCommandId>>> = {
  OPEN: "project.open",
  UNDO: "edit.undo",
  REDO: "edit.redo",
  LAYERS: "view.layers",
  ATTR: "view.attributes",
  IMPORT: "layer.import_geojson",
  EXPORT: "layer.export_geojson",
  TOOLBOX: "workspace.processing",
  PLUGIN: "workspace.plugins",
  LAYOUT: "workspace.layout"
};

export const aliasBySemanticId = new Map(Object.entries(semanticByAlias).map(([alias, id]) => [id, alias]));
