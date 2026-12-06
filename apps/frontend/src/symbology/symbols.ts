// SPEC 093: built-in cartographic symbols shared by the live map, layouts and style interchange.
// The server renderer (apps/api-rust/src/cartography/symbols.rs) keeps the same marker paths; a Rust test checks parity.
// Marker paths use a 24-unit box and only absolute M/L/H/V/C/Z commands so both sides parse them the same way.
// Part modes: "f" fill with the symbol colour, "h" fill white (hollow), "s" stroke with the symbol colour.
export type MarkerPart=readonly ["f"|"h"|"s",string];
export type MarkerDef={label:string;parts:readonly MarkerPart[]};
const C9="M12 3C16.97 3 21 7.03 21 12C21 16.97 16.97 21 12 21C7.03 21 3 16.97 3 12C3 7.03 7.03 3 12 3Z";
const C8="M12 4C16.42 4 20 7.58 20 12C20 16.42 16.42 20 12 20C7.58 20 4 16.42 4 12C4 7.58 7.58 4 12 4Z";
const C5="M12 7C14.76 7 17 9.24 17 12C17 14.76 14.76 17 12 17C9.24 17 7 14.76 7 12C7 9.24 9.24 7 12 7Z";
const C35="M12 8.5C13.93 8.5 15.5 10.07 15.5 12C15.5 13.93 13.93 15.5 12 15.5C10.07 15.5 8.5 13.93 8.5 12C8.5 10.07 10.07 8.5 12 8.5Z";
const C25="M12 9.5C13.38 9.5 14.5 10.62 14.5 12C14.5 13.38 13.38 14.5 12 14.5C10.62 14.5 9.5 13.38 9.5 12C9.5 10.62 10.62 9.5 12 9.5Z";
export const MARKERS={
 circle:{label:"Tròn",parts:[["f",C9]]},
 square:{label:"Vuông",parts:[["f","M4 4H20V20H4Z"]]},
 triangle:{label:"Tam giác",parts:[["f","M12 3L21 20H3Z"]]},
 diamond:{label:"Thoi",parts:[["f","M12 2L22 12L12 22L2 12Z"]]},
 star:{label:"Sao",parts:[["f","M12 2L14.9 8.6L22 9.3L16.6 14L18.2 21L12 17.3L5.8 21L7.4 14L2 9.3L9.1 8.6Z"]]},
 cross:{label:"Chữ thập",parts:[["s","M12 3V21M3 12H21"]]},
 x:{label:"Chữ X",parts:[["s","M5 5L19 19M19 5L5 19"]]},
 "survey-control":{label:"Điểm khống chế tọa độ",parts:[["h","M12 3L21 19H3Z"],["s","M12 3L21 19H3Z"],["f","M12 11.5C13.1 11.5 14 12.4 14 13.5C14 14.6 13.1 15.5 12 15.5C10.9 15.5 10 14.6 10 13.5C10 12.4 10.9 11.5 12 11.5Z"]]},
 benchmark:{label:"Mốc độ cao",parts:[["h",C8],["s",C8],["f","M12 4C16.42 4 20 7.58 20 12H4C4 7.58 7.58 4 12 4Z"]]},
 "boundary-mark":{label:"Mốc ranh giới / địa giới",parts:[["h","M5 5H19V19H5Z"],["s","M5 5H19V19H5Z"],["f",C25]]},
 "parcel-corner":{label:"Điểm góc thửa",parts:[["h",C5],["s",C5]]},
 gnss:{label:"Điểm GNSS",parts:[["h",C9],["s",C9],["f","M12 6L17.5 16H6.5Z"]]},
 traverse:{label:"Điểm đường chuyền",parts:[["h",C8],["s",C8],["f",C25]]},
 "power-pole":{label:"Cột điện",parts:[["s","M12 3V21M6 7H18"],["h",C35],["s",C35]]},
 well:{label:"Giếng",parts:[["f",C8],["h",C35]]},
 tree:{label:"Cây độc lập",parts:[["s","M12 13V21"],["f","M12 3C14.76 3 17 5.24 17 8C17 10.76 14.76 13 12 13C9.24 13 7 10.76 7 8C7 5.24 9.24 3 12 3Z"]]},
} as const satisfies Record<string,MarkerDef>;
export type MarkerId=keyof typeof MARKERS;
export const FILL_PATTERNS={solid:"Tô đặc",none:"Rỗng (chỉ viền)",horizontal:"Gạch ngang",vertical:"Gạch đứng","diagonal-up":"Gạch chéo /","diagonal-down":"Gạch chéo \\",cross:"Lưới ô vuông","diagonal-cross":"Lưới chéo",dots:"Chấm"} as const;
export type FillPattern=keyof typeof FILL_PATTERNS;
/** Dash and gap lengths in multiples of the line width, the map renderer's `line-dasharray` unit. */
export const LINE_DASHES={solid:{label:"Liền",dash:[] as number[]},dash:{label:"Gạch",dash:[4,3]},dot:{label:"Chấm",dash:[1,2]},"dash-dot":{label:"Gạch chấm",dash:[4,2,1,2]},"dash-dot-dot":{label:"Gạch hai chấm",dash:[4,2,1,2,1,2]},"long-dash":{label:"Gạch dài",dash:[8,3]}} as const;
export type LineDash=keyof typeof LINE_DASHES;
export const isMarker=(x:unknown):x is MarkerId=>typeof x==="string"&&Object.hasOwn(MARKERS,x);
export const isFillPattern=(x:unknown):x is FillPattern=>typeof x==="string"&&Object.hasOwn(FILL_PATTERNS,x);
export const isLineDash=(x:unknown):x is LineDash=>typeof x==="string"&&Object.hasOwn(LINE_DASHES,x);
export const dashArray=(d:LineDash|undefined)=>d?[...LINE_DASHES[d].dash]:[];

