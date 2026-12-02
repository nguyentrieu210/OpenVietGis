/**
 * Strict reader for the one Arrow IPC shape the viewport route writes (SPEC 085 C2):
 * a schema, one uncompressed batch of (feature_id: Utf8, geometry: GeoArrow WKB) and EOS.
 * Anything else is rejected; it is not a general Arrow reader.
 */
import type { MapViewport, MapViewportFeature, MapViewportOptions } from "./maps";

export interface MapViewportScope {
  organizationId: string;
  projectId: string;
  layerId: string;
  options: MapViewportOptions;
}

export class MapViewportDecodeError extends TypeError {
  constructor(reason: string) {
    super("Invalid Arrow IPC viewport: " + reason);
    this.name = "MapViewportDecodeError";
  }
}

const MAX_BYTES = 2 * 1024 * 1024;
const MAX_FEATURES = 1000;
const MAX_POSITIONS = 20_000;
const MAX_FEATURE_POSITIONS = 4096;
const MAX_LATITUDE = 85.0511287798066;
// Arrow flatbuffer enum values (Message.fbs / Schema.fbs).
const METADATA_V5 = 4;
const SCHEMA_MESSAGE = 1;
const RECORD_BATCH_MESSAGE = 3;
const BINARY_TYPE = 4;
const UTF8_TYPE = 5;

function check(condition: unknown, reason: string): asserts condition {
  if (!condition) throw new MapViewportDecodeError(reason);
}

const text = (bytes: Uint8Array): string => new TextDecoder("utf-8", { fatal: true }).decode(bytes);

function int64(view: DataView, position: number): number {
  const value = Number(view.getBigInt64(position, true));
  check(Number.isSafeInteger(value) && value >= 0, "integer out of range");
  return value;
}

/** Just enough FlatBuffers to read Arrow message metadata. DataView bounds every access. */
class Table {
  constructor(private readonly view: DataView, private readonly position: number) {}

  /** Absolute position of a field, or 0 when it is absent (schema default). */
  private field(slot: number): number {
    const vtable = this.position - this.view.getInt32(this.position, true);
    const entry = 4 + slot * 2;
    if (entry >= this.view.getUint16(vtable, true)) return 0;
    const offset = this.view.getUint16(vtable + entry, true);
    return offset ? this.position + offset : 0;
  }

  private indirect(slot: number): number {
    const at = this.field(slot);
    return at ? at + this.view.getUint32(at, true) : 0;
  }

  has(slot: number): boolean { return this.field(slot) !== 0; }
  byte(slot: number): number { const at = this.field(slot); return at ? this.view.getUint8(at) : 0; }
  short(slot: number): number { const at = this.field(slot); return at ? this.view.getInt16(at, true) : 0; }
  long(slot: number): number { const at = this.field(slot); return at ? int64(this.view, at) : 0; }

  table(slot: number): Table {
    const at = this.indirect(slot);
    check(at, "missing table");
    return new Table(this.view, at);
  }

  vector(slot: number): { start: number; length: number } {
    const at = this.indirect(slot);
    if (!at) return { start: 0, length: 0 };
    const length = this.view.getUint32(at, true);
    check(length <= 16, "metadata vector too long");
    return { start: at + 4, length };
  }

  tables(slot: number): Table[] {
    const { start, length } = this.vector(slot);
    return Array.from({ length }, (_, index) => {
      const at = start + index * 4;
      return new Table(this.view, at + this.view.getUint32(at, true));
    });
  }

  /** Two consecutive int64 per element: FieldNode and Buffer structs. */
  pairs(slot: number): [number, number][] {
    const { start, length } = this.vector(slot);
    return Array.from({ length }, (_, index) =>
      [int64(this.view, start + index * 16), int64(this.view, start + index * 16 + 8)]);
  }

  string(slot: number): string {
    const at = this.indirect(slot);
    check(at, "missing string");
    const length = this.view.getUint32(at, true);
    check(at + 4 + length <= this.view.byteLength, "string out of bounds");
    return text(new Uint8Array(this.view.buffer, this.view.byteOffset + at + 4, length));
  }

