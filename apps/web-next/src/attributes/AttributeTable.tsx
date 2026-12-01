import type {ReactNode, Ref} from "react";
import {GisIcon} from "../GisIcon";
import {TableScrollRef} from "../ui/primitives";
import "./attribute-table.css";

interface Filter {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
}

export function AttributeTableToolbar({scope, beforeSearch, filter, summary, children}: {
  scope?: ReactNode;
  beforeSearch?: ReactNode;
  filter?: Filter;
  summary: ReactNode;
  children?: ReactNode;
}) {
  return <header className="ovg-attribute-toolbar">
    <GisIcon name="table"/><b>Bảng thuộc tính</b>{scope}{beforeSearch}
    {filter && <input aria-label="Lọc bảng thuộc tính" placeholder={filter.placeholder ?? "Tìm thuộc tính…"}
      value={filter.value} onChange={event => filter.onChange(event.target.value)}/>}
    <small>{summary}</small>{children}
  </header>;
}

export function AttributeGrid<T>({rows, rowKey, selected, open, canOpen, header, cells, scrollRef, window, columnCount}: {
  rows: readonly T[];
  rowKey: (row: T) => string;
  selected: (row: T) => boolean;
  open: (row: T) => void;
  canOpen?: (row: T) => boolean;
  header: ReactNode;
  cells: (row: T) => ReactNode;
  scrollRef?: Ref<HTMLDivElement>;
  window?: {start: number; end: number; top: number; bottom: number};
  columnCount: number;
}) {
  const start = window?.start ?? 0;
  function spacer(height: number) {
    return height > 0 && <tr aria-hidden="true"><td colSpan={columnCount} style={{height, padding: 0, border: 0}}/></tr>;
  }
  return <TableScrollRef ref={scrollRef} className="qgis-table-scroll attribute-grid-scroll ovg-attribute-scroll">
    <table aria-rowcount={rows.length + 1}><thead><tr>{header}</tr></thead><tbody>
      {spacer(window?.top ?? 0)}
      {rows.slice(start, window?.end).map((row, index) => {
        const enabled = canOpen?.(row) ?? true;
        return <tr key={rowKey(row)} aria-rowindex={start + index + 2} tabIndex={enabled ? 0 : -1}
          className={"live-table-row " + (selected(row) ? "selected" : "")}
          onClick={() => {if (enabled) open(row)}}
          onKeyDown={event => {if (enabled && event.key === "Enter" && event.target === event.currentTarget) {event.preventDefault(); open(row)}}}>
          {cells(row)}
        </tr>;
      })}
      {spacer(window?.bottom ?? 0)}
    </tbody></table>
  </TableScrollRef>;
}

export function AttributePager({first, previous, next, label}: {first?: () => void; previous?: () => void; next?: () => void; label: string}) {
  return <footer className="ovg-attribute-pager">
    <button type="button" disabled={!first} onClick={first}>Trang đầu</button>
    <button type="button" disabled={!previous} onClick={previous}>‹ Trang trước</button>
    <span>{label}</span>
    <button type="button" disabled={!next} onClick={next}>Trang sau ›</button>
  </footer>;
}