const HEX=/^#[0-9a-f]{6}$/i;
const rgb=(c:string)=>[1,3,5].map(i=>parseInt(c.slice(i,i+2),16)) as [number,number,number];
/** Image ids are self-describing so any map instance (live, print, Desktop) can rebuild them on demand. */
export const markerImageId=(m:MarkerId,color:string)=>"ovg-marker/"+m+"/"+(HEX.test(color)?color.slice(1).toLowerCase():"000000");
export const patternImageId=(p:FillPattern,color:string)=>"ovg-fill/"+p+"/"+(HEX.test(color)?color.slice(1).toLowerCase():"000000");
export const countImageId=(label:string)=>"ovg-count/"+label;
export type SymbolImageRequest={kind:"marker";marker:MarkerId;color:string}|{kind:"fill";pattern:FillPattern;color:string}|{kind:"count";label:string};
export function parseSymbolImageId(id:string):SymbolImageRequest|null{
 const m=/^ovg-(marker|fill)\/([a-z-]{1,32})\/([0-9a-f]{6})$/.exec(id);
 if(m){const color="#"+m[3];if(m[1]==="marker")return isMarker(m[2])?{kind:"marker",marker:m[2],color}:null;return isFillPattern(m[2])?{kind:"fill",pattern:m[2],color}:null}
 const c=/^ovg-count\/([0-9]{1,6}(?:\.[0-9])?k?)$/.exec(id);
 return c?{kind:"count",label:c[1]!}:null;
}

/** Hatch tiles are computed per pixel (anti-aliased by distance to the hatch line), so no canvas or asset is needed. */
export function patternPixels(p:FillPattern,color:string,pixelRatio=1){
 // Odd widths centre on a pixel row so 1 px hatching stays crisp.
 const pr=Math.max(1,Math.min(4,Math.round(pixelRatio))),S=8*pr,t=pr,half=S/2,mid=half-(t%2)/2,dotR=1.25*pr;
 const data=new Uint8Array(S*S*4);const [r,g,b]=rgb(HEX.test(color)?color:"#000000");
 const near=(u:number)=>{const w=((u%S)+S)%S;return Math.min(w,S-w)};
 for(let y=0;y<S;y++)for(let x=0;x<S;x++){
  const px=x+.5,py=y+.5,line=(d:number)=>Math.max(0,Math.min(1,t/2+.5-d));
  const h=line(Math.abs(py-mid)),v=line(Math.abs(px-mid)),up=line(near(px+py-half)/Math.SQRT2),down=line(near(px-py-half)/Math.SQRT2);
  const cover=p==="solid"?1:p==="none"?0:p==="horizontal"?h:p==="vertical"?v:p==="diagonal-up"?up:p==="diagonal-down"?down:p==="cross"?Math.max(h,v):p==="diagonal-cross"?Math.max(up,down):Math.max(0,Math.min(1,dotR+.5-Math.hypot(px-half,py-half)));
  const o=(y*S+x)*4;data[o]=r;data[o+1]=g;data[o+2]=b;data[o+3]=Math.round(cover*255);
 }
 return {width:S,height:S,data,pixelRatio:pr};
}

/** Standalone SVG for legends, previews and QML embedding. */
export function markerSvg(m:MarkerId,color:string,size=24){
 const c=HEX.test(color)?color:"#000000",parts:readonly MarkerPart[]=MARKERS[m].parts;
 const halo=parts.map(([,d])=>`<path d="${d}" fill="none" stroke="#ffffff" stroke-width="3" stroke-linejoin="round"/>`).join("");
 const body=parts.map(([mode,d])=>mode==="s"?`<path d="${d}" fill="none" stroke="${c}" stroke-width="2" stroke-linejoin="round" stroke-linecap="round"/>`:`<path d="${d}" fill="${mode==="h"?"#ffffff":c}"/>`).join("");
 return `<svg xmlns="http://www.w3.org/2000/svg" data-ovg-marker="${m}" width="${size}" height="${size}" viewBox="0 0 24 24">${halo}${body}</svg>`;
}

