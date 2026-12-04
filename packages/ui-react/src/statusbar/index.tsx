import type {ReactNode,Ref,HTMLAttributes} from 'react';
import '../workbench-shell.css';
/** Direct-child status regions preserve legacy layout and native controls. */
export function WorkbenchStatusRegion(props:HTMLAttributes<HTMLElement>){return <footer {...props}/>;}
/** A common status region; domain-specific status and controls remain in the host. */
export function WorkbenchStatusBar({label,hostRef,end,children,className}:{label:string;hostRef?:Ref<HTMLDivElement>;end?:ReactNode;children?:ReactNode;className?:string}){
 return <WorkbenchStatusRegion className={'ovg-statusbar '+(className??'')} aria-label={label}><div className="ovg-statusbar-content" ref={hostRef}>{children}</div>{end&&<div className="ovg-statusbar-end">{end}</div>}</WorkbenchStatusRegion>;
}
