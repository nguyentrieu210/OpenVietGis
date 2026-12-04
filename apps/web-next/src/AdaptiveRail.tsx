import {createContext,useContext,type ReactNode} from "react";
import {Button,Tooltip} from "@openvietgis/ui-react/arco";
import {IconHome,IconPublic,IconPen,IconCamera,IconCodeSandbox,IconStorage,IconPrinter,IconApps,IconRobot,IconSettings,IconSearch} from "@openvietgis/ui-react/arco-icons";
import {workAreas,type WorkArea} from "./adaptive-workbench";
import "@openvietgis/ui-react/workbench/styles/adaptive-workbench.css";

export const AdaptiveRailHost=createContext<HTMLElement|null>(null);
export function useAdaptiveRailHost(){return useContext(AdaptiveRailHost);}
const icons={home:IconHome,gis:IconPublic,cad:IconPen,flycam:IconCamera,"3d":IconCodeSandbox,data:IconStorage,layout:IconPrinter,plugin:IconApps,ai:IconRobot};
export function AdaptiveRail({active,onChoose,unavailable,locked=false,settings,children}:{active:WorkArea;onChoose:(area:WorkArea)=>void;unavailable?:(area:WorkArea)=>string|undefined;locked?:boolean;settings?:()=>void;children?:ReactNode}){
 return <nav className="ovg-adaptive-rail" aria-label="Phân hệ nghiệp vụ" data-adaptive-area={active}>
  <div className="ovg-rail-modes">{workAreas.map(item=>{
   const Icon=icons[item.id],reason=unavailable?.(item.id)??(locked&&item.id!==active?"Hoàn tất thao tác đang thực hiện trước khi chuyển phân hệ.":undefined);
   return <Tooltip key={item.id} position="right" content={reason??item.caption}><span className="ovg-rail-hit"><Button type="text" aria-label={item.label} aria-pressed={active===item.id} aria-disabled={!!reason} disabled={!!reason} className={"ovg-rail-item"+(active===item.id?" active":"")} onClick={()=>onChoose(item.id)}><Icon/><span>{item.label}</span></Button></span></Tooltip>;
  })}</div>
  <div className="ovg-rail-end">{children}{settings&&<Tooltip position="right" content="Cài đặt giao diện"><Button type="text" className="ovg-rail-item" aria-label="Cài đặt" onClick={settings}><IconSettings/></Button></Tooltip>}</div>
 </nav>;
}
export function WorkbenchSearchButton({onClick,disabled}:{onClick:()=>void;disabled?:boolean}){
 return <Button type="text" className="ovg-workbench-search-button" icon={<IconSearch/>} disabled={disabled} onClick={onClick} aria-label="Tìm công cụ" title="Tìm công cụ · Ctrl+K" aria-keyshortcuts="Control+K Meta+K"><span className="ovg-header-search-label">Tìm công cụ</span><kbd>Ctrl K</kbd></Button>;
}