type Ctx=CanvasRenderingContext2D|OffscreenCanvasRenderingContext2D;
function canvas(w:number,h:number):{ctx:Ctx;done:()=>ImageData}|null{
 const c=typeof OffscreenCanvas!=="undefined"?new OffscreenCanvas(w,h):typeof document!=="undefined"?Object.assign(document.createElement("canvas"),{width:w,height:h}):null;
 const ctx=c?.getContext("2d") as Ctx|null|undefined;return ctx?{ctx,done:()=>ctx.getImageData(0,0,w,h)}:null;
}
const MARKER_PX=32;
/** Rasterises one marker with Path2D (synchronous), matching markerSvg. */
export function markerImage(m:MarkerId,color:string,pixelRatio=1){
 const pr=Math.max(1,Math.min(4,pixelRatio)),size=Math.round(MARKER_PX*pr),c=canvas(size,size);if(!c)return null;
 const {ctx}=c;ctx.scale(size/24,size/24);ctx.lineJoin="round";ctx.lineCap="round";
 const parts=(MARKERS[m].parts as readonly MarkerPart[]).map(([mode,d])=>[mode,new Path2D(d)] as const);
 ctx.strokeStyle="#ffffff";ctx.lineWidth=3;for(const [,p] of parts)ctx.stroke(p);
 for(const [mode,p] of parts){if(mode==="s"){ctx.strokeStyle=color;ctx.lineWidth=2;ctx.stroke(p)}else{ctx.fillStyle=mode==="h"?"#ffffff":color;ctx.fill(p)}}
 return {image:c.done(),pixelRatio:pr};
}
/** Cluster count badge: text only, because the map style has no glyph server. */
export function countImage(label:string,pixelRatio=1){
 const pr=Math.max(1,Math.min(4,pixelRatio)),h=Math.round(16*pr),w=Math.round((8+label.length*8)*pr),c=canvas(w,h);if(!c)return null;
 const {ctx}=c;ctx.font=`700 ${Math.round(11*pr)}px system-ui,sans-serif`;ctx.textAlign="center";ctx.textBaseline="middle";
 ctx.lineWidth=3*pr;ctx.strokeStyle="rgba(20,32,40,.85)";ctx.strokeText(label,w/2,h/2);ctx.fillStyle="#ffffff";ctx.fillText(label,w/2,h/2);
 return {image:c.done(),pixelRatio:pr};
}

type ImageMap={addImage(id:string,image:ImageData|{width:number;height:number;data:Uint8Array},options?:{pixelRatio?:number}):unknown;hasImage(id:string):boolean;setMissingStyleImageResolver?:(resolver:(id:string)=>void)=>unknown};
/** Builds OVG symbol images on demand for any map renderer instance (live, print capture, Desktop). Other ids stay unresolved. */
export function installSymbolImages(map:ImageMap,pixelRatio=typeof devicePixelRatio==="number"?devicePixelRatio:1){
 map.setMissingStyleImageResolver?.(id=>{
  const req=parseSymbolImageId(id);if(!req||map.hasImage(id))return;
  if(req.kind==="fill"){const p=patternPixels(req.pattern,req.color,pixelRatio);map.addImage(id,{width:p.width,height:p.height,data:p.data},{pixelRatio:p.pixelRatio});return}
  const out=req.kind==="marker"?markerImage(req.marker,req.color,pixelRatio):countImage(req.label,pixelRatio);
  if(out)map.addImage(id,out.image,{pixelRatio:out.pixelRatio});
 });
}

/** Stroke path of one hatch tile of side S for SVG <pattern> (dots are drawn separately). */
export function hatchPath(p:FillPattern|undefined,S:number){
 const h=`M0 ${S/2}H${S}`,v=`M${S/2} 0V${S}`,up=`M${-S/2} ${S/2}L${S/2} ${-S/2}M0 ${S}L${S} 0M${S/2} ${S*1.5}L${S*1.5} ${S/2}`,down=`M${-S/2} ${S/2}L${S/2} ${S*1.5}M0 0L${S} ${S}M${S/2} ${-S/2}L${S*1.5} ${S/2}`;
 const paths:Record<string,string>={horizontal:h,vertical:v,"diagonal-up":up,"diagonal-down":down,cross:h+v,"diagonal-cross":up+down};
 return paths[p??""]??"";
}
