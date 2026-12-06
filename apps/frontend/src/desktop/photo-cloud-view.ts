import type {PhotoCloudPreview} from "../platform/desktop";

export type CloudPoint = PhotoCloudPreview["points"][number];
export type CloudVec = [number, number, number];
export type CloudBounds = {min: CloudVec; max: CloudVec; center: CloudVec; diameter: number};
export type CloudCamera = {azimuth: number; elevation: number; zoom: number; panX: number; panY: number};
export type ProjectedCloudPoint = {index: number; x: number; y: number; depth: number};
export type CloudClip = [number, number];
export const CLOUD_MAX_SAMPLE = 20_000;
export const DEFAULT_CLOUD_CAMERA: CloudCamera = {azimuth: 35, elevation: 30, zoom: 1, panX: 0, panY: 0};
const clamp = (n: number, low: number, high: number) => Math.min(high, Math.max(low, n));

/** The native reader verifies source fingerprints. The UI additionally bounds
 * and validates IPC data before allocating projection/rendering work. */
export function validateCloudPreview(raw: unknown): PhotoCloudPreview {
  if (!raw || typeof raw !== "object") throw Error("INVALID_CLOUD_PREVIEW");
  const value = raw as Partial<PhotoCloudPreview>;
  const count = value.total;
  const points = value.points;
  // Local reconstruction frame, or the product CRS of a "Tối ưu camera" run (SPEC 100).
  const frame = value.frame;
  if (typeof frame !== "string" || (frame !== "local reconstruction" && !/^EPSG:\d{4,5}$/.test(frame)) ||
      typeof count !== "number" ||
      !Number.isSafeInteger(count) || count < 0 || !Array.isArray(points) ||
      points.length > Math.min(CLOUD_MAX_SAMPLE, count) || (count > 0 && points.length === 0)) {
    throw Error("INVALID_CLOUD_PREVIEW");
  }
  for (const point of points) {
    if (!Array.isArray(point) || point.length !== 6 ||
        !point.slice(0, 3).every(n => typeof n === "number" && Number.isFinite(n) && Math.abs(n) <= 1e7) ||
        !point.slice(3).every(n => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 255)) {
      throw Error("INVALID_CLOUD_POINT");
    }
  }
  return {frame, points, total: count};
}

export function cloudBounds(points: readonly CloudPoint[]): CloudBounds | null {
  if (!points.length) return null;
  const min: CloudVec = [...points[0]!.slice(0, 3)] as CloudVec;
  const max: CloudVec = [...min];
  for (const point of points) {
    for (const i of [0, 1, 2] as const) {
      min[i] = Math.min(min[i], point[i]);
      max[i] = Math.max(max[i], point[i]);
    }
  }
  const center: CloudVec = [(min[0]+max[0])/2, (min[1]+max[1])/2, (min[2]+max[2])/2];
  return {min, max, center, diameter: Math.max(1e-9, Math.hypot(max[0]-min[0],max[1]-min[1],max[2]-min[2]))};
}

export function normalizeCloudCamera(camera: CloudCamera): CloudCamera {
  if (!Object.values(camera).every(Number.isFinite)) return {...DEFAULT_CLOUD_CAMERA};
  return {
    azimuth: ((camera.azimuth + 180) % 360 + 360) % 360 - 180,
    elevation: clamp(camera.elevation, -90, 90),
    zoom: clamp(camera.zoom, 0.2, 32),
    panX: clamp(camera.panX, -4, 4),
    panY: clamp(camera.panY, -4, 4),
  };
}

export function clipCloudRange(bounds: CloudBounds, clip: CloudClip): CloudClip {
  const span = bounds.max[2] - bounds.min[2];
  const at=(percent:number)=>percent<=0?bounds.min[2]:percent>=100?bounds.max[2]:bounds.min[2]+span*percent/100;
  return [at(clip[0]),at(clip[1])];
}

/** Orthographic sample projection. Depth increases toward the viewer.
 * Screen coordinates are CSS pixels, independent of device-pixel ratio. */
export function projectCloud(points: readonly CloudPoint[], bounds: CloudBounds, camera: CloudCamera,
  width: number, height: number, clip: CloudClip = [0,100]): ProjectedCloudPoint[] {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return [];
  const c=normalizeCloudCamera(camera);
  const scale=0.82*Math.min(width,height)*c.zoom/bounds.diameter;
  const az=c.azimuth*Math.PI/180, el=c.elevation*Math.PI/180;
  const ca=Math.cos(az), sa=Math.sin(az), ce=Math.cos(el), se=Math.sin(el);
  const [z0,z1]=clipCloudRange(bounds,clip);
  const out: ProjectedCloudPoint[]=[];
  for (let index=0;index<points.length;index++) {
    const p=points[index]!;
    if (p[2]<z0 || p[2]>z1) continue;
    const x=p[0]-bounds.center[0], y=p[1]-bounds.center[1], z=p[2]-bounds.center[2];
    const u=ca*x-sa*y, v=sa*x+ca*y;
    const sx=width*(0.5+c.panX)+u*scale;
    const sy=height*(0.5+c.panY)-(ce*z-se*v)*scale;
    // A small margin keeps point glyphs at the edge of the canvas.
    if (sx < -8 || sx > width+8 || sy < -8 || sy > height+8) continue;
    out.push({index,x:sx,y:sy,depth:ce*v+se*z});
  }
  return out.sort((a,b)=>a.depth-b.depth || a.index-b.index);
}

/** Nearest visible sample in screen space; ties prefer the frontmost point. */
export function pickCloudPoint(projected: readonly ProjectedCloudPoint[], x: number, y: number, tolerance=9): number|null {
  let chosen: number|null=null, best=tolerance*tolerance;
  for (let i=projected.length-1;i>=0;i--) {
    const p=projected[i]!;
    const d=(p.x-x)**2+(p.y-y)**2;
    if (d<best || (d===best && chosen===null)) {best=d;chosen=p.index;}
  }
  return chosen;
}

export function sampleDistance(a: CloudPoint,b: CloudPoint) {
  return Math.hypot(a[0]-b[0],a[1]-b[1],a[2]-b[2]);
}

export function cloudColor(point: CloudPoint,bounds: CloudBounds,mode: "rgb"|"height") {
  if (mode==="rgb") return `rgb(${point[3]},${point[4]},${point[5]})`;
  const range=bounds.max[2]-bounds.min[2];
  const t=range===0?0.5:clamp((point[2]-bounds.min[2])/range,0,1);
  return `hsl(${Math.round(240*(1-t))} 90% 57%)`;
}

/** Cap physical canvas pixels even on high-DPI and very large windows. */
export function cloudCanvasSize(width:number,height:number,devicePixelRatio:number) {
  if (![width,height,devicePixelRatio].every(Number.isFinite)||width<=0||height<=0||devicePixelRatio<=0) {
    return {width:1,height:1};
  }
  const scale=Math.min(devicePixelRatio,2,4096/Math.max(width,height),Math.sqrt(4_000_000/(width*height)));
  return {width:Math.max(1,Math.floor(width*scale)),height:Math.max(1,Math.floor(height*scale))};
}
