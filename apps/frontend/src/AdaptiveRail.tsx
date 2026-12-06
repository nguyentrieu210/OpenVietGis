import {createContext,useContext,type ReactNode} from "react";
import {Button,Tooltip} from "@openvietgis/ui-react/arco";
import {IconHome,IconPublic,IconPen,IconCamera,IconCodeSandbox,IconApps,IconRobot,IconSettings,IconSearch} from "@openvietgis/ui-react/arco-icons";
import {workAreas,railUtilities,type WorkArea,type RailUtility,type RailEntry} from "./adaptive-workbench";
import "@openvietgis/ui-react/workbench/styles/adaptive-workbench.css";

export const AdaptiveRailHost=createContext<HTMLElement|null>(null);
export function useAdaptiveRailHost(){return useContext(AdaptiveRailHost);}
const icons={home:IconHome,gis:IconPublic,cad:IconPen,flycam:IconCamera,"3d":IconCodeSandbox,plugin:IconApps,ai:IconRobot};
export function AdaptiveRail({active,onChoose,onUtility,unavailable,locked=false,settings,children}:{active:WorkArea;onChoose:(area:WorkArea)=>void;onUtility?:(utility:RailUtility)=>void;unavailable?:(entry:RailEntry)=>string|undefined;locked?:boolean;settings?:()=>void;children?:ReactNode}){
 return <nav className="ovg-adaptive-rail" aria-label="Phân hệ nghiệp vụ" data-adaptive-area={active}>
  <div className="ovg-rail-modes" role="group" aria-label="Không gian làm việc">{workAreas.map(item=>{
   const Icon=icons[item.id],reason=unavailable?.(item.id)??(locked&&item.id!==active?"Hoàn tất thao tác đang thực hiện trước khi chuyển phân hệ.":undefined);
   return <Tooltip key={item.id} position="right" content={reason??item.caption}><span className="ovg-rail-hit"><Button type="text" aria-label={item.label} aria-pressed={active===item.id} aria-disabled={!!reason} disabled={!!reason} className={"ovg-rail-item"+(active===item.id?" active":"")} onClick={()=>onChoose(item.id)}><Icon/><span>{item.label}</span></Button></span></Tooltip>;
  })}</div>
  <div className="ovg-rail-end" role="group" aria-label="Tiện ích toàn hệ thống">{railUtilities.map(item=>{
   const Icon=icons[item.id],reason=unavailable?.(item.id)??(locked?"Hoàn tất thao tác hiện tại.":!onUtility?"Chưa khả dụng trong không gian hiện tại.":undefined);
   return <Tooltip key={item.id} position="right" content={reason??item.caption}><span className="ovg-rail-hit"><Button type="text" aria-label={item.label} disabled={!!reason} className="ovg-rail-item" onClick={()=>onUtility?.(item.id)}><Icon/><span>{item.label}</span></Button></span></Tooltip>;
  })}{children}{settings&&<Tooltip position="right" content="Cài đặt giao diện"><Button type="text" className="ovg-rail-item" aria-label="Cài đặt" onClick={settings}><IconSettings/></Button></Tooltip>}</div>
 </nav>;
}
export function WorkbenchSearchButton({onClick,disabled}:{onClick:()=>void;disabled?:boolean}){
 return <Button type="text" className="ovg-workbench-search-button" icon={<IconSearch/>} disabled={disabled} onClick={onClick} aria-label="Tìm công cụ" title="Tìm công cụ · Ctrl+K" aria-keyshortcuts="Control+K Meta+K"><span className="ovg-header-search-label">Tìm công cụ</span><kbd>Ctrl K</kbd></Button>;
}
