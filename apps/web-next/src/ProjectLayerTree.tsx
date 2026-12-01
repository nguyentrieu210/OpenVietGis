import type {ButtonHTMLAttributes, HTMLAttributes, KeyboardEvent, ReactNode} from "react";
import {useRef} from "react";
import {GisIcon} from "./GisIcon";

export function layerSearchText(value: string) {
  return value.normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[đĐ]/g, "d").toLowerCase();
}

export function LayerFilter({value, onChange, children}: {
  value: string;
  onChange: (value: string) => void;
  children?: ReactNode;
}) {
  const input = useRef<HTMLInputElement>(null);
  return <div className="qgis-filter ovg-project-layer-filter">
    <GisIcon name="search" size={15}/>
    <input ref={input} aria-label="Lọc lớp theo tên" placeholder="Lọc lớp theo tên…" value={value} onChange={event => onChange(event.target.value)}/>
    {value && <button type="button" aria-label="Xóa lọc lớp" onClick={() => {onChange(""); input.current?.focus()}}>×</button>}
    {children}
  </div>;
}

export function LayerVisibility({checked, mixed, onChange, label, group, onSolo, disabled, title}: {
  checked: boolean;
  mixed?: boolean;
  onChange: () => void;
  label: string;
  group?: boolean;
  onSolo?: () => void;
  disabled?: boolean;
  title?: string;
}) {
  return <label title={title} className={"live-layer qgis-check " + (group ? "studio-layer-group" : "")}>
    <input aria-label={label} type="checkbox" checked={checked} disabled={disabled}
      ref={el => {if (el) el.indeterminate = !!mixed}} onChange={onChange}
      onClick={event => {
        event.stopPropagation();
        if (event.altKey && onSolo) {event.preventDefault(); onSolo()}
      }}/>
  </label>;
}

export function ProjectLayerRow({id, level = 1, selected, className = "", children, ...events}: HTMLAttributes<HTMLDivElement> & {
  id: string;
  level?: number;
  selected: boolean;
}) {
  return <div {...events} data-layer-id={id} role="treeitem" aria-level={level} aria-selected={selected}
    className={"qgis-layer-row ovg-project-layer-row " + className}>{children}</div>;
}

export function LayerName({id, name, order, onNavigate, onKeyDown, ...button}: ButtonHTMLAttributes<HTMLButtonElement> & {
  id: string;
  name: string;
  order: readonly string[];
  onNavigate: (id: string, event: KeyboardEvent<HTMLButtonElement>) => void;
}) {
  function keyDown(event: KeyboardEvent<HTMLButtonElement>) {
    const key = event.key;
    if (event.altKey || !["ArrowUp", "ArrowDown", "Home", "End"].includes(key)) {
      onKeyDown?.(event);
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    const index = order.indexOf(id);
    const next = key === "Home" ? order[0] : key === "End" ? order.at(-1) : order[index + (key === "ArrowUp" ? -1 : 1)];
    if (next) onNavigate(next, event);
  }
  return <button type="button" {...button} className="qgis-layer-name" onKeyDown={keyDown}><span>{name}</span></button>;
}
