import {test} from "node:test";
import assert from "node:assert/strict";
import {existsSync,readFileSync} from "node:fs";
const read=p=>readFileSync(new URL(p,import.meta.url),"utf8");
test("one React application and Tauri consumes its canonical dist",()=>{
 const workspace=read("../../pnpm-workspace.yaml");
 assert.equal(workspace.split("\n").filter(l=>/apps\/(frontend|web-next)/.test(l)).length,1);
 for(const old of ["../web-next/package.json","../frontend-lab/package.json"])assert.equal(existsSync(new URL(old,import.meta.url)),false);
 const tauri=JSON.parse(read("../desktop/src-tauri/tauri.conf.json"));
 assert.equal(tauri.build.frontendDist,"../../frontend/dist");
 assert.match(read("index.html"),/src\/main\.tsx/);
 const builder=read("../../tools/build-platform.mjs");
 assert.equal((builder.match(/@openvietgis\/frontend','build'/g)||[]).length,2);
});
