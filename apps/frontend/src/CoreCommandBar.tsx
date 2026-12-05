// Source-compatible facade; shared UI owns command surfaces and dispatch.
import {WorkbenchCommandMenu} from "@openvietgis/ui-react/menubar";
import type {ComponentProps} from "react";
import {areaHasCommand,type MapArea} from "./adaptive-workbench";
export {CoreCommandBar,commandDisabledReason,type CoreCommand} from "@openvietgis/ui-react/commands/host";
type Props=Omit<ComponentProps<typeof WorkbenchCommandMenu>,"contextKey"|"includeCommand">&{area?:MapArea};
export function CoreRibbon({area,...props}:Props){
 return <WorkbenchCommandMenu {...props} {...(area?{contextKey:area,includeCommand:(command:import("@openvietgis/ui-react/commands/host").CoreCommand)=>areaHasCommand(area,command)}:{})}/>;
}
