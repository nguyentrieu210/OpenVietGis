// Source-compatible facade; shared UI owns command surfaces and dispatch.
import {WorkbenchCommandMenu} from "@openvietgis/ui-react/menubar";
import type {ComponentProps} from "react";
import {areaHasCommand,type MapArea} from "./adaptive-workbench";
export {CoreCommandBar,commandDisabledReason,type CoreCommand} from "@openvietgis/ui-react/commands/host";
type Props=Omit<ComponentProps<typeof WorkbenchCommandMenu>,"contextKey"|"includeCommand">&{area?:MapArea};
export function CoreRibbon({area,...props}:Props){
 return <WorkbenchCommandMenu {...props} contextKey={area} includeCommand={area?command=>areaHasCommand(area,command):undefined}/>;
}
