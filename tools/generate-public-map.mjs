// Original deterministic synthetic city, no third-party assets or real addresses.
import fs from "node:fs";
import path from "node:path";
const out="apps/web-next/public/brand/product";
fs.mkdirSync(out,{recursive:true});
let seed=7826;const rnd=()=>((seed=(Math.imul(1664525,seed)+1013904223)>>>0)/4294967296);
const W=1200,H=760,features=[];
const riverX=y=>640+145*Math.sin(y/180+0.7)-y*.15;
const riverWidth=y=>75+16*Math.sin(y/100);
const inside=(x,y)=>Math.abs(x-riverX(y))<riverWidth(y)/2+12;
const xy=(x,y)=>[+(x/32000-.01875).toFixed(7),+(.011875-y/32000).toFixed(7)];
const poly=(kind,points,props={})=>features.push({type:"Feature",properties:{kind,...props},geometry:{type:"Polygon",coordinates:[[...points,points[0]].map(p=>xy(...p))]}});
const line=(kind,points,props={})=>features.push({type:"Feature",properties:{kind,...props},geometry:{type:"LineString",coordinates:points.map(p=>xy(...p))}});
const pt=(x,y)=>[x+.14*y,y-.12*x];
const valid=pts=>pts.every(([x,y])=>x>4&&x<W-4&&y>4&&y<H-4&&!inside(x,y));
const riverL=[],riverR=[];for(let y=-20;y<=H+20;y+=8){riverL.push([riverX(y)-riverWidth(y)/2,y]);riverR.push([riverX(y)+riverWidth(y)/2,y])}
poly("water",[...riverL,...riverR.reverse()]);
const roadPaths=[];const makeRoad=(points,major)=>{roadPaths.push({points,major});line(major?"arterial":"street",points)};
for(let x=-100;x<1300;x+=43){let segment=[];for(let y=-70;y<900;y+=7){let p=pt(x,y);if(p[0]<0||p[0]>W||p[1]<0||p[1]>H||inside(...p)){if(segment.length>1)makeRoad(segment,x%172===-100%172);segment=[]}else segment.push(p)}if(segment.length>1)makeRoad(segment,false)}
for(let y=-90;y<950;y+=44){let segment=[];for(let x=-130;x<1300;x+=7){let p=pt(x,y);if(p[0]<0||p[0]>W||p[1]<0||p[1]>H||inside(...p)){if(segment.length>1)makeRoad(segment,(y+90)%176===0);segment=[]}else segment.push(p)}if(segment.length>1)makeRoad(segment,false)}
let buildings=0,parcels=0;for(let x=-100;x<1280;x+=43)for(let y=-90;y<930;y+=44){const box=[pt(x+4,y+4),pt(x+39,y+4),pt(x+39,y+40),pt(x+4,y+40)];if(!valid(box))continue;const park=rnd()<.10;poly(park?"park":"parcel",box,{name:park?"Green space":"Sample parcel "+(++parcels)});if(park)continue;
for(let i=0;i<2;i++)for(let j=0;j<2;j++){if(rnd()<.14)continue;const bx=x+7+i*16+rnd()*2,by=y+7+j*16+rnd()*2,bw=9+rnd()*5,bh=9+rnd()*5;let b=[pt(bx,by),pt(bx+bw,by),pt(bx+bw,by+bh),pt(bx,by+bh)];if(valid(b))poly("building",b,{name:"Building "+(++buildings),height:8+Math.round(rnd()*rnd()*92),tone:Math.floor(rnd()*4)})}}
for(const y of [166,390,620]){const pts=[[riverX(y)-110,y+18],[riverX(y),y],[riverX(y)+110,y-18]];makeRoad(pts,true);line("bridge",pts)}
for(let i=0;i<13;i++){const pts=[];for(let a=0;a<=360;a+=4){const t=a*Math.PI/180,rx=46+i*12,ry=30+i*7;pts.push([1060+rx*Math.cos(t)+8*Math.sin(t*3+i*.2),110+ry*Math.sin(t)+5*Math.cos(t*4)])}line("contour",pts,{elevation:20+i*10})}
const markers=[[350,233],[868,438],[220,550],[1000,250],[510,620]];markers.forEach(([x,y],i)=>features.push({type:"Feature",properties:{kind:"marker",name:"Sample "+(i+1)},geometry:{type:"Point",coordinates:xy(x,y)}}));
const data={type:"FeatureCollection",features};fs.writeFileSync(out+"/synthetic-city.geojson",JSON.stringify(data));
const inv=p=>[(p[0]+.01875)*32000,(.011875-p[1])*32000].map(v=>v.toFixed(1)).join(",");
const pathOf=f=>{const coords=f.geometry.type==="Polygon"?f.geometry.coordinates[0]:f.geometry.coordinates;return "M"+coords.map(inv).join("L")+(f.geometry.type==="Polygon"?"Z":"")};
const escape=s=>s.replaceAll("&","&amp;").replaceAll("<","&lt;");
for(const mode of ["street","parcel","terrain"]){
const palette=mode==="street"?{bg:"#0b1929",water:"#123f61",parcel:"#1b3042",park:"#214e4a",building:["#39566a","#2b475b","#41677a","#304d60"],road:"#718794",major:"#a8bac2",contour:"#3d6873",edge:"#203c50"}:mode==="parcel"?{bg:"#13242c",water:"#15465b",parcel:"#203c41",park:"#245348",building:["#64828a","#4e7177","#769797","#3e626b"],road:"#718d95",major:"#b3c1b8",contour:"#3d746b",edge:"#34c9ac"}:{bg:"#132d31",water:"#174f68",parcel:"#21433f",park:"#3b6952",building:["#52776d","#45695e","#76907a","#35584d"],road:"#77948c",major:"#c2ba8d",contour:"#8da67b",edge:"#305e50"};
let svg='<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="760" viewBox="0 0 1200 760"><rect width="1200" height="760" fill="'+palette.bg+'"/>';
for(const kind of ["water","park","parcel","building","street","arterial","bridge","contour","marker"]){for(const f of features.filter(x=>x.properties.kind===kind)){const g=f.geometry;if(kind==="marker"){const [x,y]=inv(g.coordinates).split(",");svg+='<circle cx="'+x+'" cy="'+y+'" r="13" fill="#24e5c1" opacity=".16"/><circle cx="'+x+'" cy="'+y+'" r="4" fill="#62f4d4" stroke="#d9fff4" stroke-width="1"/>';continue}
if(g.type==="Polygon"){const fill=kind==="building"?palette.building[f.properties.tone]:palette[kind];svg+='<path d="'+pathOf(f)+'" fill="'+fill+'"'+(kind==="parcel"?' stroke="'+palette.edge+'" stroke-width="'+(mode==="parcel"?1.3:.55)+'"':'')+'/>'}
else {const stroke=kind==="contour"?palette.contour:kind==="street"?palette.road:palette.major;const w=kind==="street"?1.05:kind==="contour"?(mode==="terrain"?1.25:.65):3.6;svg+='<path d="'+pathOf(f)+'" fill="none" stroke="'+stroke+'" stroke-width="'+w+'" opacity="'+(kind==="contour"&&mode!=="terrain"?.42:.8)+'" stroke-linejoin="round"/>'}}}
svg+='<g fill="#b5d3df" font-family="system-ui,sans-serif" font-size="12" letter-spacing="2" opacity=".8"><text x="277" y="135">NORTH DISTRICT</text><text x="870" y="332">EAST DISTRICT</text><text x="110" y="647">RIVERSIDE</text><text x="1025" y="145">+ 140 m</text><text x="675" y="445" transform="rotate(-71 675 445)" fill="#83bfdc">SAMPLE RIVER</text></g><g transform="translate(1123 60)" stroke="#d5e7ed" fill="none"><path d="M0 23V0M-7 9L0 0L7 9" stroke-width="2"/><text x="-4" y="-7" font-size="11" fill="#d5e7ed" stroke="none">N</text></g><g transform="translate(1020 710)" fill="#d5e7ed"><path d="M0 0H100M0 -5V5M50 -5V5M100 -5V5" stroke="#d5e7ed" stroke-width="1"/><text y="19" font-size="10">SYNTHETIC GRID</text></g></svg>';
fs.writeFileSync(out+"/city-"+mode+".svg",svg);
}
console.log("Generated",features.length,"features,",buildings,"buildings,",parcels,"parcels");
