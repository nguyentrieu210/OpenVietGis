import assert from "node:assert/strict";
import test from "node:test";
import { computeBreaks, gradClassIndex, gradColor, zoomScale } from "./src/symbology/graduated.ts";

test("equal and quantile breaks, class lookup and colour ramp", () => {
  assert.deepEqual(computeBreaks([0, 10, 20, 30, 40], 4, "equal"), [0, 10, 20, 30, 40]);
  const q = computeBreaks([1, 1, 1, 2, 3, 100], 3, "quantile");
  assert.equal(q[0], 1); assert.equal(q.at(-1), 100);
  assert.ok(q.every((x, i) => i === 0 || x > q[i - 1]), "breaks strictly increase");
  assert.deepEqual(computeBreaks([5, 5], 3, "equal"), [5, 5]);
  const b = [0, 10, 20];
  assert.equal(gradClassIndex(0, b), 0); assert.equal(gradClassIndex(10, b), 0);
  assert.equal(gradClassIndex("15,5", b), 1); assert.equal(gradClassIndex(25, b), 1); assert.equal(gradClassIndex(-3, b), 0); assert.equal(gradClassIndex("x", b), -1);
  const v = { gradField: "", gradBreaks: b, gradFrom: "#000000", gradTo: "#ffffff" };
  assert.equal(gradColor(0, v), "#000000"); assert.equal(gradColor(1, v), "#ffffff"); assert.equal(gradColor(-1, v), "#bdbdbd");
  assert.equal(zoomScale(0), "1:591.657.550");
});

import {numeric,validBreaks,gradKey} from "./src/symbology/graduated.ts";
test("graduated nulls, precise legend keys and persisted breaks",()=>{
 for(const x of [null,"", " ",true,[],{},Infinity,"0x10"])assert.equal(numeric(x),null);
 assert.equal(numeric(" 15,5 "),15.5);
 assert.equal(validBreaks([1,1]),true);
 for(const b of [[1,0],[0,1,1],[0,Infinity],[]])assert.equal(validBreaks(b),false);
 const v={gradBreaks:[0,0.00001,0.00002]};
 assert.notEqual(gradKey(0,v),gradKey(0.000015,v));
});

import {cleanGradColors,gradLegend} from "./src/symbology/graduated.ts";
test("custom class colors persist, invalid keys ignored and legend uses same color",()=>{
 const b=[0,10,20,30],colors=cleanGradColors({"0":"#ff0000","1":"#00ff00","2":"#0000ff","3":"#123456","-1":"#111111"},b);
 assert.deepEqual(colors,{"0":"#ff0000","1":"#00ff00","2":"#0000ff"});
 const ramp={gradField:"value",gradFrom:"#ff0000",gradTo:"#0000ff",gradBreaks:b,gradColors:colors};
 assert.equal(gradColor(1,ramp),"#00ff00");
 assert.equal(gradColor(3,ramp),"#bdbdbd");
 assert.equal(gradLegend([],ramp)[1].color,"#00ff00");
});

import {isGradMode,validBreaks as validEdges} from "./src/symbology/graduated.ts";
test("SPEC 093: natural breaks, standard deviation and pretty classes",()=>{
 assert.deepEqual(computeBreaks([22,1,2,3,10,11,12,20,21],3,"jenks"),[1,3,12,22]);
 // Large inputs are sampled (min and max kept) and still separate clusters.
 const big=Array.from({length:5000},(_,i)=>[i/100,100+i/100,500+i/100][i%3]);
 const j=computeBreaks(big,3,"jenks");assert.equal(j.length,4);assert.equal(j[0],0);assert.equal(j[3],549.97);
 assert.ok(j[1]<100&&j[2]>=100&&j[2]<500,"one break per gap: "+j);
 const s=computeBreaks([1,2,3,4,5,6,7,8,9,10],5,"stddev");
 assert.equal(s[0],1);assert.equal(s.at(-1),10);assert.ok(s.length<=6&&s.includes(5.5),"mean is a break: "+s);
 assert.deepEqual(computeBreaks([3,47,88,120],5,"pretty"),[0,50,100,150]);
 assert.deepEqual(computeBreaks([0.013,0.27],4,"pretty"),[0,0.1,0.2,0.3]);
 for(const mode of ["equal","quantile","jenks","stddev","pretty"]){
  assert.ok(isGradMode(mode));
  const b=computeBreaks(Array.from({length:300},(_,i)=>Math.sin(i)*1000+i),9,mode);
  assert.ok(validEdges(b)&&b.length<=10,mode+" gives at most 9 increasing classes: "+b);
 }
 assert.equal(isGradMode("natural"),false);
});
