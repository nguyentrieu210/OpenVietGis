import {useEffect, useLayoutEffect, useMemo, useRef} from "react";
import {CommandRegistry, commandCatalog, type CatalogCommandId, type CommandContext} from "@openvietgis/ui-react/commands";

type Bindings = Partial<Record<CatalogCommandId, (() => void) | null>>;
export function useDeskCommands(context: CommandContext, bindings: Bindings, modal: () => boolean) {
  const committed = useRef({context, bindings, modal});
  useLayoutEffect(() => {committed.current = {context, bindings, modal};});
  const registry = useMemo(() => {
    const result = new CommandRegistry();
    for (const spec of commandCatalog) {
      result.register({
        id:spec.id, labels:spec.labels, group:spec.group[context.locale], platforms:spec.platforms,
        documentTypes:spec.documentTypes, ...(spec.shortcut ? {shortcut:spec.shortcut} : {}),
        ...(spec.capability ? {capability:spec.capability} : {}), ...(spec.permission ? {permission:spec.permission} : {}),
        enabled:c => c.scope === context.scope && c.capabilities.has(spec.id),
        run:() => {
          const action = committed.current.bindings[spec.id];
          if (committed.current.context.scope !== context.scope || !action) throw Error("Command unavailable");
          action();
        }
      });
    }
    return result;
  }, [context.scope, context.locale]);
  const current = () => committed.current.context;
  useEffect(() => {
    const keyboard = (event: KeyboardEvent) => {
      if (committed.current.modal() || event.target instanceof HTMLElement && event.target.isContentEditable) return;
      void registry.keyboard(event, current);
    };
    window.addEventListener("keydown", keyboard);
    return () => window.removeEventListener("keydown", keyboard);
  }, [registry]);
  return {registry, current};
}
