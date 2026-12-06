// Spec 056 đợt 3: export / import layer styles as OGC SLD 1.0 or QGIS QML (single, categorized, graduated).
// Only the colour classes and basic stroke/size are exchanged; QGIS-only effects are ignored on import.
// SPEC 093: marker shape, fill pattern and dash pattern are exchanged too; ArcGIS Pro .lyrx is imported by parseLyrx.
import {LINE_DASHES,isFillPattern,isLineDash,isMarker,markerSvg,type FillPattern,type LineDash,type MarkerId} from "./symbols.ts";
export type LineCasing={color:string;extraWidth:number};
export function cleanLineCasing(raw:unknown):LineCasing|undefined{
 if(!raw||typeof raw!=="object")return undefined;
 const v=raw as Partial<LineCasing>;
 return typeof v.color==="string"&&/^#[a-f0-9]{6}$/i.test(v.color)&&typeof v.extraWidth==="number"&&Number.isFinite(v.extraWidth)&&v.extraWidth>=1&&v.extraWidth<=12?{color:v.color.toLowerCase(),extraWidth:v.extraWidth}:undefined;
}
export type StyleClass = { color: string; value?: string; min?: number; max?: number; label?: string };
export type StyleSpec = {
  family: "Point" | "LineString" | "Polygon" | string;
  renderer: "single" | "categorized" | "graduated";
  field?: string;
  color: string;
  opacity: number;
  width: number;
  radius: number;
  classes: StyleClass[];
  casing?:LineCasing;
  marker?:MarkerId;
  fillPattern?:FillPattern;
  dash?:LineDash;
};

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const hex = (x: string | null | undefined, fallback: string) => (x && /^#[0-9a-f]{6}$/i.test(x.trim()) ? x.trim().toLowerCase() : fallback);
const num = (x: string | null | undefined, fallback: number) => { const n = x==null||!x.trim()?NaN:Number(x); return Number.isFinite(n) ? n : fallback; };

// SLD vendor shape:// well-known marks (also read by QGIS) for hatching; dots are a small circle graphic fill.
const SLD_HATCH:Record<string,string>={horizontal:"shape://horline",vertical:"shape://vertline","diagonal-up":"shape://slash","diagonal-down":"shape://backslash",cross:"shape://plus","diagonal-cross":"shape://times"};
// Standard SLD well-known names; OVG-only marks fall back to the nearest one plus a vendor option that OVG reads back.
const SLD_MARK:Record<string,string>={circle:"circle",square:"square",triangle:"triangle",star:"star",cross:"cross",x:"x",diamond:"square","survey-control":"triangle","boundary-mark":"square"};
const dashText=(d:LineDash|undefined,width:number)=>d&&LINE_DASHES[d].dash.length?LINE_DASHES[d].dash.map(n=>+(n*width).toFixed(3)).join(" "):"";
function sldSymbolizer(spec: StyleSpec, color: string) {
  const fill = `<CssParameter name="fill">${color}</CssParameter><CssParameter name="fill-opacity">${spec.opacity}</CssParameter>`;
  const dashed=dashText(spec.dash,spec.width);
  const stroke = (c: string, opacity = 1, dash="") => `<Stroke><CssParameter name="stroke">${c}</CssParameter><CssParameter name="stroke-width">${spec.width}</CssParameter><CssParameter name="stroke-opacity">${opacity}</CssParameter>${dash?`<CssParameter name="stroke-dasharray">${dash}</CssParameter>`:""}</Stroke>`;
  if (spec.family === "Point"){
    const m=spec.marker&&isMarker(spec.marker)?spec.marker:"circle";
    return `<PointSymbolizer><Graphic><Mark><WellKnownName>${SLD_MARK[m]??"circle"}</WellKnownName><Fill>${fill}</Fill>${stroke("#ffffff")}</Mark><Size>${spec.radius * 2}</Size></Graphic>${m in SLD_MARK&&SLD_MARK[m]===m?"":`<VendorOption name="ovg-marker">${m}</VendorOption>`}</PointSymbolizer>`;
  }
  if (spec.family === "LineString") {
    const casing=spec.renderer==="single"?cleanLineCasing(spec.casing):undefined;
    const outer=casing?`<LineSymbolizer><Stroke><CssParameter name="stroke">${casing.color}</CssParameter><CssParameter name="stroke-width">${spec.width+casing.extraWidth}</CssParameter><CssParameter name="stroke-opacity">${spec.opacity}</CssParameter></Stroke></LineSymbolizer>`:"";
    return outer+`<LineSymbolizer>${stroke(color, spec.opacity, dashed)}</LineSymbolizer>`;
  }
  const p=spec.fillPattern&&isFillPattern(spec.fillPattern)?spec.fillPattern:"solid";
  const graphic=p==="dots"?`<Mark><WellKnownName>circle</WellKnownName><Fill><CssParameter name="fill">${color}</CssParameter></Fill></Mark><Size>3</Size>`:SLD_HATCH[p]?`<Mark><WellKnownName>${SLD_HATCH[p]}</WellKnownName><Stroke><CssParameter name="stroke">${color}</CssParameter><CssParameter name="stroke-width">1</CssParameter></Stroke></Mark><Size>8</Size>`:"";
  const area=p==="none"?"":graphic?`<Fill><GraphicFill><Graphic>${graphic}</Graphic></GraphicFill><CssParameter name="fill-opacity">${spec.opacity}</CssParameter></Fill>`:`<Fill>${fill}</Fill>`;
  return `<PolygonSymbolizer>${area}${stroke(color, 1, dashed)}</PolygonSymbolizer>`;
}

export function toSLD(name: string, spec: StyleSpec): string {
  const prop = (f: string) => `<ogc:PropertyName>${esc(f)}</ogc:PropertyName>`;
  const rules = spec.renderer === "single" || !spec.field
    ? [`<Rule><Name>${esc(name)}</Name>${sldSymbolizer(spec, spec.color)}</Rule>`]
    : spec.classes.map((c,index) => {
        const filter = spec.renderer === "categorized"
          ? `<ogc:PropertyIsEqualTo>${prop(spec.field!)}<ogc:Literal>${esc(c.value ?? "")}</ogc:Literal></ogc:PropertyIsEqualTo>`
          : `<ogc:And><ogc:${index===0?"PropertyIsGreaterThanOrEqualTo":"PropertyIsGreaterThan"}>${prop(spec.field!)}<ogc:Literal>${c.min}</ogc:Literal></ogc:${index===0?"PropertyIsGreaterThanOrEqualTo":"PropertyIsGreaterThan"}><ogc:PropertyIsLessThanOrEqualTo>${prop(spec.field!)}<ogc:Literal>${c.max}</ogc:Literal></ogc:PropertyIsLessThanOrEqualTo></ogc:And>`;
        return `<Rule><Name>${esc(c.label ?? c.value ?? `${c.min} - ${c.max}`)}</Name><ogc:Filter>${filter}</ogc:Filter>${sldSymbolizer(spec, c.color)}</Rule>`;
      });
  return `<?xml version="1.0" encoding="UTF-8"?>
<StyledLayerDescriptor version="1.0.0" xmlns="http://www.opengis.net/sld" xmlns:ogc="http://www.opengis.net/ogc" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xsi:schemaLocation="http://www.opengis.net/sld http://schemas.opengis.net/sld/1.0.0/StyledLayerDescriptor.xsd"><NamedLayer><Name>${esc(name)}</Name><UserStyle><Title>${esc(name)}</Title><FeatureTypeStyle>${rules.join("")}</FeatureTypeStyle></UserStyle></NamedLayer></StyledLayerDescriptor>
`;
}

const rgba = (c: string, a = 1) => `${parseInt(c.slice(1, 3), 16)},${parseInt(c.slice(3, 5), 16)},${parseInt(c.slice(5, 7), 16)},${Math.round(a * 255)}`;
const opt=(name:string,value:string|number)=>`<Option name="${name}" value="${esc(String(value))}" type="QString"/>`;
// Qt draws BDiagPattern ("b_diagonal") as "/" hatching and FDiagPattern ("f_diagonal") as "\" hatching.
const QML_FILL:Record<string,string>={solid:"solid",none:"no",horizontal:"horizontal",vertical:"vertical","diagonal-up":"b_diagonal","diagonal-down":"f_diagonal",cross:"cross","diagonal-cross":"diagonal_x",dots:"dense6"};
const QML_DASH:Record<string,string>={solid:"solid",dash:"dash",dot:"dot","dash-dot":"dash dot","dash-dot-dot":"dash dot dot","long-dash":"dash"};
const QML_MARK:Record<string,string>={circle:"circle",square:"square",triangle:"triangle",diamond:"diamond",star:"star",cross:"cross",x:"cross2"};
/** QGIS has no "long dash" pen style; it is written as a custom dash in millimetres. */
function qmlDash(spec:StyleSpec,key:"line_style"|"outline_style"){
  const d=spec.dash&&isLineDash(spec.dash)?spec.dash:"solid";
  return opt(key,QML_DASH[d]!)+(d==="long-dash"?opt("use_custom_dash","1")+opt("customdash",LINE_DASHES[d].dash.map(n=>+(n*spec.width*0.26).toFixed(3)).join(";"))+opt("customdash_unit","MM"):"");
}
function qmlSymbol(spec: StyleSpec, color: string, i: number) {
  const type = spec.family === "Point" ? "marker" : spec.family === "LineString" ? "line" : "fill";
  const m=spec.marker&&isMarker(spec.marker)?spec.marker:"circle";
  const markerLayer=QML_MARK[m]?`<layer class="SimpleMarker"><Option type="Map">${opt("color",rgba(color))}${opt("name",QML_MARK[m])}`:`<layer class="SvgMarker"><Option type="Map">${opt("color",rgba(color))}${opt("name","base64:"+btoa(markerSvg(m,color)))}`;
  const layer = spec.family === "Point"
    ? `${markerLayer}<Option name="size" value="${spec.radius * 0.6}" type="QString"/><Option name="outline_color" value="255,255,255,255" type="QString"/><Option name="outline_width" value="${spec.width * 0.26}" type="QString"/></Option></layer>`
    : spec.family === "LineString"
      ? `<layer class="SimpleLine"><Option type="Map"><Option name="line_color" value="${rgba(color)}" type="QString"/><Option name="line_width" value="${spec.width * 0.26}" type="QString"/>${qmlDash(spec,"line_style")}</Option></layer>`
      : `<layer class="SimpleFill"><Option type="Map"><Option name="color" value="${rgba(color, spec.opacity)}" type="QString"/>${opt("style",QML_FILL[spec.fillPattern&&isFillPattern(spec.fillPattern)?spec.fillPattern:"solid"]!)}<Option name="outline_color" value="${rgba(color)}" type="QString"/><Option name="outline_width" value="${spec.width * 0.26}" type="QString"/>${qmlDash(spec,"outline_style")}</Option></layer>`;
  const casing=spec.family==="LineString"&&spec.renderer==="single"?cleanLineCasing(spec.casing):undefined;
  const outer=casing?`<layer class="SimpleLine"><Option type="Map"><Option name="line_color" value="${rgba(casing.color)}" type="QString"/><Option name="line_width" value="${(spec.width+casing.extraWidth)*0.26}" type="QString"/></Option></layer>`:"";
  return `<symbol name="${i}" type="${type}" alpha="${spec.family === "Polygon" ? 1 : spec.opacity}">${outer}${layer}</symbol>`;
}

export function toQML(spec: StyleSpec): string {
  const symbols = (spec.renderer === "single" || !spec.field ? [spec.color] : spec.classes.map(c => c.color)).map((c, i) => qmlSymbol(spec, c, i)).join("");
  const body = spec.renderer === "single" || !spec.field
    ? `<renderer-v2 type="singleSymbol"><symbols>${symbols}</symbols></renderer-v2>`
    : spec.renderer === "categorized"
      ? `<renderer-v2 type="categorizedSymbol" attr="${esc(spec.field)}"><categories>${spec.classes.map((c, i) => `<category value="${esc(c.value ?? "")}" symbol="${i}" label="${esc(c.label ?? c.value ?? "")}" render="true"/>`).join("")}</categories><symbols>${symbols}</symbols></renderer-v2>`
      : `<renderer-v2 type="graduatedSymbol" attr="${esc(spec.field)}"><ranges>${spec.classes.map((c, i) => `<range lower="${c.min}" upper="${c.max}" symbol="${i}" label="${esc(c.label ?? `${c.min} - ${c.max}`)}" render="true"/>`).join("")}</ranges><symbols>${symbols}</symbols></renderer-v2>`;
  return `<!DOCTYPE qgis PUBLIC 'http://mrcc.com/qgis.dtd' 'SYSTEM'>
<qgis version="3.34" styleCategories="Symbology">${body}</qgis>
`;
}

export type Parsed = { renderer: StyleSpec["renderer"]; field?: string; color?: string; opacity?: number; width?: number; radius?: number; classes: StyleClass[]; casing?:LineCasing; family?:string; marker?:MarkerId; fillPattern?:FillPattern; dash?:LineDash };
const directChild=(el:Element|undefined,name:string)=>el?Array.from(el.children).find(c=>c.localName===name):undefined;
/** Closest built-in dash for absolute dash lengths, compared as multiples of the line width. */
export function nearestDash(values:readonly number[],width:number):LineDash|undefined{
  const r=values.filter(v=>Number.isFinite(v)&&v>0).map(v=>v/(width>0?width:1));if(r.length!==values.length||!r.length)return undefined;
  let best:LineDash|undefined,score=Infinity;
  for(const [k,d] of Object.entries(LINE_DASHES))if(d.dash.length===r.length){const e=d.dash.reduce((a,x,i)=>a+Math.abs(Math.log(x/r[i]!)),0);if(e<score){score=e;best=k as LineDash}}
  return best;
}
const keyOf=(table:Record<string,string>,value:string|null|undefined,skip?:string)=>value==null?undefined:Object.keys(table).find(k=>k!==skip&&table[k]===value);
function qmlMarker(cls:string,name:string|null):MarkerId|undefined{
  if(cls==="SvgMarker"&&name?.startsWith("base64:")){try{const id=/data-ovg-marker="([a-z-]{1,32})"/.exec(atob(name.slice(7)))?.[1];return isMarker(id)&&id!=="circle"?id:undefined}catch{return undefined}}
  const id=cls==="SimpleMarker"?keyOf(QML_MARK,name):undefined;return isMarker(id)&&id!=="circle"?id:undefined;
}
const byLocal = (root: Element | Document, name: string) => Array.from(root.getElementsByTagName("*")).filter(e => e.localName === name);
const first = (root: Element | Document, name: string) => byLocal(root, name)[0];
const qgisColor = (v: string | null | undefined) => { const p = (v ?? "").split(",").map(Number); return p.length >= 3 && p.slice(0, 3).every(n => Number.isInteger(n) && n >= 0 && n <= 255) ? "#" + p.slice(0, 3).map(n => n.toString(16).padStart(2, "0")).join("") : undefined; };
const qgisOpacity = (v: string | null | undefined) => { const a = Number((v ?? "").split(",")[3]); return Number.isFinite(a) && a >= 0 && a <= 255 ? a / 255 : undefined; };

/** Parse an SLD 1.0/1.1, QGIS QML or ArcGIS Pro .lyrx (JSON) document into colour classes. Throws a Vietnamese message on unsupported input. */
export function parseStyle(xml: string, parser: { parseFromString(s: string, t: string): Document } = new DOMParser()): Parsed {
  if (xml.length > 2_000_000) throw Error("Tệp kiểu quá lớn (tối đa 2 MB).");
  if(xml.trimStart().startsWith("{"))return parseLyrx(xml);
  if(/<!ENTITY\b|<!DOCTYPE[^>]*\[/i.test(xml))throw Error("Không hỗ trợ khai báo thực thể XML.");
  const doc = parser.parseFromString(xml, "application/xml");
  if (byLocal(doc, "parsererror").length) throw Error("Tệp kiểu không phải XML hợp lệ.");
  const root = doc.documentElement;
  if (root.localName === "qgis") {
    const r = first(doc, "renderer-v2");
    if (!r) throw Error("QML không có phần ký hiệu (renderer-v2).");
    const symbols = byLocal(r, "symbol");
    const symbolByName = (name: string | null) => symbols.find(s => s.getAttribute("name") === name);
    const symbolProperties = (symbol: Element | undefined,scope?:Element) => {
      if (!symbol) return { color: undefined, opacity: undefined, width: undefined, radius: undefined };
      const options = byLocal(scope??symbol, "Option"), props = byLocal(scope??symbol, "prop");
      const value = (names: readonly string[]) => {
        const option = options.find(o => names.includes(o.getAttribute("name") ?? ""));
        if (option) return option.getAttribute("value");
        const prop = props.find(o => names.includes(o.getAttribute("k") ?? ""));
        return prop?.getAttribute("v") ?? null;
      };
      const type = symbol.getAttribute("type") ?? "";
      const colorValue = value(["color", "line_color"]);
      const alpha = Math.max(0, Math.min(1, num(symbol.getAttribute("alpha"), 1)));
      const opacity = type === "fill" ? qgisOpacity(colorValue) ?? alpha : alpha;
      const widthRaw = value(type === "line" ? ["line_width", "width"] : ["outline_width", "line_width"]);
      const sizeRaw = value(["size"]);
      const width = widthRaw == null ? undefined : num(widthRaw, NaN) / 0.26;
      const radius = sizeRaw == null ? undefined : num(sizeRaw, NaN) / 0.6;
      const cls=(scope??byLocal(symbol,"layer")[0])?.getAttribute("class")??"";
      const pattern=type==="fill"?keyOf(QML_FILL,value(["style"])):undefined,pen=value(type==="fill"?["outline_style"]:["line_style"]);
      const custom=value(["use_custom_dash"])==="1"?nearestDash((value(["customdash"])??"").split(";").map(Number).map(n=>n/0.26),Number(width)):undefined;
      const dash=custom??keyOf(QML_DASH,pen,"long-dash");
      return {
        ...(type==="marker"&&qmlMarker(cls,value(["name"]))?{marker:qmlMarker(cls,value(["name"]))}:{}),
        ...(pattern&&pattern!=="solid"&&isFillPattern(pattern)?{fillPattern:pattern}:{}),
        ...(dash&&dash!=="solid"&&isLineDash(dash)?{dash}:{}),
        color: qgisColor(colorValue),
        opacity,
        width: width !== undefined && Number.isFinite(width) && width >= 0 ? width : undefined,
        radius: radius !== undefined && Number.isFinite(radius) && radius >= 0 ? radius : undefined
      };
    };
    const symbolColor = (name: string | null) => symbolProperties(symbolByName(name)).color;
    const base = symbolProperties(symbols[0]);
    const type = r.getAttribute("type");
    const layers=symbols.flatMap(s=>byLocal(s,"layer"));
    if(symbols.some(s=>byLocal(s,"layer").length>1)){
      if(type!=="singleSymbol"||symbols.length!==1||layers.length!==2||symbols[0]!.getAttribute("type")!=="line"||layers.some(l=>l.getAttribute("class")!=="SimpleLine"))throw Error("Chỉ hỗ trợ ký hiệu đường hai tầng SimpleLine.");
      const outer=symbolProperties(symbols[0],layers[0]),inner=symbolProperties(symbols[0],layers[1]);
      const casing=cleanLineCasing({color:outer.color,extraWidth:Number(outer.width)-Number(inner.width)});
      if(!casing||!inner.color||!inner.width||inner.width<1||inner.width>10)throw Error("Hai tầng nét không hợp lệ.");
      return {renderer:"single",family:"LineString",...inner,casing,classes:[]};
    }
    if (type === "categorizedSymbol")
      return { renderer: "categorized", field: r.getAttribute("attr") ?? undefined, ...base, classes: byLocal(r, "category").flatMap(c => { const color = symbolColor(c.getAttribute("symbol")); return color ? [{ value: c.getAttribute("value") ?? "", label: c.getAttribute("label") ?? undefined, color }] : []; }) };
    if (type === "graduatedSymbol")
      return { renderer: "graduated", field: r.getAttribute("attr") ?? undefined, ...base, classes: byLocal(r, "range").flatMap(c => { const color = symbolColor(c.getAttribute("symbol")); return color ? [{ min: num(c.getAttribute("lower"), 0), max: num(c.getAttribute("upper"), 0), label: c.getAttribute("label") ?? undefined, color }] : []; }).sort((a, b) => a.min! - b.min!) };
    if (type !== "singleSymbol") throw Error("Kiểu renderer QML chưa được hỗ trợ: " + type);
    return { renderer: "single", ...base, classes: [] };
  }
  if (root.localName !== "StyledLayerDescriptor") throw Error("Chỉ nhận tệp SLD hoặc QML của QGIS.");
  const param = (el: Element | undefined, n: string) => el && byLocal(el, "CssParameter").concat(byLocal(el, "SvgParameter")).find(p => p.getAttribute("name") === n)?.textContent?.trim();
  const ruleColor = (rule: Element) => { const fill = first(rule, "Fill"), stroke = first(rule, "Stroke"); return hex(param(fill, "fill") ?? param(stroke, "stroke"), ""); };
  const ruleBasic = (rule: Element) => {
    // The symbolizer's own Stroke, not a hatch mark's stroke inside GraphicFill.
    const poly=first(rule,"PolygonSymbolizer"),sym=poly??first(rule,"LineSymbolizer");
    const fill = first(rule, "Fill"), stroke = directChild(sym,"Stroke")??first(rule, "Stroke"), size = first(rule, "Size")?.textContent?.trim();
    const vendor=byLocal(rule,"VendorOption").find(v=>v.getAttribute("name")==="ovg-marker")?.textContent?.trim(),point=first(rule,"PointSymbolizer");
    const wkn=point?first(point,"WellKnownName")?.textContent?.trim().toLowerCase():undefined,hatch=poly?first(first(poly,"GraphicFill")??poly,"WellKnownName")?.textContent?.trim():undefined;
    const marker=isMarker(vendor)?vendor:wkn&&wkn!=="circle"&&isMarker(wkn)?wkn:undefined;
    const fillPattern=poly&&!directChild(poly,"Fill")?"none":hatch?hatch==="circle"?"dots":keyOf(SLD_HATCH,hatch):undefined;
    const dashRaw=param(directChild(sym,"Stroke"),"stroke-dasharray");
    const widthRaw = param(stroke, "stroke-width"), radiusRaw = size;
    const width = widthRaw == null ? undefined : num(widthRaw, NaN);
    const radius = radiusRaw == null ? undefined : num(radiusRaw, NaN) / 2;
    const dash=dashRaw?nearestDash(dashRaw.trim().split(/[\s,]+/).map(Number),width??1):undefined;
    return {
      opacity: num(param(fill, "fill-opacity") ?? param(stroke, "stroke-opacity"), 1),
      width: width !== undefined && Number.isFinite(width) && width >= 0 ? width : undefined,
      radius: radius !== undefined && Number.isFinite(radius) && radius >= 0 ? radius : undefined,
      ...(marker?{marker}:{}),
      ...(fillPattern&&isFillPattern(fillPattern)?{fillPattern}:{}),
      ...(dash?{dash}:{})
    };
  };
  const rules = byLocal(doc, "Rule");
  if(rules.some(r=>byLocal(r,"LineSymbolizer").length+byLocal(r,"PolygonSymbolizer").length+byLocal(r,"PointSymbolizer").length>1)){
    const r=rules[0],lines=r?byLocal(r,"LineSymbolizer"):[];
    if(rules.length!==1||lines.length!==2||first(r!,"Filter")||first(r!,"ElseFilter")||byLocal(r!,"PointSymbolizer").length||byLocal(r!,"PolygonSymbolizer").length)throw Error("Chỉ hỗ trợ SLD đường hai tầng không điều kiện.");
    const outer=ruleBasic(lines[0]!),inner=ruleBasic(lines[1]!),color=ruleColor(lines[1]!);
    const casing=cleanLineCasing({color:ruleColor(lines[0]!),extraWidth:Number(outer.width)-Number(inner.width)});
    if(!casing||!color||!inner.width||inner.width<1||inner.width>10||outer.opacity!==inner.opacity)throw Error("Hai tầng nét phải cùng độ trong suốt và độ rộng hợp lệ.");
    return {renderer:"single",family:"LineString",color,...inner,casing,classes:[]};
  }
  const literal = (el: Element | undefined) => el && first(el, "Literal")?.textContent?.trim();
  const fieldOf = (el: Element | undefined) => el && first(el, "PropertyName")?.textContent?.trim();
  const eq = rules.map(r => ({ r, f: first(r, "PropertyIsEqualTo") }));
  if (eq.length && eq.every(x => x.f&&fieldOf(x.f)===fieldOf(eq[0]!.f)))
    return { renderer: "categorized", field: fieldOf(eq[0]!.f), ...ruleBasic(rules[0]!), classes: eq.flatMap(({ r, f }) => { const color = ruleColor(r); return color ? [{ value: literal(f) ?? "", color }] : []; }) };
  const ranged = rules.map(r => ({ r, lo: first(r, "PropertyIsGreaterThanOrEqualTo") ?? first(r, "PropertyIsGreaterThan"), hi: first(r, "PropertyIsLessThanOrEqualTo") ?? first(r, "PropertyIsLessThan") }));
  if (ranged.length && ranged.every(x => x.lo && x.hi&&fieldOf(x.lo)===fieldOf(ranged[0]!.lo)&&fieldOf(x.hi)===fieldOf(x.lo)))
    return { renderer: "graduated", field: fieldOf(ranged[0]!.lo), ...ruleBasic(rules[0]!), classes: ranged.flatMap(({ r, lo, hi }) => { const color = ruleColor(r); return color ? [{ min: num(literal(lo), 0), max: num(literal(hi), 0), color }] : []; }).sort((a, b) => a.min! - b.min!) };
  if(rules.length!==1||rules.some(r=>!!first(r,"Filter")||!!first(r,"ElseFilter")))throw Error("SLD rule-based hoặc nhiều trường chưa được hỗ trợ.");
  const rule = rules[0];
  if (!rule) throw Error("SLD không có quy tắc (Rule) nào.");
  return { renderer: "single", color: ruleColor(rule) || undefined, ...ruleBasic(rule), classes: [] };
}

// ArcGIS Pro layer files (.lyrx) are CIM JSON. Sizes are in points; OVG widths and radii are CSS pixels.
const PT=96/72,LYRX_CLASSES=1000;
type Cim=Record<string,unknown>;
const obj=(x:unknown):Cim|undefined=>x&&typeof x==="object"&&!Array.isArray(x)?x as Cim:undefined;
const arr=(x:unknown):unknown[]=>Array.isArray(x)?x:[];
type CimSymbol={family:string;color?:string;opacity?:number;width?:number;radius?:number;fillPattern?:FillPattern;dash?:LineDash;marker?:MarkerId};
function cimColor(raw:unknown):{color:string;alpha:number}|undefined{
  const c=obj(raw);if(!c)return undefined;
  const v=arr(c.values).map(Number);if(!v.length||v.some(n=>!Number.isFinite(n)))throw Error("Màu ArcGIS không hợp lệ.");
  const out=(r:number,g:number,b:number,a=100)=>({color:"#"+[r,g,b].map(n=>Math.round(Math.max(0,Math.min(255,n))).toString(16).padStart(2,"0")).join(""),alpha:Math.max(0,Math.min(1,a/100))});
  if(c.type==="CIMRGBColor"){const [r=0,g=0,b=0,a]=v;return out(r,g,b,a)}
  if(c.type==="CIMGrayColor"){const [g=0,a]=v;return out(g,g,g,a)}
  if(c.type==="CIMCMYKColor"){const [cy=0,m=0,y=0,k=0,a]=v,w=255*(1-k/100);return out(w*(1-cy/100),w*(1-m/100),w*(1-y/100),a)}
  if(c.type==="CIMHSVColor"){const [h=0,s=0,b=0,a]=v,f=(n:number)=>{const k=(n+h/60)%6;return 255*b/100*(1-s/100*Math.max(0,Math.min(k,4-k,1)))};return out(f(5),f(3),f(1),a)}
  throw Error("Màu ArcGIS chưa được hỗ trợ: "+String(c.type));
}
// ArcGIS hatch rotation is counter-clockwise from horizontal: 45° is "/", 135° is "\".
const HATCH_BY_ANGLE=["horizontal","diagonal-up","vertical","diagonal-down"] as const;
function hatchPattern(hatches:readonly Cim[]):FillPattern|undefined{
  const angles=new Set(hatches.map(h=>((Math.round(Number(h.rotation??0)/45)%4)+4)%4));
  if(!angles.size)return undefined;
  if(angles.size>1)return angles.has(0)||angles.has(2)?"cross":"diagonal-cross";
  return HATCH_BY_ANGLE[[...angles][0]!];
}
// Pro's built-in vector markers by outline: corners (closing point dropped) 3 triangle, 4 square/diamond,
// 10 star, 12 cross/x, or two 2-point paths for cross/x. Axis-aligned edges (after the marker rotation) pick
// square/cross; curve rings (circle) and anything else keep the default circle.
function cimMarkerShape(m:Cim|undefined):MarkerId|undefined{
  const g=m?.type==="CIMVectorMarker"?obj(obj(arr(m.markerGraphics)[0])?.geometry):undefined;
  const paths=arr(g?.paths),line=paths.length===2&&paths.every(p=>arr(p).length===2);
  const pts=arr(line?paths[0]:arr(g?.rings)[0]).map(p=>arr(p).slice(0,2).map(Number));
  if(pts.length<2||pts.length>64||pts.some(p=>p.length!==2||p.some(n=>!Number.isFinite(n))))return undefined;
  const [a,b]=pts as [number[],number[]],last=pts[pts.length-1]!,closed=!line&&last[0]===a[0]&&last[1]===a[1];
  const deg=Math.atan2(b[1]!-a[1]!,b[0]!-a[0]!)*180/Math.PI+Number(m?.rotation??0),r=((deg%90)+90)%90,upright=r<10||r>80;
  const corners=pts.length-(closed?1:0);
  if(line||corners===12)return upright?"cross":"x";
  return corners===3?"triangle":corners===4?(upright?"square":"diamond"):corners===10?"star":undefined;
}
/** One CIM symbol (or CIMSymbolReference) as OVG colour, size, hatch, dash and built-in marker shape. */
function cimSymbol(raw:unknown,nested=false):CimSymbol{
  const s=obj(obj(raw)?.symbol)??obj(raw),type=s?.type;
  const layers=arr(s?.symbolLayers).map(obj).filter((l):l is Cim=>!!l&&l.enable!==false);
  const stroke=layers.find(l=>l.type==="CIMSolidStroke"),fill=layers.find(l=>l.type==="CIMSolidFill"),hatches=layers.filter(l=>l.type==="CIMHatchFill");
  const ptWidth=typeof stroke?.width==="number"&&Number.isFinite(stroke.width)?stroke.width:undefined,width=ptWidth===undefined?undefined:ptWidth*PT;
  const dashes=arr(stroke?.effects).map(obj).find(e=>e?.type==="CIMGeometricEffectDashes");
  const dash=dashes?nearestDash(arr(dashes.dashTemplate).map(Number),ptWidth??1):undefined;
  const line={width,...(dash&&dash!=="solid"?{dash}:{})};
  if(type==="CIMLineSymbol"){const c=cimColor(stroke?.color);return {family:"LineString",color:c?.color,opacity:c?.alpha,...line}}
  if(type==="CIMPolygonSymbol"){
    // OVG draws one area style: a hatch wins over a solid background and takes the hatch line colour.
    const pattern=hatchPattern(hatches),hatch=pattern?cimSymbol(hatches[0]!.lineSymbol,true):undefined,solid=cimColor(fill?.color);
    const area=hatch?{color:hatch.color,alpha:hatch.opacity}:solid;
    return {family:"Polygon",color:area?.color??cimColor(stroke?.color)?.color,opacity:area?.alpha??1,...line,...(pattern?{fillPattern:pattern}:solid?{}:{fillPattern:"none"})};
  }
  if(type==="CIMPointSymbol"&&!nested){
    const m=layers.find(l=>l.type==="CIMVectorMarker"||l.type==="CIMCharacterMarker"||l.type==="CIMPictureMarker");
    const inner=m?.type==="CIMVectorMarker"?obj(arr(m.markerGraphics).map(obj)[0]?.symbol):obj(m?.symbol);
    const body=inner?cimSymbol(inner,true):undefined,size=typeof m?.size==="number"&&Number.isFinite(m.size)?m.size*PT/2:undefined;
    const marker=cimMarkerShape(m);
    return {family:"Point",color:body?.color,opacity:body?.opacity,width:body?.width,radius:size,...(marker?{marker}:{})};
  }
  throw Error("Ký hiệu ArcGIS chưa được hỗ trợ: "+String(type));
}
/** Parse an ArcGIS Pro .lyrx: the first feature layer's simple, unique-value (one field) or class-breaks renderer. */
export function parseLyrx(text:string):Parsed{
  if(text.length>2_000_000)throw Error("Tệp kiểu quá lớn (tối đa 2 MB).");
  let doc:Cim|undefined;try{doc=obj(JSON.parse(text))}catch{throw Error("Tệp .lyrx không phải JSON hợp lệ.")}
  const defs=doc?.type==="CIMLayerDocument"?arr(doc.layerDefinitions):[doc];
  const layer=defs.map(obj).find(l=>l?.type==="CIMFeatureLayer"&&obj(l.renderer));
  if(!layer)throw Error("Tệp .lyrx không có lớp đối tượng (CIMFeatureLayer) nào có renderer.");
  const r=obj(layer.renderer)!,label=(x:Cim|undefined)=>typeof x?.label==="string"?x.label.slice(0,256):undefined;
  const tooMany=(n:number)=>{if(n>LYRX_CLASSES)throw Error("Tệp .lyrx có quá nhiều lớp (tối đa "+LYRX_CLASSES+").")};
  if(r.type==="CIMSimpleRenderer")return {renderer:"single",...cimSymbol(r.symbol),classes:[]};
  if(r.type==="CIMUniqueValueRenderer"){
    const fields=arr(r.fields),field=fields[0];if(fields.length!==1||typeof field!=="string")throw Error("Chỉ hỗ trợ giá trị duy nhất theo đúng một trường.");
    let base:CimSymbol|undefined;const classes:StyleClass[]=[];
    for(const g of arr(r.groups))for(const raw of arr(obj(g)?.classes)){
      const c=obj(raw),s=cimSymbol(c?.symbol);base??=s;if(!s.color)throw Error("Lớp \""+(label(c)??"")+"\" không có màu.");
      for(const v of arr(c?.values)){const fv=arr(obj(v)?.fieldValues);classes.push({value:String(fv[0]??""),label:label(c),color:s.color})}
      tooMany(classes.length);
    }
    if(!base)throw Error("Renderer giá trị duy nhất không có lớp nào.");
    return {renderer:"categorized",field,...base,classes};
  }
  if(r.type==="CIMClassBreaksRenderer"){
    const field=r.field;if(typeof field!=="string"||!field)throw Error("Renderer ngắt lớp thiếu trường.");
    // CIM JSON omits zero defaults, so a missing minimumBreak or upperBound means 0.
    let base:CimSymbol|undefined,min=Number(r.minimumBreak??0);const classes:StyleClass[]=[];
    for(const raw of arr(r.breaks)){
      const b=obj(raw),max=Number(b?.upperBound??0),s=cimSymbol(b?.symbol);base??=s;
      if(!Number.isFinite(min)||!Number.isFinite(max)||max<min||!s.color)throw Error("Ngắt lớp ArcGIS không hợp lệ.");
      classes.push({min,max,label:label(b),color:s.color});min=max;tooMany(classes.length);
    }
    if(!base)throw Error("Renderer ngắt lớp không có lớp nào.");
    return {renderer:"graduated",field,...base,classes};
  }
  throw Error("Renderer ArcGIS chưa được hỗ trợ: "+String(r.type));
}
