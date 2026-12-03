import type {ComponentProps} from "react";
// Lazy registry for native workbench feature modules.
// All runtime source modules live in the canonical frontend.
import {lazyPanel} from "./workbenches/ui/lazy-panel";
import "./workbenches/ui/tokens.css";
import "./workbenches/features/platform/platform.css";
export const Edit=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/EditingWorkbenchPage").EditingWorkbenchPage>>>(()=>import("./workbenches/features/platform/EditingWorkbenchPage").then(m=>({default:m.EditingWorkbenchPage})));
export const Query=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/QueryWorkbenchPage").QueryWorkbenchPage>>>(()=>import("./workbenches/features/platform/QueryWorkbenchPage").then(m=>({default:m.QueryWorkbenchPage})));
export const Process=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/ProcessingWorkbenchPage").ProcessingWorkbenchPanel>>>(()=>import("./workbenches/features/platform/ProcessingWorkbenchPage").then(m=>({default:m.ProcessingWorkbenchPanel})));
export const Cartography=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/CartographyWorkbenchPage").CartographyWorkbenchPage>>>(()=>import("./workbenches/features/platform/CartographyWorkbenchPage").then(m=>({default:m.CartographyWorkbenchPage})));
export const Hub=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/PlatformHubPage").PlatformHubPanel>>>(()=>import("./workbenches/features/platform/PlatformHubPage").then(m=>({default:m.PlatformHubPanel})));
export const Field=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/offline/OfflineFieldPage").OfflineFieldPage>>>(()=>import("./workbenches/features/offline/OfflineFieldPage").then(m=>({default:m.OfflineFieldPage})));

export const CadImport=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/CadImportPanel").CadImportPanel>>>(()=>import("./workbenches/features/platform/CadImportPanel").then(m=>({default:m.CadImportPanel})));
export const ExternalPreview=lazyPanel<NonNullable<ComponentProps<typeof import("./workbenches/features/platform/ExternalSourcePreview").ExternalSourcePreview>>>(()=>import("./workbenches/features/platform/ExternalSourcePreview").then(m=>({default:m.ExternalSourcePreview})));
