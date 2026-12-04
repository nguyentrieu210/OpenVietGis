import type {CatalogCommandId} from "@openvietgis/ui-react/commands";

// ID translations only. Labels, shortcuts, platforms and execution belong to CommandRegistry.
export function panelCommands(contributions: readonly string[]) {
  const bindings = new Map<string,CatalogCommandId>([
    ["layout","workspace.layout"], ["attributes","view.attributes"], ["layer-properties","layer.manage"]
  ]);
  const destinations: readonly [CatalogCommandId, readonly string[]][] = [
    ["workspace.plugins",["plugins"]], ["workspace.processing",["processing","processing-toolbox"]],
    ["workspace.cad",["cad","opencad-studio"]], ["workspace.3d",["scene3d","3d","scene-3d"]]
  ];
  for (const [command, ids] of destinations) {
    const panel = ids.find(id => contributions.includes(id));
    if (panel) bindings.set(panel,command);
  }
  return bindings;
}
