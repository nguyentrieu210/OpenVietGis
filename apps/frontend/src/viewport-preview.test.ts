import { afterEach, expect, it, vi } from "vitest";
import { useViewportPreview } from "./viewport-preview";

const { loadViewport } = vi.hoisted(() => ({ loadViewport: vi.fn() }));
let cleanup: (() => void) | undefined;

vi.mock("react", () => ({
  useRef: (current: unknown) => ({ current }),
  useEffect: (effect: () => () => void) => { cleanup = effect(); },
}));
vi.mock("@openvietgis/client-sdk", () => ({ loadMapViewport: loadViewport }));

afterEach(() => {
  cleanup?.();
  cleanup = undefined;
  vi.useRealTimers();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
});

it("clears the preview on a failed refresh and ignores a superseded request's failure", async () => {
  vi.useFakeTimers();
  vi.stubEnv("VITE_OVG_ARROW_VIEWPORT", "1");
  vi.stubGlobal("window", { setTimeout, clearTimeout });
  let moveEnd: (() => void) | undefined;
  const layers = new Set<string>();
  const sources = new Set<string>();
  const map = {
    getBounds: () => ({ getWest: () => 104, getSouth: () => 20, getEast: () => 107, getNorth: () => 22 }),
    getLayer: (id: string) => layers.has(id),
    addSource: (id: string) => sources.add(id),
    addLayer: ({ id }: { id: string }) => layers.add(id),
    removeLayer: (id: string) => layers.delete(id),
    removeSource: (id: string) => sources.delete(id),
    on: (_event: string, moved: () => void) => { moveEnd = moved; },
    off: () => { moveEnd = undefined; },
  };
  const layer = {
    id: "layer", source_id: "source", lifecycle: "active",
    capabilities: [{ name: "feature_read", available: true, actor_authorized: true }],
    source: { feature_count: 1200, content_revision: "content", schema_revision: "schema", schema: { geometry_family: "Point" } },
  };
  let rejectSuperseded!: (error: Error) => void;
  loadViewport.mockResolvedValueOnce({
    context: {
      organization_id: "org", project_id: "project", layer_id: "layer", source_id: "source",
      content_revision: "content", schema_revision: "schema", response_crs: { code: 4326 }, geometry_included: true,
    },
    items: [{ geometry: { type: "Point", coordinates: [105, 21] } }],
  }).mockImplementationOnce(() => new Promise((_resolve, reject) => { rejectSuperseded = reject; }))
    .mockRejectedValueOnce(Object.assign(new Error("Forbidden"), { status: 403 }));

  useViewportPreview({
    client: {}, org: "org", pid: "project", map: { current: map }, ready: true, enabled: true,
    layers: [layer], rows: [], hidden: new Set(), views: {},
    styleFor: () => ({ color: "blue", opacity: 1, radius: 2, width: 1 }),
  } as unknown as Parameters<typeof useViewportPreview>[0]);

  const id = "viewport-preview-layer";
  await vi.advanceTimersByTimeAsync(500);
  expect(layers.has(id)).toBe(true);
  expect(sources.has(id)).toBe(true);
  moveEnd!();
  await vi.advanceTimersByTimeAsync(500);
  moveEnd!();
  rejectSuperseded(new Error("Aborted"));
  await vi.advanceTimersByTimeAsync(0);
  expect(layers.has(id)).toBe(true);
  await vi.advanceTimersByTimeAsync(500);
  expect(layers.has(id)).toBe(false);
  expect(sources.has(id)).toBe(false);
});
