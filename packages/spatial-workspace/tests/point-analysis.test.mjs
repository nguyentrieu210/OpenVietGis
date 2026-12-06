import {test} from "node:test";
import assert from "node:assert/strict";
import {asprsClass,classCounts,filterPoints,fromEcef,lineOfSight,measure,profile,profileCsv,segment,sunSwitch,toEcef,toEnu,validateDisplay} from "../src/point-analysis.ts";
import {objToGlb,parseStaticModel} from "../src/gltf.ts";

// 1e-5 degree of latitude is about 1.1 m; of longitude at 10°N about 1.096 m.
const at=(e,n,h=10)=>({longitude:106+e/109640,latitude:10+n/110608,height:h});
const pts=[
 {...at(0,0,5),intensity:10,classification:2},
 {...at(1,0,6),intensity:200,classification:6},
 {...at(2,0,7),intensity:300,classification:2},
 {...at(3,0,30),intensity:50},
];

test("filters by class, height and intensity; counts classes; validates display",()=>{
 assert.equal(filterPoints(pts,undefined),pts);
 assert.deepEqual(filterPoints(pts,{hidden:[6]}).map(p=>p.classification),[2,2,undefined]);
 assert.equal(filterPoints(pts,{height:[5,7]}).length,3);
 assert.equal(filterPoints(pts,{intensity:[100,300],hidden:[0]}).length,2);
 assert.deepEqual(classCounts(pts),[[0,1],[2,2],[6,1]]);
 assert.equal(asprsClass(2).name,"Mặt đất");
 assert.match(asprsClass(64).name,/64/);
 assert.throws(()=>validateDisplay({colorMode:"classification",pixelSize:3,filter:{height:[5,1]}}));
 assert.throws(()=>validateDisplay({colorMode:"x",pixelSize:3}));
 assert.doesNotThrow(()=>validateDisplay({colorMode:"classification",pixelSize:3,filter:{hidden:[7,18],intensity:[0,65535]}}));
});

test("geodesy round trip and survey measurement conventions",()=>{
 const p={longitude:106.7,latitude:10.8,height:123.456},q=fromEcef(toEcef(p));
 assert.ok(Math.abs(q.longitude-p.longitude)<1e-9&&Math.abs(q.latitude-p.latitude)<1e-9&&Math.abs(q.height-p.height)<1e-6);
 const [e,n,u]=toEnu(at(0,0,0),at(30,40,0));
 assert.ok(Math.abs(e-30)<0.05&&Math.abs(n-40)<0.05&&Math.abs(u)<0.01);
 const s=segment(at(0,0,0),at(30,40,12));
 assert.ok(Math.abs(s.horizontal-50)<0.05);assert.equal(s.dh,12);assert.ok(Math.abs(s.slope-Math.hypot(50,12))<0.05);
 const m=measure([at(0,0,1),at(10,0,2),at(10,10,3)]);
 assert.equal(m.segments.length,2);assert.ok(Math.abs(m.horizontal-20)<0.05);assert.equal(m.dh,2);
 const area=measure([at(0,0),at(20,0),at(20,10),at(0,10)],true);
 assert.ok(Math.abs(area.area-200)<0.5);assert.ok(Math.abs(area.perimeter-60)<0.1);
 assert.throws(()=>measure([at(0,0),at(10,10),at(10,0),at(0,10)],true));
 assert.throws(()=>measure([at(0,0)]));
});

test("profile corridor selection, ordering and CSV",()=>{
 const cloud=[...pts,{...at(1.5,0.4,9),intensity:0,classification:5},{...at(1.5,3,9),intensity:0,classification:5},{...at(-1,0,9),intensity:0}];
 const {rows,length}=profile(cloud,at(0,0),at(3.5,0),1);
 assert.ok(Math.abs(length-3.5)<0.01);
 assert.deepEqual(rows.map(r=>r.classification),[2,6,5,2,0]);
 assert.ok(rows.every((r,i)=>i===0||r.station>=rows[i-1].station));
 assert.ok(Math.abs(rows[2].offset-0.4)<0.01);
 const csv=profileCsv(rows).trim().split("\n");
 assert.equal(csv[0],"station_m,offset_m,height_m,classification,longitude,latitude");assert.equal(csv.length,6);
 assert.throws(()=>profile(cloud,at(0,0),at(3,0),0));
});

test("line of sight finds the first obstruction and reports missing heights as undetermined",()=>{
 const wall=(lon)=>lon>106+5/109640&&lon<106+6/109640?50:0;
 const blocked=lineOfSight(at(0,0,10),at(10,0,10),wall);
 assert.equal(blocked.visible,false);assert.ok(blocked.fraction>0.45&&blocked.fraction<0.65);
 const clear=lineOfSight(at(0,0,60),at(10,0,60),wall);
 assert.equal(clear.visible,true);assert.equal(clear.unknown,0);
 // No heights (sampling unsupported or tiles not loaded) must not read as visible.
 const none=lineOfSight(at(0,0,10),at(10,0,10),()=>undefined);
 assert.equal(none.visible,null);assert.equal(none.unknown,none.samples-1);
 const gap=(lon)=>lon<106+2/109640?undefined:0;
 assert.equal(lineOfSight(at(0,0,60),at(10,0,60),gap).visible,null);
 const partial=lineOfSight(at(0,0,10),at(10,0,10),lon=>lon<106+2/109640?undefined:wall(lon));
 assert.equal(partial.visible,false);assert.ok(partial.unknown>0);
 assert.throws(()=>lineOfSight(at(0,0),at(0,0),wall));
});

test("sun switch restores exactly the state saved on the first enable and ignores a stray off",()=>{
 let scene="before";const restored=[];
 const sun=sunSwitch(()=>scene,s=>restored.push(s));
 assert.equal(sun(false),false);assert.deepEqual(restored,[]);
 assert.equal(sun(true),true);scene="sun at 10:00";assert.equal(sun(true),true);
 assert.equal(sun(false),true);assert.deepEqual(restored,["before"]);
 assert.equal(sun(false),false);assert.deepEqual(restored,["before"]);
});

test("OBJ converts to a bounded GLB accepted by the static model parser",()=>{
 const obj="# quad\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1/1/1 2/2/1 3/3/1 4/4/1\nf -4 -2 -1\n";
 const model=parseStaticModel(objToGlb(obj),"glb");
 assert.equal(model.triangles,3);assert.equal(model.positions.length,27);
 assert.throws(()=>objToGlb("v 0 0 0\nf 1 2 3\n"));
 assert.throws(()=>objToGlb("v 0 0 nan\nf 1 1 1\n"));
 assert.throws(()=>objToGlb("v 0 0 0\n"));
});
