import type {ImportedWebGpuObject, MapHandle, RenderSessionHandle, RuntimeHandle, ScreenPoint} from "@maplibre/native-ffi";
import type {StyleSpecification} from "maplibre-gl";
import {loadNativeWebGpu, type NativeCamera} from "./renderNativeMapPreview";

export const nativeTileOrigin = "https://ovgwork.invalid";
type View = NativeCamera & {width: number; height: number};
type Hit = {source: string; id: string};
type GpuDevice = {destroy(): void; lost: Promise<unknown>};
type Gpu = {
  requestAdapter(): Promise<{info?: {isFallbackAdapter?: boolean}; requestDevice(): Promise<GpuDevice>} | null>;
  getPreferredCanvasFormat(): string;
};

function bounded<T>(work: Promise<T>, signal: AbortSignal, limit = 12_000): Promise<T> {
  const stop = AbortSignal.any([signal, AbortSignal.timeout(limit)]);
  return new Promise((resolve, reject) => {
    const cancel = () => reject(stop.reason);
    stop.addEventListener("abort", cancel, {once: true});
    if (stop.aborted) cancel();
    void work.then(resolve, reject).finally(() => stop.removeEventListener("abort", cancel));
  });
}

export function createNativeVectorMap(options: {
  canvas: HTMLCanvasElement;
  scale: number;
  style: StyleSpecification;
  readTile(url: string, signal: AbortSignal): Promise<ArrayBuffer>;
  visible(active: boolean): void;
  failed(error: unknown): void;
}) {
  const {canvas, scale, style} = options;
  const lifetime = new AbortController();
  const signal = lifetime.signal;
  const requests = new Set<AbortController>();
  let runtime: RuntimeHandle | undefined;
  let map: MapHandle | undefined;
  let session: RenderSessionHandle | undefined;
  let device: GpuDevice | undefined;
  let deviceImport: ImportedWebGpuObject | undefined;
  let surfaceImport: ImportedWebGpuObject | undefined;
  let latest: View | undefined;
  let drawn: View | undefined;
  let frame = 0;
  let painting = false;
  let initialized = false;
  let visible = false;
  let size = {width: 1, height: 1};

  function setVisible(value: boolean) {
    if (visible === value) return;
    visible = value;
    options.visible(value);
  }

  function close() {
    if (signal.aborted) return;
    lifetime.abort();
    setVisible(false);
    cancelAnimationFrame(frame);
    for (const request of requests) request.abort();
    const renderer = session;
    // The caller thread must service detach before releasing either GPU import.
    void (async () => {
      if (renderer) {
        try {
          await bounded(renderer.detach(), new AbortController().signal, 2500);
          session = undefined;
          await renderer.release();
        } catch {
          session = undefined;
          renderer.dispose();
        }
      }
      map?.dispose();
      runtime?.dispose();
      surfaceImport?.close();
      deviceImport?.close();
      device?.destroy();
    })().catch(console.error);
  }

  function fail(error: unknown) {
    if (signal.aborted) return;
    close();
    options.failed(error);
  }

  function schedule() {
    if (signal.aborted || !initialized || frame || painting || !latest || latest === drawn) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      void paint();
    });
  }

  async function paint() {
    const view = latest;
    const renderer = session;
    const activeMap = map;
    if (!view || !renderer || !activeMap || !api || signal.aborted) return;
    painting = true;
    try {
      if (size.width !== view.width || size.height !== view.height) {
        size = {width: view.width, height: view.height};
        canvas.width = Math.ceil(view.width * scale);
        canvas.height = Math.ceil(view.height * scale);
        await bounded(renderer.resize(size), signal);
      }
      await bounded(activeMap.updateCamera({
        mode: api.CameraUpdateMode.jump,
        camera: {center: {longitude: view.longitude, latitude: view.latitude}, zoom: view.zoom, bearing: view.bearing, pitch: view.pitch},
      }), signal);
      await bounded(activeMap.requestStillImage(), signal);
      if (signal.aborted) return;
      drawn = view;
      if (latest === view) setVisible(true);
    } catch (error) {
      fail(error);
    } finally {
      painting = false;
      schedule();
    }
  }

  let api: Awaited<ReturnType<typeof loadNativeWebGpu>> | undefined;
  async function initialize() {
    const library = await bounded(loadNativeWebGpu(), signal);
    api = library;
    const gpu = (navigator as Navigator & {gpu?: Gpu}).gpu;
    if (!gpu) throw Error("NATIVE_WEBGPU_NOT_AVAILABLE");
    const adapter = await bounded(gpu.requestAdapter(), signal);
    if (!adapter || adapter.info?.isFallbackAdapter) throw Error("NATIVE_WEBGPU_HARDWARE_REQUIRED");
    const pendingDevice = adapter.requestDevice();
    try { device = await bounded(pendingDevice, signal); }
    catch (error) { void pendingDevice.then(v => v.destroy()).catch(() => {}); throw error; }
    if (signal.aborted) { device.destroy(); return; }

    const pendingRuntime = library.RuntimeHandle.create();
    try { runtime = await bounded(pendingRuntime, signal); }
    catch (error) { void pendingRuntime.then(v => v.dispose()).catch(() => {}); throw error; }
    if (signal.aborted) { runtime.dispose(); return; }

    await bounded(runtime.setResourceProvider({
      callback(request, response) {
        if (signal.aborted || !request.resolvedUrl.startsWith(nativeTileOrigin + "/")) {
          response.complete({status: library.ResourceResponseStatus.error, errorMessage: "RESOURCE_NOT_GRANTED"});
          return;
        }
        const read = new AbortController();
        if (response.setCancelCallback({callback: () => read.abort()})) { response.release(); return; }
        requests.add(read);
        const url = "ovgwork://v1" + request.resolvedUrl.slice(nativeTileOrigin.length);
        void options.readTile(url, read.signal).then(bytes => {
          if (read.signal.aborted) { response.release(); return; }
          response.complete(bytes.byteLength
            ? {status: library.ResourceResponseStatus.ok, bytes: new Uint8Array(bytes)}
            : {status: library.ResourceResponseStatus.noContent});
        }, () => {
          if (read.signal.aborted) { response.release(); return; }
          response.complete({status: library.ResourceResponseStatus.error, errorMessage: "TILE_UNAVAILABLE"});
        }).catch(error => { if (!read.signal.aborted) fail(error); }).finally(() => { requests.delete(read); });
      },
    }), signal);

    size = latest ? {width: latest.width, height: latest.height} : size;
    canvas.width = Math.ceil(size.width * scale);
    canvas.height = Math.ceil(size.height * scale);
    const context = canvas.getContext("webgpu");
    if (!context) throw Error("NATIVE_WEBGPU_SURFACE_UNAVAILABLE");
    deviceImport = library.importWebGpuDevice(device);
    surfaceImport = library.importWebGpuSurface(context);
    void device.lost.then(() => fail(Error("NATIVE_WEBGPU_DEVICE_LOST")));
    map = runtime.createMap({initialExtent: {...size, scaleFactor: scale}, mapMode: library.MapMode.static});
    await bounded(map.ready, signal);
    session = map.attachWebGpuSurface({
      logicalSize: size, context: {device: deviceImport.pointer}, surface: surfaceImport.pointer,
      format: library.webGpuTextureFormat(gpu.getPreferredCanvasFormat()),
    }, {
      driver: library.RenderDriverKind.callerGraphicsThread,
      driverWorkWake: {callback: () => {
        try { session?.serviceDriverWork(); } catch (error) { fail(error); }
      }},
    });
    await bounded(session.ready, signal);
    await bounded(map.setStyleJson(style), signal);
    initialized = true;
    schedule();
  }

  // Start asynchronously so the owner can register this handle before a frame is shown.
  void initialize().catch(fail);
  return {
    update(view?: View) {
      if (signal.aborted) return;
      const usable = view && view.width > 0 && view.height > 0
        && view.width * scale <= 4096 && view.height * scale <= 4096;
      latest = usable ? view : undefined;
      if (!latest) setVisible(false);
      schedule();
    },
    async pick(point: ScreenPoint): Promise<Hit | null | undefined> {
      const view = drawn;
      if (!visible || !session || view !== latest) return undefined;
      try {
        const matches = await bounded(session.queryRenderedFeatures({kind: "point", value: point}), signal, 500);
        if (signal.aborted || view !== latest) return undefined;
        for (const match of matches) {
          const id = (match.feature as {properties?: {stable_id?: unknown}} | null)?.properties?.stable_id;
          if (typeof id === "string") return {source: match.sourceId, id};
        }
        return null;
      } catch (error) { fail(error); return undefined; }
    },
    async captureForExport() {
      const view = drawn;
      const current = () => visible && view === latest;
      if (!view || !current()) throw Error("MAP_NOT_READY");
      // WebView2's drawImage/WebGPU path reads the cleared back buffer after present.
      const blob = await bounded(new Promise<Blob | null>(resolve => canvas.toBlob(resolve)), signal, 2500);
      if (!blob || !current()) throw Error("MAP_NOT_READY");
      const image = await createImageBitmap(blob);
      if (!current()) { image.close(); throw Error("MAP_NOT_READY"); }
      return {image, current};
    },
    close,
  };
}
