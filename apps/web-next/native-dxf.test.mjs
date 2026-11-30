import {test} from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {blankDxf,parseDxf,appendDxf,editDxf,visibleDxfShapes,dxfUnitsLabel} from "./src/cad/native-dxf.ts";
test("create real R12 line, circle, point and edit coordinates without changing other groups",()=>{
 let t=blankDxf;
 for(const [k,v] of [["LINE",[0,0,10,10]],["CIRCLE",[5,5,2]],["POINT",[2,3]]])t=appendDxf(parseDxf(t),k,v);
 const d=parseDxf(t);assert.equal(d.canAppend,true);assert.equal(d.shapes.length,3);
 const modified=parseDxf(editDxf(d,d.shapes[0],[0,0,20,10]));
 assert.deepEqual(modified.shapes[0].points,[[0,0],[20,10]]);
 assert.deepEqual(modified.shapes.slice(1),d.shapes.slice(1));
});
test("existing imported synthetic CAD is viewable, never silently rewritten",()=>{
 const d=parseDxf(readFileSync(new URL("../../fixtures/community-qa/synthetic_cad_2d.dxf",import.meta.url),"utf8"));
 assert.deepEqual(d.shapes.map(s=>s.kind),["POINT","LINE","LWPOLYLINE"]);assert.equal(d.canAppend,false);
 assert.throws(()=>editDxf(d,d.shapes[0],[0,0]));
});
test("unsafe or unsupported drawings fail closed",()=>{
 assert.throws(()=>parseDxf("AutoCAD Binary DXF"));
 assert.throws(()=>appendDxf(parseDxf(blankDxf),"CIRCLE",[0,0,-1]));
 assert.throws(()=>appendDxf(parseDxf(blankDxf),"LINE",[0,0,0,0]));
 const d=parseDxf(blankDxf.replace("0\nENDSEC\n0\nEOF","0\nINSERT\n8\n0\n0\nENDSEC\n0\nEOF"));
 assert.equal(d.unsupported,1);assert.equal(d.canAppend,false);
});

test("R2010 keeps Vietnamese layer names and projected millimetre coordinates",()=>{
 const text=blankDxf.replace("AC1009","AC1024\n9\n$INSUNITS\n70\n4")
   .replace("0\nENDSEC\n0\nEOF","0\nPOINT\n8\nĐo đạc\n10\n11872000000\n20\n1204000000\n0\nENDSEC\n0\nEOF");
 const drawing=parseDxf(text);
 assert.deepEqual(drawing.shapes[0].points,[[11872000000,1204000000]]);
 assert.equal(drawing.shapes[0].layer,"Đo đạc");
 assert.equal(dxfUnitsLabel(drawing.unitCode),"mm");
 assert.equal(drawing.canAppend,false);
 assert.equal(parseDxf(blankDxf).unitCode,null);
 assert.throws(()=>parseDxf(text.replace("AC1024","AC1009")),/UTF-8/);
 assert.throws(()=>parseDxf(text.replace("Đo đạc","a\u0000b")),/điều khiển/);
 assert.throws(()=>parseDxf(text.replace("Đo đạc","Đ".repeat(2097152))),/4 MiB/);
});

test("viewport culling keeps only intersecting CAD shapes and stays bounded at 100k",()=>{
 const shapes=Array.from({length:100_000},(_,i)=>({id:i,kind:"LINE",layer:"0",points:[[i,0],[i+0.5,0.5]],fields:[],editable:false}));
 const started=performance.now(),visible=visibleDxfShapes(shapes,{x:500,y:-1,w:100,h:2}),elapsed=performance.now()-started;
 assert.equal(visible.length,101);assert.equal(visible[0].id,500);assert.equal(visible.at(-1).id,600);
 assert.ok(elapsed<1000,`100k CAD culling took ${elapsed.toFixed(1)} ms`);
});
