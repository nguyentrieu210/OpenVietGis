/** Approximate spherical ground distance, not survey accuracy. */
export type XY=[number,number];

export type GridLine={from:XY;to:XY;label:string};
/** Meridians and parallels are straight in an unpitched Mercator view. */
export function geographicGrid(project:(p:XY)=>XY,unproject:(p:XY)=>XY,width:number,height:number):GridLine[]{
 const corners:XY[]=[[0,0],[width,0],[width,height],[0,height]];
 const geographic=corners.map(unproject);
 if(!(width>0&&height>0)||geographic.some(p=>!p.every(Number.isFinite)))return [];
 const extent=(axis:0|1,min:number,max:number):XY=>[
  Math.max(min,Math.min(...geographic.map(p=>p[axis]))),Math.min(max,Math.max(...geographic.map(p=>p[axis]))),
 ];
 const lon=extent(0,-180,180),lat=extent(1,-85.05112878,85.05112878);
 if(lon[1]<=lon[0]||lat[1]<=lat[0])return [];
 const lines:GridLine[]=[];
 function add(axis:0|1,range:XY,count:number){
  const target=(range[1]-range[0])/count,unit=10**Math.floor(Math.log10(target));
  const step=([5,2,1].find(n=>n*unit<=target)??1)*unit;
  const precision=Math.min(9,Math.max(0,-Math.floor(Math.log10(step))));
  const first=Math.ceil(range[0]/step),last=Math.floor(range[1]/step);
  if(!Number.isSafeInteger(first)||!Number.isSafeInteger(last))return;
  for(let n=first;n<=last;n++){
   const value=n*step;
   const a=project(axis===0?[value,lat[1]]:[lon[0],value]),b=project(axis===0?[value,lat[0]]:[lon[1],value]);
   // Clip the projected segment to the viewport before placing the label.
   let enter=0,leave=1;
   for(const j of [0,1] as const){
    const d=b[j]-a[j],limit=j===0?width:height;
    if(d===0){if(a[j]<0||a[j]>limit)leave=-1;continue}
    const t0=-a[j]/d,t1=(limit-a[j])/d;
    enter=Math.max(enter,Math.min(t0,t1));leave=Math.min(leave,Math.max(t0,t1));
   }
   if(!a.every(Number.isFinite)||!b.every(Number.isFinite)||enter>=leave)continue;
   const at=(t:number):XY=>[a[0]+(b[0]-a[0])*t,a[1]+(b[1]-a[1])*t];
   const suffix=value===0?"":axis===0?(value>0?"E":"W"):(value>0?"N":"S");
   lines.push({from:at(enter),to:at(leave),label:Math.abs(value).toFixed(precision)+"°"+suffix});
  }
 }
 add(0,lon,5);add(1,lat,4);return lines;
}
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
