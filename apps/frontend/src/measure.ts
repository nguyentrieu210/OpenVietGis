/** Map measurement on the WGS 84 sphere, shared by the Web and Desktop map tools. */
export type XY=[number,number];
const R=6371008.8,rad=Math.PI/180;
// Spherical law of cosines on the 6371008.8 m mean-radius sphere, the same distance the map renderer reports.
const distance=(a:XY,b:XY)=>R*Math.acos(Math.min(Math.sin(a[1]*rad)*Math.sin(b[1]*rad)+Math.cos(a[1]*rad)*Math.cos(b[1]*rad)*Math.cos((b[0]-a[0])*rad),1));
export function measureLength(points:readonly XY[]){return points.slice(1).reduce((sum,p,i)=>sum+distance(points[i]!,p),0)}
export function measureArea(points:readonly XY[]){if(points.length<3)return 0;let total=0;for(let i=0;i<points.length;i++){const a=points[i]!,b=points[(i+1)%points.length]!;let d=(b[0]-a[0])*rad;if(d>Math.PI)d-=2*Math.PI;if(d< -Math.PI)d+=2*Math.PI;total+=d*(Math.sin(a[1]*rad)+Math.sin(b[1]*rad))}return Math.abs(total)*R*R/2}
export function formatDistance(n:number){return n>=1000?(n/1000).toFixed(3)+" km":n.toFixed(2)+" m"}
export function formatArea(n:number){return n>=10000?(n/10000).toFixed(3)+" ha":n.toFixed(2)+" m²"}
