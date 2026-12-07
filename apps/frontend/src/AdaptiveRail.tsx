import {createContext,useContext,useId,type ReactNode} from "react";
import {Button,Tooltip} from "@openvietgis/ui-react/arco";
import {IconHome,IconPublic,IconPen,IconCamera,IconCodeSandbox,IconApps,IconRobot,IconSettings,IconSearch} from "@openvietgis/ui-react/arco-icons";
import {workAreas,railUtilities,type WorkArea,type RailUtility,type RailEntry} from "./adaptive-workbench";
import "@openvietgis/ui-react/workbench/styles/adaptive-workbench.css";

export const AdaptiveRailHost=createContext<HTMLElement|null>(null);
export function useAdaptiveRailHost(){return useContext(AdaptiveRailHost);}
const icons={home:IconHome,gis:IconPublic,cad:IconPen,flycam:IconCamera,"3d":IconCodeSandbox,plugin:IconApps,ai:IconRobot};
// An unavailable entry stays focusable (aria-disabled) so keyboard and screen-reader users still reach its reason.
function RailButton({id,label,caption,reason,pressed,active=false,onPress}:{id:RailEntry;label:string;caption:string;reason?:string;pressed?:boolean;active?:boolean;onPress:()=>void}){
 const Icon=icons[id],reasonId=useId();
 return <Tooltip position="right" trigger={["hover","focus"]} content={reason??caption}><span className="ovg-rail-hit"><Button type="text" aria-label={label} aria-pressed={pressed} aria-disabled={reason?true:undefined} aria-describedby={reason?reasonId:undefined} className={"ovg-rail-item"+(active?" active":"")} onClick={()=>{if(!reason)onPress()}}><Icon/><span>{label}</span></Button>{reason&&<span id={reasonId} hidden>{reason}</span>}</span></Tooltip>;
}
export function AdaptiveRail({active,onChoose,onUtility,unavailable,locked=false,settings,children}:{active:WorkArea;onChoose:(area:WorkArea)=>void;onUtility?:(utility:RailUtility)=>void;unavailable?:(entry:RailEntry)=>string|undefined;locked?:boolean;settings?:()=>void;children?:ReactNode}){
 return <nav className="ovg-adaptive-rail" aria-label="Phân hệ nghiệp vụ" data-adaptive-area={active}>
  <div className="ovg-rail-modes" role="group" aria-label="Không gian làm việc">{workAreas.map(item=>{
   const reason=unavailable?.(item.id)??(locked&&item.id!==active?"Hoàn tất thao tác đang thực hiện trước khi chuyển phân hệ.":undefined);
   return <RailButton key={item.id} {...item} reason={reason} pressed={active===item.id} active={active===item.id} onPress={()=>onChoose(item.id)}/>;
  })}</div>
  <div className="ovg-rail-end" role="group" aria-label="Tiện ích toàn hệ thống">{railUtilities.map(item=>{
   const reason=unavailable?.(item.id)??(locked?"Hoàn tất thao tác hiện tại.":!onUtility?"Chưa khả dụng trong không gian hiện tại.":undefined);
   return <RailButton key={item.id} {...item} reason={reason} onPress={()=>onUtility?.(item.id)}/>;
  })}{children}{settings&&<Tooltip position="right" content="Cài đặt giao diện"><Button type="text" className="ovg-rail-item" aria-label="Cài đặt" onClick={settings}><IconSettings/></Button></Tooltip>}</div>
 </nav>;
}
export function WorkbenchSearchButton({onClick,disabled}:{onClick:()=>void;disabled?:boolean}){
 return <Button type="text" className="ovg-workbench-search-button" icon={<IconSearch/>} disabled={disabled} onClick={onClick} aria-label="Tìm công cụ" title="Tìm công cụ · Ctrl+K" aria-keyshortcuts="Control+K Meta+K"><span className="ovg-header-search-label">Tìm công cụ</span><kbd>Ctrl K</kbd></Button>;
}