  keyValues(slot: number): Map<string, string> {
    return new Map(this.tables(slot).map(entry => [entry.string(0), entry.string(1)]));
  }
}

const viewOf = (bytes: Uint8Array) => new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

/** One encapsulated IPC message; `header` is absent for the end-of-stream marker. */
function message(bytes: Uint8Array, offset: number) {
  const view = viewOf(bytes);
  check(view.getUint32(offset, true) === 0xffffffff, "missing continuation marker");
  const size = view.getInt32(offset + 4, true);
  const start = offset + 8;
  if (size === 0) return { type: 0, header: undefined, body: bytes.subarray(start, start), next: start };
  check(size > 0 && start + size <= bytes.byteLength, "truncated metadata");
  const metadata = viewOf(bytes.subarray(start, start + size));
  const root = new Table(metadata, metadata.getUint32(0, true));
  check(root.short(0) === METADATA_V5, "unsupported metadata version");
  const next = start + size + root.long(3);
  check(next <= bytes.byteLength, "truncated body");
  return { type: root.byte(1), header: root.table(2), body: bytes.subarray(start + size, next), next };
}

function checkField(field: Table | undefined, name: string, type: number): Map<string, string> {
  check(field && field.string(0) === name && field.byte(1) === 0 && field.byte(2) === type &&
    !field.has(4) && field.vector(5).length === 0, "unexpected field " + name);
  return field.keyValues(6);
}

function readContext(raw: string | undefined, scope: MapViewportScope): MapViewport["context"] {
  const context = JSON.parse(raw ?? "null") as MapViewport["context"] | null;
  check(context && context.organization_id === scope.organizationId &&
    context.project_id === scope.projectId && context.layer_id === scope.layerId &&
    typeof context.source_id === "string" && context.geometry_included === true, "scope mismatch");
  check(context.content_revision === scope.options.content_revision &&
    context.schema_revision === scope.options.schema_revision, "revision mismatch");
  const crs = context.response_crs;
  check(crs && crs.authority === "EPSG" && crs.code === 4326 && crs.coordinate_order === "xy" &&
    crs.x_axis === "longitude" && crs.y_axis === "latitude", "unexpected CRS");
  return context;
}

/** Little-endian XY Point, LineString or Polygon inside the display domain. */
function readWkb(wkb: Uint8Array, reference: MapViewportFeature["geometry"]["coordinate_reference"]) {
  const view = viewOf(wkb);
  let offset = 1;
  let positions = 0;
  const word = () => { const value = view.getUint32(offset, true); offset += 4; return value; };
  const part = (count: number): number[][] => {
    check(count >= 1 && positions + count <= MAX_FEATURE_POSITIONS, "geometry position bound");
    positions += count;
    let previous: number | undefined;
    return Array.from({ length: count }, () => {
      const x = view.getFloat64(offset, true);
      const y = view.getFloat64(offset + 8, true);
      offset += 16;
      check(Math.abs(x) <= 180 && Math.abs(y) <= MAX_LATITUDE &&
        (previous === undefined || Math.abs(previous - x) <= 180), "coordinate outside display domain");
      previous = x;
      return [x, y];
    });
  };
  check(view.getUint8(0) === 1, "geometry byte order");
  const kind = word();
  let geometry: MapViewportFeature["geometry"];
  if (kind === 1) {
    geometry = { type: "Point", coordinates: part(1)[0]!, coordinate_reference: reference };
  } else if (kind === 2) {
    geometry = { type: "LineString", coordinates: part(word()), coordinate_reference: reference };
  } else {
    check(kind === 3, "unsupported geometry type");
    const rings = word();
    check(rings >= 1 && rings <= 1024, "ring bound");
    geometry = { type: "Polygon", coordinates: Array.from({ length: rings }, () => part(word())),
      coordinate_reference: reference };
  }
  check(offset === wkb.byteLength, "trailing geometry bytes");
  return { geometry, positions };
}

