/** Approximate spherical ground distance, not survey accuracy. */
export type XY=[number,number];
export type ScaleBar={metres:number;pixels:number;label:string;variation:number;denominator:number};
function valid(p:XY){return p.every(Number.isFinite)&&Math.abs(p[1])<=85.051129}
export function groundDistance(a:XY,b:XY):number{
 if(!valid(a)||!valid(b))throw Error("INVALID_LAYOUT_COORDINATE");
 const rad=Math.PI/180,dlat=(b[1]-a[1])*rad,dlon=(((b[0]-a[0]+540)%360+360)%360-180)*rad;
 const h=Math.sin(dlat/2)**2+Math.cos(a[1]*rad)*Math.cos(b[1]*rad)*Math.sin(dlon/2)**2;
 return 2*6371008.8*Math.asin(Math.sqrt(Math.min(1,Math.max(0,h))));
}
/** Centre-local scale, with a sampled variation guard across the printed frame.
 * source pixels are CSS pixels; frame width is actual output pixels. */
export function layoutScale(unproject:(p:XY)=>XY,width:number,height:number,frameWidth:number,pagePixels:number,pageMm:number,pitch:number):ScaleBar|null{
 if(![width,height,frameWidth,pagePixels,pageMm,pitch].every(Number.isFinite)||width<64||height<64||frameWidth<64||pagePixels<=0||pageMm<=0||Math.abs(pitch)>.001)return null;
 try{
  const span=Math.min(100,width/4),cx=width/2;
  const samples=[height*.2,height*.5,height*.8].map(y=>groundDistance(unproject([cx-span/2,y]),unproject([cx+span/2,y]))/span);
  const center=samples[1]!;
  if(!Number.isFinite(center)||center<=0)return null;
  const variation=Math.max(...samples.map(s=>Math.abs(s/center-1)));
  if(variation>.05)return null;
  const mPerOutputPixel=center*width/frameWidth;
  const maxMetres=mPerOutputPixel*Math.min(220,frameWidth*.35);
  if(maxMetres<=0)return null;
  const power=10**Math.floor(Math.log10(maxMetres));
  const metres=[5,2,1].map(x=>x*power).find(x=>x<=maxMetres);
  if(metres===undefined||metres/mPerOutputPixel<24)return null;
  const label=metres>=1000?(metres/1000).toLocaleString("vi-VN")+" km":metres.toLocaleString("vi-VN",{maximumFractionDigits:3})+" m";
  return {metres,pixels:metres/mPerOutputPixel,label,variation,denominator:mPerOutputPixel*pagePixels/pageMm*1000};
 }catch{return null}
}
export type LegendEntry={label:string;color:string|null};
export function legendFromLayers(items:readonly {label:string;paint:unknown}[]):LegendEntry[]{
 if(items.length>12)throw Error("LAYOUT_LEGEND_LIMIT");
 return items.map(({label,paint})=>{
  if(!label.trim())throw Error("INVALID_LAYOUT_LEGEND");
  return {label:label.slice(0,160),color:typeof paint==="string"&&/^#[\da-fA-F]{6}$/.test(paint)?paint:null};
 });
}
