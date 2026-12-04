import {useMemo, useRef, useState, type CSSProperties} from "react";
import {Button, Dropdown, Input, Menu} from "@openvietgis/ui-react/arco";
import {IconDown, IconFolder, IconMore, IconRight, IconSearch, IconBrush, IconFolderAdd, IconEye, IconFilter, IconCode, IconToBottom, IconToTop, IconMinusCircle} from "@openvietgis/ui-react/arco-icons";
import {LayerName, LayerVisibility, ProjectLayerRow, ProjectLayerWindow, layerSearchText, useProjectLayerWindow} from "@openvietgis/ui-react/gis";
import {buildLayerTree, layerIds, visibleTreeRows, flatten, type VisibleTreeRow} from "../../web-next/src/layer-tree";
import type {ProjectMap, SpatialLayer} from "./project-data";

export const defaultLayerStyle = {color: "#1971c2", opacity: .8, radius: 4, width: 2};

export type WorkbenchLayer = {
  layer: SpatialLayer;
  group: string;
  style: ProjectMap["configuration"]["layers"][number]["style"];
  canDisplay: boolean;
  canInspect: boolean;
  view: import("../../web-next/src/LayerProperties").LayerView;
  attributeDrawing: boolean;
};

type Props = {
  entries: ReadonlyMap<string, WorkbenchLayer>;
  order: readonly string[];
  visible: ReadonlySet<string>;
  selected: string | null;
  lang: "vi" | "en";
  setShown: (ids: string[], show: boolean) => void;
  move: (id: string, target: string) => void;
  select: (id: string) => void;
  inspect: (id: string) => void;
  canChange: boolean;
  canGroup: boolean;
  setGroup: (id:string,group:string) => void;
  openLayerPanel: (layer: string, panel: string) => void;
};

