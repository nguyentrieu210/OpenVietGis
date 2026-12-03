import type {ButtonHTMLAttributes, ComponentRef, HTMLAttributes, KeyboardEvent, ReactNode, RefObject} from "react";
import {useCallback, useLayoutEffect, useRef} from "react";
import {defaultRangeExtractor, useVirtualizer, type Virtualizer} from "@tanstack/react-virtual";
import {Button, Input} from "../arco";
import {IconClose, IconSearch} from "../arco-icons";
export {normalizeCrsSearch as layerSearchText} from "./model";

/** Keep the active control mounted during scroll, including an inline rename.
 * Group/layer bodies have different heights when a symbol legend is expanded. */
export function useProjectLayerWindow(
  scroll: RefObject<HTMLDivElement | null>, rows: readonly {key: string}[],
) {
  const getItemKey = useCallback((index: number) => rows[index]!.key, [rows]);
  const enabled = rows.length > 100;
  const virtual = useVirtualizer({
    count: rows.length, getItemKey, enabled, estimateSize: () => 32, overscan: 6,
    getScrollElement: () => scroll.current,
    rangeExtractor: range => {
      const indexes = defaultRangeExtractor(range);
      const focus = document.activeElement?.closest<HTMLElement>("[data-layer-window-key]");
      if (focus && scroll.current?.contains(focus)) {
        const index = rows.findIndex(row => row.key === focus.dataset.layerWindowKey);
        if (index >= 0 && !indexes.includes(index)) return [...indexes, index].sort((a, b) => a - b);
      }
      return indexes;
    },
  });
  const pendingFocus = useRef<string | null>(null);
  function focusLayer(id: string) {
    const button = scroll.current?.querySelector<HTMLButtonElement>(
      '[data-layer-id="' + CSS.escape(id) + '"] .qgis-layer-name',
    );
    if (button) {
      button.focus();
      pendingFocus.current = null;
      return;
    }
    const index = rows.findIndex(row => row.key === "layer:" + id);
    if (enabled && index >= 0) {
      pendingFocus.current = id;
      virtual.scrollToIndex(index, {align: "auto"});
    }
  }
  useLayoutEffect(() => {
    const id = pendingFocus.current;
    if (id === null) return;
    const button = scroll.current?.querySelector<HTMLButtonElement>(
      '[data-layer-id="' + CSS.escape(id) + '"] .qgis-layer-name',
    );
    if (button) {
      pendingFocus.current = null;
      button.focus({preventScroll: true});
    } else if (!rows.some(row => row.key === "layer:" + id)) {
      pendingFocus.current = null;
    }
  });
  return {enabled, virtual, focusLayer};
}

export function ProjectLayerWindow<T extends {key: string}>({rows, virtual, renderRow}: {
  rows: readonly T[];
  virtual: Virtualizer<HTMLDivElement, Element>;
  renderRow: (row: T) => ReactNode;
}) {
  return <div style={{position: "relative", height: virtual.getTotalSize()}}>
    {virtual.getVirtualItems().map(item => {
      const row = rows[item.index]!;
      return <div key={row.key} ref={virtual.measureElement} data-index={item.index}
        data-layer-window-key={row.key} style={{position: "absolute", top: 0,
          insetInline: 0, transform: `translateY(${item.start}px)`}}>
        {renderRow(row)}
      </div>;
    })}
  </div>;
}

export function LayerFilter({value, onChange, children}: {
  value: string;
  onChange: (value: string) => void;
  children?: ReactNode;
}) {
  const input = useRef<ComponentRef<typeof Input>>(null);
  return <div className="qgis-filter ovg-project-layer-filter">
    <Input ref={input} size="small" prefix={<IconSearch/>} aria-label="Lọc lớp theo tên" placeholder="Lọc lớp theo tên…" value={value} onChange={onChange}/>
    {value && <Button size="small" type="text" aria-label="Xóa lọc lớp" title="Xóa lọc lớp" icon={<IconClose/>} onClick={() => {onChange(""); input.current?.focus()}}/>}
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
