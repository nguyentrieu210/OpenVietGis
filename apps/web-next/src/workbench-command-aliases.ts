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
  LAYOUT: "workspace.layout",
  MAPSELECT: "map.select",
  ZI: "map.zoom_in",
  ZO: "map.zoom_out",
  IDENTIFYALL: "map.identify",
  DIST: "map.measure_distance",
  AREA: "map.measure_area",
  MAPVIEW: "map.compare",
  TEMPORAL: "map.temporal",
  SAVE: "map.save_configuration",
  RELOAD: "layer.refresh",
  EDITHISTORY: "edit.history",
  MODELER: "workspace.modeler",
  SURVEY: "workspace.survey",
  TOPOLOGY: "edit.topology",
  POINT: "edit.add_point",
  LINE: "edit.add_line",
  POLYGON: "edit.add_polygon",
  VERTEX: "edit.vertex",
  SPLIT: "edit.split",
  MERGE: "edit.merge",
  MOVE: "edit.move",
  SNAP: "edit.snap"
};

export const aliasBySemanticId = new Map(Object.entries(semanticByAlias).map(([alias, id]) => [id, alias]));