export function WorkbenchLayerTree({entries, order, visible, selected, lang, setShown, move, select, inspect, openLayerPanel, canChange, canGroup, setGroup}: Props) {
  const t = (vi: string, en: string) => lang === "vi" ? vi : en;
  const [query, setQuery] = useState("");
  const [searchOpen,setSearchOpen]=useState(false);
  const [onlyVisible,setOnlyVisible]=useState(false);
  const [groupEdit,setGroupEdit]=useState<{id:string;name:string}|null>(null);
  const active=selected?entries.get(selected):undefined;
  const editableLayer=!!active?.layer.capabilities.some(c=>c.name==="style"&&c.technical_supported&&c.available&&c.actor_authorized);
  const displayIds=order.filter(id=>entries.get(id)?.canDisplay);
  const [collapsed, setCollapsed] = useState(() => new Set<string>());
  const [dragged, setDragged] = useState<string | null>(null);
  const [target, setTarget] = useState<string | null>(null);
  const [menu, setMenu] = useState<string | null>(null);
  const treeRef = useRef<HTMLDivElement>(null);
  const roots = useMemo(() => buildLayerTree(order, id => entries.get(id)?.group), [entries, order]);
  const queryText = layerSearchText(query.trim());
  const rows = useMemo(() => visibleTreeRows(roots, path => !!queryText || !collapsed.has(path), id => {
    const entry = entries.get(id);
    return !!entry && (!onlyVisible || visible.has(id)) && (!queryText || layerSearchText(entry.layer.name + " " + entry.group).includes(queryText));
  }, !!queryText || onlyVisible), [roots, entries, queryText, collapsed,onlyVisible,visible]);
  const siblings = useMemo(() => {
    const groups = new Map<string, string[]>();
    const neighbors = new Map<string, {above?: string; below?: string}>();
    for (const id of order) {
      const group = entries.get(id)?.group ?? "";
      const ids = groups.get(group) ?? [];
      ids.push(id);
      groups.set(group, ids);
    }
    for (const ids of groups.values()) ids.forEach((id, index) => {
      neighbors.set(id, {above: ids[index - 1], below: ids[index + 1]});
    });
    return neighbors;
  }, [entries, order]);
  const navOrder = rows.flatMap(({node}) => {
    const entry=node.kind==="layer" ? entries.get(node.id) : undefined;
    return entry && (entry.canInspect || entry.layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized)) ? [entry.layer.id] : [];
  });
  const layerWindow = useProjectLayerWindow(treeRef, rows);

  function toggleGroup(path: string) {
    setCollapsed(previous => {
      const next = new Set(previous);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  }

  function clearDrag() {
    setDragged(null);
    setTarget(null);
  }

  function renderRow({node, depth}: VisibleTreeRow) {
    const indent = {paddingInlineStart: depth * 13};
    if (node.kind === "group") {
      const expanded = !!queryText || !collapsed.has(node.path);
      const eligible = layerIds(node).filter(id => entries.get(id)?.canDisplay);
      const checked = eligible.length > 0 && eligible.every(id => visible.has(id));
      const mixed = !checked && eligible.some(id => visible.has(id));
      const toggleLabel = (expanded ? t("Thu gọn ", "Collapse ") : t("Mở nhóm ", "Expand ")) + node.name;
      return <div role="treeitem" aria-level={depth + 1} aria-expanded={expanded} className="desk-tree-group" style={indent}>
        <button type="button" className="desk-tree-toggle" disabled={!!queryText} aria-label={toggleLabel}
          title={toggleLabel} onClick={() => toggleGroup(node.path)}>{expanded ? <IconDown/> : <IconRight/>}</button>
        <LayerVisibility group checked={checked} mixed={mixed} disabled={!eligible.length||!canChange}
          label={t("Hiển thị nhóm ", "Show group ") + node.path} onChange={() => {if(canChange)setShown(eligible, !checked);}}/>
        <IconFolder aria-hidden="true"/><span title={node.name}>{node.name}</span>
      </div>;
    }
    const entry = entries.get(node.id);
    if (!entry) return null;
    const {layer, group, style, canDisplay, canInspect} = entry;
    const id = layer.id;
    const {above, below} = (!queryText && siblings.get(id)) || {};
    const validDrop = !!dragged && dragged !== id && entries.get(dragged)?.group === group;
    const geometry = layer.source.schema.geometry_family;
    const symbol = {Point: "point", LineString: "line", Polygon: "polygon", mixed: "", unknown: "", unsupported: ""}[geometry];
    const symbolStyle = {"--layer-symbol": style.color, opacity: style.opacity} as CSSProperties;
    return <ProjectLayerRow id={id} level={depth + 1} selected={id === selected} style={indent}
      className={target === id ? "desk-tree-drop" : ""}
      onContextMenu={event => {event.preventDefault(); setMenu(id);}}
      onDragOver={event => {
        if (canChange && !queryText && validDrop) {event.preventDefault(); event.dataTransfer.dropEffect = "move"; setTarget(id);}
      }}
      onDragLeave={event => {if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setTarget(current => current === id ? null : current);}}
      onDrop={event => {
        if (canChange && dragged && validDrop && !queryText) {event.preventDefault(); move(dragged, id);}
        clearDrag();
      }}>
      <span className="desk-tree-indent" aria-hidden="true"/>
      <LayerVisibility checked={visible.has(id)} onChange={() => {if(canChange)setShown([id], !visible.has(id));}} label={layer.name}
        disabled={!canDisplay||!canChange} title={canDisplay ? undefined : t("Lớp chưa hiển thị được trên bản đồ", "This layer cannot be displayed on the map")}/>
      <span className={"desk-tree-symbol " + symbol} {...(symbol ? {style: symbolStyle} : {})} aria-hidden="true"/>
      <LayerName id={id} name={layer.name} title={layer.name} order={navOrder} disabled={!canInspect && !layer.capabilities.some(c=>c.name==="feature_read" && c.available && c.actor_authorized)}
        onNavigate={layerWindow.focusLayer} onClick={() => select(id)} onDoubleClick={()=>openLayerPanel(id,"layer-properties")}
        draggable={canChange&&!!(above || below)}
        onDragStart={event => {event.dataTransfer.setData("text/plain", id); event.dataTransfer.effectAllowed = "move"; setDragged(id);}}
        onDragEnd={clearDrag}
        onKeyDown={event => {
          if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
            event.preventDefault(); setMenu(id);
          } else if (event.altKey) {
            const next = event.key === "ArrowUp" ? above : event.key === "ArrowDown" ? below : undefined;
            if (canChange && next) {event.preventDefault(); move(id, next); layerWindow.focusLayer(id);}
          }
        }}/>
      <Dropdown trigger="click" position="br" popupVisible={menu === id}
        onVisibleChange={open => setMenu(current => open ? id : current === id ? null : current)}
        droplist={<Menu>
          <Menu.Item key="details" disabled={!canInspect} onClick={() => inspect(id)}>{t("Thông tin lớp", "Layer details")}</Menu.Item>
          <Menu.Item key="properties" disabled={!canInspect} onClick={() => openLayerPanel(id, "layer-properties")}>{t("Thuộc tính và ký hiệu", "Layer properties and style")}</Menu.Item>
          <Menu.Item key="attributes" disabled={!layer.capabilities.some(c => c.name === "feature_read" && c.available && c.actor_authorized)}
            onClick={() => openLayerPanel(id, "attributes")}>{t("Mở bảng thuộc tính", "Open attribute table")}</Menu.Item>
          <Menu.Item key="up" disabled={!canChange||!above} onClick={() => {if (above) move(id, above);}}>{t("Đưa lên", "Move up")}</Menu.Item>
          <Menu.Item key="down" disabled={!canChange||!below} onClick={() => {if (below) move(id, below);}}>{t("Đưa xuống", "Move down")}</Menu.Item>
        </Menu>}>
        <Button type="text" size="mini" icon={<IconMore/>}
          aria-label={t("Thao tác lớp ", "Layer actions ") + layer.name} title={t("Thao tác lớp", "Layer actions")}/>
      </Dropdown>
    </ProjectLayerRow>;
  }

  const label = t("Lọc lớp theo tên", "Filter layers by name");
  return <>
    <div className="qgis-layer-tools" role="toolbar" aria-label={t("Công cụ lớp", "Layer tools")}>
      <Button type="text" size="mini" className="qgis-tool-style" icon={<IconBrush/>} title={t("Ký hiệu và thuộc tính lớp", "Layer styling")} aria-label={t("Ký hiệu và thuộc tính lớp", "Layer styling")} disabled={!active?.canInspect} onClick={()=>selected&&openLayerPanel(selected,"layer-properties")}/>
      <Button type="text" size="mini" className="qgis-tool-group" icon={<IconFolderAdd/>} title={t("Tạo nhóm cho lớp đang chọn", "Group selected layer")} aria-label={t("Tạo nhóm cho lớp đang chọn", "Group selected layer")} disabled={!canGroup||!editableLayer} onClick={()=>selected&&setGroupEdit({id:selected,name:active?.group??""})}/>
      <Dropdown trigger="click" position="bl" droplist={<Menu>
        <Menu.Item key="show" disabled={!canChange||!displayIds.length} onClick={()=>setShown(displayIds,true)}>{t("Hiện tất cả lớp", "Show all layers")}</Menu.Item>
        <Menu.Item key="hide" disabled={!canChange||!displayIds.length} onClick={()=>setShown(displayIds,false)}>{t("Ẩn tất cả lớp", "Hide all layers")}</Menu.Item>
        <Menu.Item key="selected" disabled={!canChange||!active?.canDisplay} onClick={()=>selected&&setShown([selected],!visible.has(selected))}>{t("Bật/tắt lớp đang chọn", "Toggle selected layer")}</Menu.Item>
      </Menu>}><Button type="text" size="mini" className="qgis-tool-eye" icon={<IconEye/>} title={t("Hiển thị lớp", "Manage layer visibility")} aria-label={t("Hiển thị lớp", "Manage layer visibility")}><IconDown className="qgis-tool-caret"/></Button></Dropdown>
      <Dropdown trigger="click" position="bl" droplist={<Menu>
        <Menu.Item key="name" onClick={()=>{setSearchOpen(!searchOpen);if(searchOpen)setQuery("");}}>{t("Lọc theo tên lớp", "Filter by layer name")}</Menu.Item>
        <Menu.Item key="visible" onClick={()=>setOnlyVisible(!onlyVisible)}>{onlyVisible?t("Hiện mọi lớp trong cây", "Show all in tree"):t("Chỉ lớp đang hiển thị", "Only visible layers")}</Menu.Item>
        <Menu.Item key="clear" onClick={()=>{setQuery("");setSearchOpen(false);setOnlyVisible(false);}}>{t("Xóa bộ lọc", "Clear filter")}</Menu.Item>
      </Menu>}><Button type="text" size="mini" className="qgis-tool-filter" aria-pressed={searchOpen||onlyVisible} icon={<IconFilter/>} title={t("Lọc cây lớp", "Filter layer tree")} aria-label={t("Lọc cây lớp", "Filter layer tree")}><IconDown className="qgis-tool-caret"/></Button></Dropdown>
      <Button type="text" size="mini" className="qgis-tool-expression" icon={<IconCode/>} title={t("Thuộc tính và bộ lọc nâng cao", "Advanced layer filters")} aria-label={t("Thuộc tính và bộ lọc nâng cao", "Advanced layer filters")} disabled={!active?.canInspect} onClick={()=>selected&&openLayerPanel(selected,"layer-properties")}/>
      <Button type="text" size="mini" className="qgis-tool-expand" icon={<IconToBottom/>} title={t("Mở rộng tất cả nhóm", "Expand all groups")} aria-label={t("Mở rộng tất cả nhóm", "Expand all groups")} disabled={!roots.some(n=>n.kind==="group")} onClick={()=>setCollapsed(new Set())}/>
      <Button type="text" size="mini" className="qgis-tool-collapse" icon={<IconToTop/>} title={t("Thu gọn tất cả nhóm", "Collapse all groups")} aria-label={t("Thu gọn tất cả nhóm", "Collapse all groups")} disabled={!roots.some(n=>n.kind==="group")} onClick={()=>setCollapsed(new Set(flatten(roots).flatMap(n=>n.kind==="group"?[n.path]:[])))}/>
      <Button type="text" size="mini" className="qgis-tool-remove" icon={<IconMinusCircle/>} title={t("Ẩn lớp đang chọn khỏi bản đồ (không xóa nguồn)", "Hide selected layer without deleting its source")} aria-label={t("Ẩn lớp đang chọn khỏi bản đồ", "Hide selected layer from map")} disabled={!canChange||!active?.canDisplay||!selected||!visible.has(selected)} onClick={()=>selected&&setShown([selected],false)}/>
    </div>
    {groupEdit!==null && <form className="qgis-layer-group-form" onSubmit={e=>{e.preventDefault();const name=groupEdit.name.trim();if(selected===groupEdit.id&&canGroup&&editableLayer&&(!name||name.split("/").length<=4&&name.split("/").every(p=>p&&p===p.trim()))){setGroup(groupEdit.id,name);setCollapsed(new Set());setGroupEdit(null);}}}>
      <Input size="mini" autoFocus maxLength={200} value={groupEdit.name} onChange={name=>setGroupEdit(old=>old?{...old,name}:null)} aria-label={t("Tên nhóm lớp", "Layer group name")} placeholder={t("Nhóm/Nhóm con", "Group/Subgroup")}/>
      <Button htmlType="submit" size="mini" type="primary" disabled={selected!==groupEdit.id||!canGroup||!editableLayer||(!groupEdit.name.trim()&&!active?.group)}>{groupEdit.name.trim()?t("Tạo nhóm", "Group"):t("Bỏ nhóm", "Ungroup")}</Button>
      <Button size="mini" type="text" onClick={()=>setGroupEdit(null)}>{t("Hủy", "Cancel")}</Button>
    </form>}
    {searchOpen && <div className="desk-layer-filter">
      <Input size="mini" autoFocus allowClear prefix={<IconSearch/>} value={query} onChange={setQuery} aria-label={label} placeholder={label}/>
    </div>}
    <div ref={treeRef} className="desk-project-tree" role="tree" aria-label={t("Lớp dự án", "Project layers")}>
      {layerWindow.enabled ? <ProjectLayerWindow rows={rows} virtual={layerWindow.virtual} renderRow={renderRow}/> :
        rows.map(row => <div key={row.key}>{renderRow(row)}</div>)}
    </div>
    {!rows.length && <p role="status">{queryText ? t("Không tìm thấy lớp.", "No matching layers.") : t("Dự án chưa có lớp dữ liệu.", "This project has no layers yet.")}</p>}
  </>;
}
