import {visibleModal} from "../hosted-dialog";
import React,{useEffect,useRef,useState} from "react";
import {createPortal} from "react-dom";
import {resolveCommand,searchRibbonCommands} from "../commands/discovery";
import {aliases,commandDisabledReason,type CoreCommand} from "../commands/host-command";
import "./host-menu.css";
// Menus ordered like QGIS (Project, Edit, View, Layer, Settings, Plugins, Vector, Raster, …, Processing); unknown commands keep their own group.
const QGIS_MENUS:Record<string,string[]>={"Dự án":["OPEN","SAVE","VIEW","HISTORY","RELOAD","LAYOUT","PRINTCLASSIC"],"Biên tập":["UNDO","REDO","EDIT","POINT","LINE","POLYGON","MOVE","VERTEX","SPLIT","MERGE","ATTR_EDIT","ATTR_FORM","BULK","ERASE","DELSEL","EDITHISTORY","SNAP"],"Hiển thị":["ZI","ZO","ZE","ZL","ZS","ZOOM","PAN","SELRECT","SELPOLY","CLR","DESELECT","DIST","AREA","END","ESC","BASE","TILES","LAYERS","MAPPAN","MAPSELECT","MAPVIEW","IDENTIFYALL","TEMPORAL"],"Lớp":["ADD","NEWLAYER","LA","WMS","LAYER","LABEL","STYLE","ATTR","UP","DOWN","HIDE","SHOW","IMPORT","EXPORT"],"Thiết lập":["CRS","WORKSPACE","OPS"],"Plugin":["PLUGIN","FIELD","REVIEW"],"Vector":["BUFFER","CLIP","DISSOLVE","DIFFERENCE","INTERSECTION","UNION","FEATURE_DIFFERENCE","FEATURE_INTERSECTION","FEATURE_UNION","REPROJECT","SPATIALJOIN","SYMDIFF","MERGELAYERS","CENTROIDS","CONVEXHULL","SIMPLIFYLAYER","SMOOTH","DENSIFY","LINEINTERSECT","COUNTPOINTS","NEARESTJOIN","POINTSALONG","LOCATEALONG","DBSCAN","KMEANS","VORONOI","DELAUNAY","DISTMATRIX","HOTSPOT","HEATMAP","IDW","KRIGING","SPLITLAYER","TOPOCHECK","QUERY","TOPOLOGY","SCHEMA","CALC","JOIN","STATS"],"Raster":["RASTER","RASTERCALC","RASTERCLIP","MOSAIC","RESAMPLE","RASTERWARP","RECLASS","RGB","NDVI","NDWI","NDBI","SENTINEL","CHANGE","ZONAL","SLOPE","ASPECT","HILLSHADE","CURVATURE","CONTOUR","PROFILE","VIEWSHED","FLOWDIR","FLOWACC","WATERSHED","STREAMS","CUTFILL","DEMPOINTS","RASTERIZE","POLYGONIZE","TERRAIN","GEOREF"],"CAD":["DXF","COGO","SURVEY","ORTHO","OSNAP"],"Xử lý":["TOOLBOX","MODELER","JOBS"]};
const QGIS_MENU_OF=new Map(Object.entries(QGIS_MENUS).flatMap(([menu,aliases])=>aliases.map(a=>[a,menu] as const)));
const QGIS_RANK=new Map(Object.values(QGIS_MENUS).flatMap(a=>a.map((x,i)=>[x,i] as const)));
const menuTopics:Record<string,string>={"Dự án":"Lưu, góc nhìn, lịch sử và in bản đồ","Biên tập":"Vẽ, sửa hình học, thuộc tính và hoàn tác","Hiển thị":"Phóng to, chọn, đo đạc và bản đồ nền","Lớp":"Thêm, tạo, ký hiệu, nhãn và bảng thuộc tính","Thiết lập":"Hệ tọa độ và tùy chỉnh","Plugin":"Plugin, thực địa và cộng tác","Vector":"Xử lý vector, trường dữ liệu và thống kê","Raster":"Phân tích ảnh, chỉ số và địa hình","CAD":"Công cụ CAD, DXF và trắc địa","Xử lý":"Hộp công cụ, Modeler và tác vụ","Khác":"Lệnh của plugin và công cụ đối tác"};
interface RibbonProps {
 sharedPalette?:boolean;
 commands:CoreCommand[];
 enabled?:boolean;
 onCommand?:(command:CoreCommand)=>void;
 contextKey?:string;
 includeCommand?:(command:CoreCommand)=>boolean;
}
export function WorkbenchCommandMenu({commands,enabled=true,onCommand,contextKey,includeCommand,sharedPalette=false}:RibbonProps){
 commands=commands.map(c=>({...c,group:QGIS_MENU_OF.get(c.alias)??c.ribbonGroup??(c.group==="Plugin"?"Plugin":"Khác")})).sort((a,b)=>(QGIS_RANK.get(a.alias)??99)-(QGIS_RANK.get(b.alias)??99));
 const [group,setGroup]=useState(""),[query,setQuery]=useState(""),[pos,setPos]=useState({x:0,y:0});
 const [sub,setSub]=useState<{id:string;x:number;y:number}|null>(null);const subTrigger=useRef<HTMLButtonElement|null>(null),subMenu=useRef<HTMLDivElement>(null);
 const contextCommands=includeCommand?commands.filter(includeCommand):commands;
 const present=new Set(contextCommands.map(c=>c.group));
 const groups=[...Object.keys(menuTopics).filter(g=>present.has(g)),...Array.from(present).filter(g=>!Object.hasOwn(menuTopics,g))];
 const root=useRef<HTMLDivElement>(null),menu=useRef<HTMLDivElement>(null);
 const trigger=useRef<HTMLButtonElement|null>(null),search=useRef<HTMLInputElement>(null);
 const close=(restore=false)=>{setSub(null);setGroup("");setQuery("");if(restore)trigger.current?.focus({preventScroll:true})};
 useEffect(()=>{setGroup("");setQuery("");setSub(null)},[contextKey]);
 useEffect(()=>{if(!enabled){setGroup("");setQuery("")}else if(group){const target=search.current?.getClientRects().length?search.current:menu.current?.querySelector<HTMLButtonElement>(".core-menu-items button:not(:disabled)")??menu.current;target?.focus({preventScroll:true})}},[group,enabled]);
 useEffect(()=>{const outside=(e:PointerEvent)=>{if(!root.current?.contains(e.target as Node)&&!menu.current?.contains(e.target as Node))close()};const key=(e:KeyboardEvent)=>{if(e.key==="Escape"&&menu.current){e.stopImmediatePropagation();e.preventDefault();if(subMenu.current){setSub(null);subTrigger.current?.focus()}else close(true)}};const resize=()=>close();document.addEventListener("pointerdown",outside);window.addEventListener("keydown",key,true);window.addEventListener("resize",resize);return()=>{document.removeEventListener("pointerdown",outside);window.removeEventListener("keydown",key,true);window.removeEventListener("resize",resize)}},[]);
 const menuKeys=(e:React.KeyboardEvent<HTMLDivElement>)=>{
  if(e.nativeEvent.isComposing)return;
  if(e.key==="Enter"&&e.target===search.current){
   const match=resolveCommand(items,query,aliases);
   if(match){e.preventDefault();choose(match)}
   return;
  }
  if(e.key==="ArrowLeft"&&subMenu.current){e.preventDefault();setSub(null);subTrigger.current?.focus();return}if(!["ArrowDown","ArrowUp","Home","End"].includes(e.key)||e.altKey||e.ctrlKey||e.metaKey)return;
  if((e.key==="Home"||e.key==="End")&&e.target===search.current)return;
  const options=Array.from((subMenu.current??menu.current)?.querySelectorAll<HTMLButtonElement>(subMenu.current?"button:not(:disabled)":".core-menu-items button:not(:disabled)")??[]);
  if(!options.length)return;const at=options.indexOf(document.activeElement as HTMLButtonElement);
  const next=e.key==="Home"?0:e.key==="End"?options.length-1:e.key==="ArrowDown"?(at+1)%options.length:(at<=0?options.length-1:at-1);
  e.preventDefault();options[next]?.focus();
 };
 const items=searchRibbonCommands(group==="Tìm lệnh"?commands:contextCommands.filter(c=>c.group===group),query,aliases);
 const open=(e:React.MouseEvent<HTMLButtonElement>,g:string)=>{if(!enabled||visibleModal())return;if(group===g){close(true);return}trigger.current=e.currentTarget;const r=e.currentTarget.getBoundingClientRect();setPos({x:Math.max(8,Math.min(r.left,innerWidth-Math.min(g==="Tìm lệnh"?420:340,innerWidth-16)-8)),y:r.bottom+5});setSub(null);setQuery("");setGroup(g)};
 const pluginGroups=new Map<string,{name:string;commands:CoreCommand[]}>();
 if(group==="Plugin")for(const c of items){if(!c.pluginMenu)continue;const p=c.pluginMenu,g=pluginGroups.get(p.id)??{name:p.name,commands:[]};g.commands.push(c);pluginGroups.set(p.id,g)}
 const current=sub?pluginGroups.get(sub.id):undefined;
 const openSub=(id:string,el:HTMLButtonElement,focus=false)=>{const r=el.getBoundingClientRect(),w=Math.min(280,innerWidth-16),right=r.right+3,x=right+w<=innerWidth-8?right:Math.max(8,r.left-w-3);subTrigger.current=el;setSub({id,x,y:Math.max(8,Math.min(r.top,innerHeight-280))});if(focus)requestAnimationFrame(()=>subMenu.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus())};
 const choose=(c:CoreCommand)=>{
  if(c.disabled||!enabled)return;
  close(true);
  if(onCommand)onCommand(c);
  else window.dispatchEvent(new CustomEvent("ovg:menu-command",{detail:c.alias}));
 };
 const renderCommand=(c:CoreCommand,nested=false)=><button key={c.alias} type="button" onPointerEnter={()=>{if(!nested)setSub(null)}} role={nested?(c.pluginMenu?.checked!==undefined?"menuitemcheckbox":"menuitem"):undefined} aria-checked={nested?c.pluginMenu?.checked:undefined} disabled={c.disabled} title={c.disabled?commandDisabledReason(c):c.hint??c.label} onClick={()=>choose(c)}><span className="core-menu-command">{nested&&<span className="ovg-menu-check" aria-hidden="true">{c.pluginMenu?.checked?"✓":""}</span>}<b>{nested?c.pluginMenu?.label??c.label:c.label}</b>{(c.hint||group==="Tìm lệnh")&&<small>{c.hint??c.group}</small>}</span>{!nested&&!c.pluginMenu&&<code title={c.alias}>{c.alias}</code>}</button>;
 return <div className="core-ribbon" data-testid="gis-ribbon" ref={root}>{!contextKey&&!sharedPalette&&<div className="core-ribbon-group core-ribbon-search-trigger"><button type="button" aria-expanded={group==="Tìm lệnh"} onClick={e=>open(e,"Tìm lệnh")}><span aria-hidden="true">⌕ </span>Tìm công cụ</button></div>}{groups.map(g=><div key={g} className="core-ribbon-group"><button type="button" className={group===g?"active":""} aria-expanded={group===g} onClick={e=>open(e,g)}>{g}</button></div>)}{enabled&&group&&createPortal(<div ref={menu} tabIndex={-1} onKeyDown={menuKeys} className={"core-ribbon-menu core-ribbon-menu-fixed"+(group==="Tìm lệnh"?"":" is-dropdown")} style={{left:pos.x,top:pos.y,maxHeight:Math.max(160,innerHeight-pos.y-12)}} role="region" aria-label={"Menu "+group}><header><div><strong>{group}</strong><small>{menuTopics[group]??"Tìm nhanh mọi công cụ GIS Core"}</small></div><button aria-label="Đóng menu" onClick={()=>close(true)}>×</button></header><div className="core-menu-search"><input ref={search} aria-label="Tìm công cụ" placeholder="Tìm chức năng hoặc mã lệnh…" value={query} onChange={e=>setQuery(e.target.value)} /><small>{items.length} lệnh · {items.filter(c=>!c.disabled).length} khả dụng</small></div><div className="core-menu-items" key={group+":"+query}>{items.filter(c=>group!=="Plugin"||!c.pluginMenu).map(c=>renderCommand(c))}{pluginGroups.size>0&&<div className="ovg-menu-separator"/>}{[...pluginGroups].map(([id,p])=><button key={id} className="ovg-plugin-sub-trigger" type="button" aria-haspopup="menu" aria-expanded={sub?.id===id} onPointerEnter={e=>{if(sub?.id!==id)openSub(id,e.currentTarget)}} onClick={e=>openSub(id,e.currentTarget,true)} onKeyDown={e=>{if(e.key==="ArrowRight"){e.preventDefault();openSub(id,e.currentTarget,true)}}}><span className="core-menu-command"><b>{p.name}</b></span><span aria-hidden="true">▸</span></button>)}{!items.length&&<p>Không tìm thấy công cụ.</p>}</div>{current&&sub&&<div ref={subMenu} className="ovg-plugin-submenu" role="menu" aria-label={current.name} style={{left:sub.x,top:sub.y,maxHeight:Math.max(80,innerHeight-sub.y-8)}}>{current.commands.map((c,i)=><React.Fragment key={c.alias}>{i>0&&c.pluginMenu?.section!==current.commands[i-1]?.pluginMenu?.section&&<div className="ovg-menu-separator"/>}{renderCommand(c,true)}</React.Fragment>)}</div>}</div>,document.body)}</div>
}
