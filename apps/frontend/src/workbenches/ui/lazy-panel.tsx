import {lazy, Suspense, useState, type ComponentType} from "react";
import {WorkbenchPanelBoundary} from "@openvietgis/ui-react/panel-boundary";

export function lazyPanel<P extends object>(
  load: () => Promise<{default: ComponentType<P>}>,
  dismiss?: (props: P) => void,
) {
  const initial = lazy(load);
  return function DeferredPanel(props: P) {
    const [Panel, setPanel] = useState(() => initial);
    const close = dismiss && (() => dismiss(props));
    return <WorkbenchPanelBoundary onRetry={() => setPanel(() => lazy(load))} onDismiss={close}>
      <Suspense fallback={<div role="status" className="panel live-loading">
        Đang mở công cụ… {close && <button type="button" onClick={close}>Đóng</button>}
      </div>}>
        <Panel {...props}/>
      </Suspense>
    </WorkbenchPanelBoundary>;
  };
}
