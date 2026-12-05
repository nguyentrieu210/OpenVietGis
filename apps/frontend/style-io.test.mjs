import assert from "node:assert/strict";
import test from "node:test";
import { parseLyrx, parseStyle, toQML, toSLD } from "./src/symbology/style-io.ts";

const base = { family: "Polygon", color: "#3366cc", opacity: 0.5, width: 2, radius: 5 };

test("SLD: single, categorized and graduated rules with escaped values", () => {
  const single = toSLD("Thửa <đất>", { ...base, renderer: "single", classes: [] });
  assert.match(single, /<StyledLayerDescriptor version="1.0.0"/);
  assert.match(single, /Thửa &lt;đất&gt;/);
  assert.match(single, /<PolygonSymbolizer><Fill><CssParameter name="fill">#3366cc/);
  const cat = toSLD("L", { ...base, renderer: "categorized", field: "loai", classes: [{ value: "ONT", color: "#ff0000" }, { value: "A&B", color: "#00ff00" }] });
  assert.equal((cat.match(/<Rule>/g) ?? []).length, 2);
  assert.match(cat, /<ogc:Literal>A&amp;B<\/ogc:Literal>/);
  const grad = toSLD("L", { ...base, family: "Point", renderer: "graduated", field: "dt", classes: [{ min: 0, max: 10, color: "#111111" }, { min: 10, max: 20, color: "#222222" }] });
  assert.match(grad, /PropertyIsGreaterThanOrEqualTo.*<ogc:Literal>10<\/ogc:Literal>/s);
  assert.match(grad, /<PointSymbolizer>/);
});

test("QML: renderer types and category / range lists", () => {
  assert.match(toQML({ ...base, renderer: "single", classes: [] }), /<renderer-v2 type="singleSymbol">/);
  const cat = toQML({ ...base, family: "LineString", renderer: "categorized", field: "loai", classes: [{ value: "a", color: "#ff0000" }] });
  assert.match(cat, /type="categorizedSymbol" attr="loai"/);
  assert.match(cat, /<category value="a" symbol="0"/);
  assert.match(cat, /name="line_color" value="255,0,0,255"/);
  const grad = toQML({ ...base, renderer: "graduated", field: "dt", classes: [{ min: 1, max: 2, color: "#000000" }] });
  assert.match(grad, /<range lower="1" upper="2" symbol="0"/);
});

test("SLD uses non-overlapping lower boundaries after first class",()=>{
 const s=toSLD("L",{...base,renderer:"graduated",field:"x",classes:[{min:0,max:10,color:"#000000"},{min:10,max:20,color:"#ffffff"}]});
 assert.match(s,/<ogc:PropertyIsGreaterThan><ogc:PropertyName>x<\/ogc:PropertyName><ogc:Literal>10<\/ogc:Literal>/);
});


function domParser() {
  const decode = (value) => value.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, "\"").replace(/&apos;/g, "'").replace(/&amp;/g, "&");
  const descendants = (node) => node.children.flatMap(child => [child, ...descendants(child)]);
  return {
    parseFromString(xml) {
      const doc = {
        documentElement: null,
        getElementsByTagName() {
          return this.documentElement ? [this.documentElement, ...descendants(this.documentElement)] : [];
        }
      };
      const stack = [];
      const tokens = xml.match(/<!--[\s\S]*?-->|<![^>]*>|<\/?[^>]+>|[^<]+/g) ?? [];
      for (const token of tokens) {
        if (token.startsWith("<!--") || token.startsWith("<!") || token.startsWith("<?")) continue;
        if (token.startsWith("</")) { stack.pop(); continue; }
        if (token.startsWith("<")) {
          const tag = token.match(/^<([^\s/>]+)/)?.[1];
          if (!tag) continue;
          const attrs = Object.fromEntries([...token.matchAll(/([A-Za-z_:][\w:.-]*)\s*=\s*"([^"]*)"/g)].map(m => [m[1], decode(m[2])]));
          const node = {
            localName: tag.split(":").at(-1),
            attrs,
            children: [],
            content: [],
            getAttribute(name) { return Object.hasOwn(this.attrs, name) ? this.attrs[name] : null; },
            getElementsByTagName() { return descendants(this); },
            get textContent() { return this.content.map(part => typeof part === "string" ? part : part.textContent).join(""); }
          };
          if (stack.length) {
            stack.at(-1).children.push(node);
            stack.at(-1).content.push(node);
          } else doc.documentElement = node;
          if (!/\/\s*>$/.test(token)) stack.push(node);
          continue;
        }
        if (stack.length) stack.at(-1).content.push(decode(token));
      }
      return doc;
    }
  };
}

test("QML round-trip imports point colour, opacity, width and radius", () => {
  const spec = { ...base, family: "Point", renderer: "single", color: "#3366cc", opacity: 0.4, width: 2, radius: 5, classes: [] };
  const xml = toQML(spec);
  assert.match(xml, /name="outline_width" value="0\.52"/);
  const parsed = parseStyle(xml, domParser());
  assert.equal(parsed.renderer, "single");
  assert.equal(parsed.color, "#3366cc");
  assert.ok(Math.abs(parsed.opacity - spec.opacity) < 1 / 255);
  assert.equal(parsed.width, spec.width);
  assert.equal(parsed.radius, spec.radius);
});

test("SLD round-trip imports line opacity and graduated class rules", () => {
  const spec = {
    ...base, family: "LineString", renderer: "graduated", field: "value", opacity: 0.4, width: 2,
    classes: [{ min: 0, max: 10, color: "#111111" }, { min: 10, max: 20, color: "#222222" }]
  };
  const xml = toSLD("Lines", spec);
  assert.match(xml, /name="stroke-opacity">0\.4/);
  const parsed = parseStyle(xml, domParser());
  assert.equal(parsed.renderer, "graduated");
  assert.equal(parsed.field, "value");
  assert.equal(parsed.classes.length, 2);
  assert.equal(parsed.classes[0].min, 0);
  assert.equal(parsed.width, spec.width);
  assert.equal(parsed.opacity, spec.opacity);
});

test("QML round-trip imports categorized values and class colours", () => {
  const spec = {
    ...base, family: "Polygon", renderer: "categorized", field: "kind",
    classes: [{ value: "residential", color: "#ff0000" }, { value: "green", color: "#00ff00" }]
  };
  const parsed = parseStyle(toQML(spec), domParser());
  assert.equal(parsed.renderer, "categorized");
  assert.equal(parsed.field, spec.field);
  assert.deepEqual(parsed.classes.map(({ value, color }) => ({ value, color })), spec.classes);
});

test("SLD round-trip imports categorized values and class colours", () => {
  const spec = {
    ...base, family: "Polygon", renderer: "categorized", field: "kind",
    classes: [{ value: "residential", color: "#ff0000" }, { value: "green", color: "#00ff00" }]
  };
  const parsed = parseStyle(toSLD("Areas", spec), domParser());
  assert.equal(parsed.renderer, "categorized");
  assert.equal(parsed.field, spec.field);
  assert.deepEqual(parsed.classes.map(({ value, color }) => ({ value, color })), spec.classes);
});

test("two-layer line casing round-trips through SLD and QML",()=>{
 const spec={...base,family:"LineString",renderer:"single",classes:[],casing:{color:"#101010",extraWidth:4}};
 for(const xml of [toSLD("Road",spec),toQML(spec)]){
  const p=parseStyle(xml,domParser());
  assert.equal(p.family,"LineString");assert.equal(p.color,spec.color);assert.equal(p.width,spec.width);
  assert.equal(p.casing.color,spec.casing.color);assert.ok(Math.abs(p.casing.extraWidth-4)<1e-9);
 }
 assert.throws(()=>parseStyle('<!DOCTYPE qgis [<!ENTITY x SYSTEM "file:///etc/passwd">]><qgis/>',domParser()));
});

test("SPEC 093: markers, hatches and dashes round-trip through SLD and QML",()=>{
 const cases=[
  {...base,family:"Point",renderer:"single",classes:[],marker:"boundary-mark"},
  {...base,family:"Point",renderer:"single",classes:[],marker:"x"},
  {...base,family:"Polygon",renderer:"single",classes:[],fillPattern:"diagonal-up",dash:"dash"},
  {...base,family:"Polygon",renderer:"categorized",field:"k",classes:[{value:"a",color:"#ff0000"}],fillPattern:"dots"},
  {...base,family:"Polygon",renderer:"single",classes:[],fillPattern:"none"},
  {...base,family:"Polygon",renderer:"single",classes:[],fillPattern:"diagonal-cross"},
  {...base,family:"LineString",renderer:"single",classes:[],dash:"dash-dot-dot"},
  {...base,family:"LineString",renderer:"graduated",field:"v",classes:[{min:0,max:1,color:"#000000"}],dash:"long-dash"},
 ];
 for(const spec of cases)for(const [kind,xml] of [["SLD",toSLD("L",spec)],["QML",toQML(spec)]]){
  const p=parseStyle(xml,domParser()),label=kind+" "+JSON.stringify(spec);
  assert.equal(p.marker,spec.marker,label);assert.equal(p.fillPattern,spec.fillPattern,label);assert.equal(p.dash,spec.dash,label);
  assert.equal(p.width,spec.width,label+" keeps the outline width, not the hatch stroke");
  if(spec.classes.length)assert.equal(p.classes[0].color,spec.classes[0].color,label);
  else if(spec.fillPattern!=="none")assert.equal(p.color,spec.color,label);
 }
 assert.match(toSLD("L",cases[2]),/<GraphicFill><Graphic><Mark><WellKnownName>shape:\/\/slash</);
 assert.match(toSLD("L",cases[2]),/name="stroke-dasharray">8 6</);
 assert.match(toQML(cases[2]),/name="style" value="b_diagonal"/);
 assert.match(toQML(cases[2]),/name="outline_style" value="dash"/);
 assert.match(toQML(cases[0]),/class="SvgMarker".*name="name" value="base64:/);
 assert.match(toSLD("L",cases[0]),/<WellKnownName>square<\/WellKnownName>.*<VendorOption name="ovg-marker">boundary-mark</);
 assert.doesNotMatch(toSLD("L",cases[1]),/VendorOption/);
 assert.match(toQML(cases[7]),/name="use_custom_dash" value="1".*name="customdash" value="4.16;1.56"/);
 // Plain styles written before SPEC 093 still parse without symbol fields.
 const old=parseStyle(toSLD("L",{...base,renderer:"single",classes:[]}),domParser());
 assert.equal(old.marker,undefined);assert.equal(old.fillPattern,undefined);assert.equal(old.dash,undefined);
});

// Minimal ArcGIS Pro CIM documents in the shape Pro writes them (zero defaults omitted).
const rgb=(r,g,b,a=100)=>({type:"CIMRGBColor",values:[r,g,b,a]});
const stroke=(color,width,dash)=>({type:"CIMSolidStroke",enable:true,color,width,...(dash?{effects:[{type:"CIMGeometricEffectDashes",dashTemplate:dash}]}:{})});
const polygon=(...layers)=>({type:"CIMSymbolReference",symbol:{type:"CIMPolygonSymbol",symbolLayers:layers}});
const lyrx=renderer=>JSON.stringify({type:"CIMLayerDocument",version:"3.1.0",layers:["CIMPATH=map/thua.json"],layerDefinitions:[{type:"CIMGroupLayer",name:"Nhóm"},{type:"CIMFeatureLayer",name:"Thửa",renderer}]});

test("SPEC 093: ArcGIS .lyrx simple renderer maps colour, points to pixels, hatch and dash",()=>{
 const p=parseStyle(lyrx({type:"CIMSimpleRenderer",symbol:polygon(stroke(rgb(0,0,0),1.5,[6,4.5]),{type:"CIMHatchFill",enable:true,rotation:45,separation:5,lineSymbol:{type:"CIMLineSymbol",symbolLayers:[stroke(rgb(200,0,0,80),1)]}},{type:"CIMSolidFill",enable:true,color:rgb(255,255,255)})}),domParser());
 assert.equal(p.renderer,"single");assert.equal(p.family,"Polygon");
 assert.equal(p.color,"#c80000");assert.equal(p.opacity,0.8);assert.equal(p.width,2);
 assert.equal(p.fillPattern,"diagonal-up");assert.equal(p.dash,"dash");
 const cross=parseLyrx(lyrx({type:"CIMSimpleRenderer",symbol:polygon({type:"CIMHatchFill",lineSymbol:{type:"CIMLineSymbol",symbolLayers:[stroke(rgb(0,0,0),1)]}},{type:"CIMHatchFill",rotation:90,lineSymbol:{type:"CIMLineSymbol",symbolLayers:[stroke(rgb(0,0,0),1)]}})}));
 assert.equal(cross.fillPattern,"cross");
 const outline=parseLyrx(lyrx({type:"CIMSimpleRenderer",symbol:polygon(stroke({type:"CIMGrayColor",values:[51,100]},0.75))}));
 assert.equal(outline.fillPattern,"none");assert.equal(outline.color,"#333333");assert.equal(outline.width,1);
 const point=parseLyrx(lyrx({type:"CIMSimpleRenderer",symbol:{type:"CIMSymbolReference",symbol:{type:"CIMPointSymbol",symbolLayers:[{type:"CIMVectorMarker",enable:true,size:6,markerGraphics:[{type:"CIMMarkerGraphic",symbol:polygon(stroke(rgb(255,255,255),0.75),{type:"CIMSolidFill",color:{type:"CIMHSVColor",values:[120,100,50,100]}})}]}]}}}));
 assert.deepEqual([point.family,point.color,point.radius,point.width],["Point","#008000",4,1]);
 assert.equal(point.marker,undefined,"no geometry keeps the circle");
 // Pro's built-in marker outlines in its 10-unit frame.
 const shape=(geometry,rotation)=>parseLyrx(lyrx({type:"CIMSimpleRenderer",symbol:{type:"CIMSymbolReference",symbol:{type:"CIMPointSymbol",symbolLayers:[{type:"CIMVectorMarker",size:8,rotation,markerGraphics:[{type:"CIMMarkerGraphic",geometry,symbol:polygon({type:"CIMSolidFill",color:rgb(0,0,0)})}]}]}}})).marker;
 const square={rings:[[[-5,-5],[-5,5],[5,5],[5,-5],[-5,-5]]]};
 assert.equal(shape(square),"square");assert.equal(shape(square,45),"diamond");
 assert.equal(shape({rings:[[[0,5],[5,0],[0,-5],[-5,0],[0,5]]]}),"diamond");
 assert.equal(shape({rings:[[[-5,-4],[0,5],[5,-4],[-5,-4]]]}),"triangle");
 const star=Array.from({length:10},(_,i)=>{const t=Math.PI/2+i*Math.PI/5,r=i%2?2:5;return [r*Math.cos(t),r*Math.sin(t)]});
 assert.equal(shape({rings:[[...star,star[0]]]}),"star");
 const plus=[[-1,5],[1,5],[1,1],[5,1],[5,-1],[1,-1],[1,-5],[-1,-5],[-1,-1],[-5,-1],[-5,1],[-1,1]];
 assert.equal(shape({rings:[[...plus,plus[0]]]}),"cross");assert.equal(shape({rings:[[...plus,plus[0]]]},45),"x");
 assert.equal(shape({paths:[[[-5,-5],[5,5]],[[-5,5],[5,-5]]]}),"x");
 assert.equal(shape({curveRings:[[[0,5],{a:[[0,5],[0,0],0,1]}]]}),undefined);
 assert.equal(shape({rings:[[[0,0],["x",1],[1,1],[0,0]]]}),undefined);
 const line=parseLyrx(lyrx({type:"CIMSimpleRenderer",symbol:{type:"CIMSymbolReference",symbol:{type:"CIMLineSymbol",symbolLayers:[stroke({type:"CIMCMYKColor",values:[0,100,100,0,50]},3,[3,6,15,6])]}}}));
 assert.deepEqual([line.family,line.color,line.opacity,line.width,line.dash],["LineString","#ff0000",0.5,4,"dash-dot"]);
});

test("SPEC 093: ArcGIS .lyrx unique values and class breaks become categorized and graduated classes",()=>{
 const cls=(label,values,color)=>({type:"CIMUniqueValueClass",label,symbol:polygon({type:"CIMSolidFill",color}),values:values.map(v=>({type:"CIMUniqueValue",fieldValues:[v]}))});
 const u=parseLyrx(lyrx({type:"CIMUniqueValueRenderer",fields:["loai_dat"],groups:[{type:"CIMUniqueValueGroup",classes:[cls("Đất ở",["ONT","ODT"],rgb(255,160,255)),cls("Lúa",["LUC"],rgb(255,252,140))]}]}));
 assert.equal(u.renderer,"categorized");assert.equal(u.field,"loai_dat");
 assert.deepEqual(u.classes,[{value:"ONT",label:"Đất ở",color:"#ffa0ff"},{value:"ODT",label:"Đất ở",color:"#ffa0ff"},{value:"LUC",label:"Lúa",color:"#fffc8c"}]);
 const brk=(upperBound,color)=>({type:"CIMClassBreak",label:"≤ "+upperBound,upperBound,symbol:{type:"CIMSymbolReference",symbol:{type:"CIMLineSymbol",symbolLayers:[stroke(color,2)]}}});
 const g=parseLyrx(lyrx({type:"CIMClassBreaksRenderer",field:"dien_tich",classBreakType:"GraduatedColor",breaks:[brk(100,rgb(0,0,255)),brk(500,rgb(255,0,0))]}));
 assert.equal(g.renderer,"graduated");assert.equal(g.field,"dien_tich");assert.equal(g.family,"LineString");
 assert.deepEqual(g.classes.map(c=>[c.min,c.max,c.color]),[[0,100,"#0000ff"],[100,500,"#ff0000"]]);
});

test("SPEC 093: ArcGIS .lyrx rejects what it cannot map with a clear message",()=>{
 const rejects=(text,re)=>assert.throws(()=>parseLyrx(text),re);
 rejects("{not json",/không phải JSON/);
 rejects(JSON.stringify({type:"CIMLayerDocument",layerDefinitions:[{type:"CIMRasterLayer"}]}),/CIMFeatureLayer/);
 rejects(lyrx({type:"CIMHeatMapRenderer"}),/Renderer ArcGIS chưa được hỗ trợ: CIMHeatMapRenderer/);
 rejects(lyrx({type:"CIMUniqueValueRenderer",fields:["a","b"],groups:[]}),/một trường/);
 rejects(lyrx({type:"CIMClassBreaksRenderer",field:"v",minimumBreak:10,breaks:[{upperBound:5,symbol:polygon({type:"CIMSolidFill",color:rgb(0,0,0)})}]}),/Ngắt lớp/);
 rejects(lyrx({type:"CIMSimpleRenderer",symbol:polygon({type:"CIMSolidFill",color:{type:"CIMLABColor",values:[50,0,0,100]}})}),/CIMLABColor/);
 rejects(lyrx({type:"CIMSimpleRenderer",symbol:{type:"CIMSymbolReference",symbol:{type:"CIMMeshSymbol"}}}),/CIMMeshSymbol/);
 const many=Array.from({length:1001},(_,i)=>({type:"CIMUniqueValueClass",symbol:polygon({type:"CIMSolidFill",color:rgb(0,0,0)}),values:[{fieldValues:[String(i)]}]}));
 rejects(lyrx({type:"CIMUniqueValueRenderer",fields:["a"],groups:[{classes:many}]}),/tối đa 1000/);
 rejects(" ".repeat(2_000_001),/quá lớn/);
});