function decode(bytes: Uint8Array, scope: MapViewportScope): MapViewport {
  check(bytes.byteLength <= MAX_BYTES, "byte limit");
  const first = message(bytes, 0);
  check(first.type === SCHEMA_MESSAGE && first.header && first.body.byteLength === 0, "missing schema");
  check(first.header.short(0) === 0, "big-endian stream");
  const fields = first.header.tables(1);
  check(fields.length === 2, "unexpected column count");
  checkField(fields[0], "feature_id", UTF8_TYPE);
  const extension = checkField(fields[1], "geometry", BINARY_TYPE);
  check(extension.get("ARROW:extension:name") === "geoarrow.wkb" &&
    (JSON.parse(extension.get("ARROW:extension:metadata") ?? "null") as { crs?: unknown } | null)?.crs === "OGC:CRS84",
    "unexpected geometry encoding or CRS");

  const metadata = first.header.keyValues(2);
  check(metadata.get("ovg.viewport.version") === "1", "unsupported viewport version");
  const context = readContext(metadata.get("ovg.viewport.context"), scope);
  const limitation = JSON.parse(metadata.get("ovg.viewport.limitation") ?? "0") as MapViewport["limitation"];
  check(limitation === null || limitation === "feature_limit" || limitation === "position_limit" ||
    limitation === "byte_limit", "unknown limitation");
  check(metadata.get("ovg.viewport.complete") === String(limitation === null), "inconsistent completion");

  const batch = message(bytes, first.next);
  check(batch.type === RECORD_BATCH_MESSAGE && batch.header && !batch.header.has(3), "missing or compressed batch");
  const rows = batch.header.long(0);
  const limit = scope.options.limit ?? 500;
  check(rows <= Math.min(limit, MAX_FEATURES) && (limitation !== "feature_limit" || rows === limit), "feature limit");
  const nodes = batch.header.pairs(1);
  check(nodes.length === 2 && nodes.every(([length, nulls]) => length === rows && nulls === 0), "unexpected nulls or length");
  const buffers = batch.header.pairs(2).map(([offset, length]) => {
    check(offset + length <= batch.body.byteLength, "buffer out of bounds");
    return batch.body.subarray(offset, offset + length);
  });
  check(buffers.length === 6, "unexpected buffer count");

  // Per column: validity (ignored, null_count is 0), int32 offsets, data.
  const column = (index: number): Uint8Array[] => {
    const offsets = viewOf(buffers[index * 3 + 1]!);
    const data = buffers[index * 3 + 2]!;
    let start = rows ? offsets.getInt32(0, true) : 0;
    check(start === 0, "unexpected first offset");
    return Array.from({ length: rows }, (_, row) => {
      const end = offsets.getInt32((row + 1) * 4, true);
      check(end >= start && end <= data.byteLength, "invalid offsets");
      const value = data.subarray(start, end);
      start = end;
      return value;
    });
  };
  const ids = column(0);
  const geometries = column(1);
  let previous = "";
  let total = 0;
  const items = ids.map((raw, row): MapViewportFeature => {
    const id = text(raw);
    check(/^[A-Za-z0-9_-]{1,128}$/.test(id) && id > previous, "invalid or unordered feature identity");
    previous = id;
    const { geometry, positions } = readWkb(geometries[row]!, context.response_crs!);
    total += positions;
    check(total <= MAX_POSITIONS, "position limit");
    return { feature_id: id, geometry };
  });

  const end = message(bytes, batch.next);
  check(!end.header && end.next === bytes.byteLength, "expected end of stream");
  return { context, items, complete: limitation === null, limitation };
}

/** Validates schema, CRS, scope, revision pins, bounds and completion before returning any geometry. */
export function decodeMapViewportArrow(bytes: Uint8Array, scope: MapViewportScope): MapViewport {
  try {
    return decode(bytes, scope);
  } catch (error) {
    if (error instanceof MapViewportDecodeError) throw error;
    // DataView bounds, UTF-8 and JSON failures are all malformed streams.
    throw new MapViewportDecodeError("malformed stream");
  }
}
