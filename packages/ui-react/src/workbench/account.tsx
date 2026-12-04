import type {ReactNode} from "react";
import "./account.css";
/** Shared surface only: account identity, permissions and API actions stay in the host. */
export function WorkbenchAccountPopover({children}:{children:ReactNode}){
 return <div className="ovg-account-popover ovg-workbench-account" role="region" aria-label="Tài khoản">{children}</div>;
}
