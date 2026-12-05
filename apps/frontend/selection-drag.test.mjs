import {test} from 'node:test';
import assert from 'node:assert/strict';
import {attachSelectionDrag} from './src/selection-drag.ts';
import {findHotkey} from './src/hotkeys.ts';
function fixture(){
 const win=new EventTarget(),doc=new EventTarget();doc.hidden=false;let allowed=true,visible=false,clears=0,suppressed=0,fail=false;const commits=[],errors=[];
 const drag=attachSelectionDrag(win,doc,{allowed:()=>allowed,point:e=>({x:e.clientX,y:e.clientY}),inside:e=>e.inside!==false,preview:()=>{visible=true},clear:()=>{visible=false;clears++},commit:g=>{assert.equal(visible,false);if(fail)throw Error('query failed');commits.push(g)},suppressClick:()=>suppressed++,error:e=>errors.push(e)});
 const emit=(type,props={},target=win)=>{const e=new Event(type,{cancelable:true});Object.assign(e,{button:0,buttons:1,clientX:30,clientY:30,pointerType:'mouse',...props});target.dispatchEvent(e);return e};
 const start=(mods={})=>drag.start({x:10,y:10},{ctrlKey:false,metaKey:false,shiftKey:false,altKey:false,...mods});
 return {win,doc,drag,emit,start,commits,errors,get visible(){return visible},get clears(){return clears},get suppressed(){return suppressed},disallow:()=>allowed=false,fail:()=>fail=true};
}
test('release inside commits once; pointerup plus mouseup is idempotent',()=>{const f=fixture();f.start({ctrlKey:true});f.emit('pointermove');assert.ok(f.visible);f.emit('pointerup',{buttons:0});f.emit('mouseup',{buttons:0});assert.equal(f.visible,false);assert.equal(f.clears,1);assert.deepEqual(f.commits,[{start:{x:10,y:10},end:{x:30,y:30},add:true,remove:false}]);assert.equal(f.suppressed,1)});
test('outside release cancels and next gesture works',()=>{const f=fixture();f.start();f.emit('mousemove');f.emit('mouseup',{inside:false,buttons:0});assert.equal(f.visible,false);assert.equal(f.commits.length,0);f.start({altKey:true});f.emit('mousemove');f.emit('mouseup');assert.equal(f.commits.length,1);assert.ok(f.commits[0].remove)});
for(const event of ['blur','pointercancel','lostpointercapture','ovg:space-pan-start'])test(event+' cancels',()=>{const f=fixture();f.start();f.emit('pointermove');f.emit(event);f.emit('mouseup');assert.equal(f.visible,false);assert.equal(f.commits.length,0)});
test('Escape cancels and consumes only active gesture',()=>{const f=fixture();assert.equal(f.emit('keydown',{key:'Escape'}).defaultPrevented,false);f.start();f.emit('mousemove');assert.equal(f.emit('keydown',{key:'Escape'}).defaultPrevented,true);assert.equal(f.visible,false);assert.equal(f.commits.length,0)});
test('visibility, missed release and permission/tool change cancel',()=>{for(const reason of ['hidden','buttons','allowed']){const f=fixture();f.start();f.emit('mousemove');if(reason==='hidden'){f.doc.hidden=true;f.emit('visibilitychange',{},f.doc)}else if(reason==='buttons')f.emit('mousemove',{buttons:0});else{f.disallow();f.drag.check()}f.emit('mouseup');assert.equal(f.visible,false);assert.equal(f.commits.length,0)}});
test('click remains click and does not create rectangle or consume click',()=>{const f=fixture();f.start();f.emit('mousemove',{clientX:12,clientY:12});f.emit('mouseup',{clientX:12,clientY:12});assert.equal(f.visible,false);assert.equal(f.suppressed,0);assert.equal(f.commits.length,0)});
test('query error still clears rectangle and next gesture starts',()=>{const f=fixture();f.start();f.emit('mousemove');f.fail();f.emit('mouseup');assert.equal(f.visible,false);assert.equal(f.errors.length,1);assert.ok(f.start())});
test('dispose removes window listeners and clears active preview',()=>{const f=fixture();f.start();f.emit('mousemove');f.drag.dispose();f.emit('mouseup');assert.equal(f.visible,false);assert.equal(f.commits.length,0);assert.equal(f.clears,1)});
test('help and chat shortcuts are distinct',()=>{const base={ctrlKey:false,metaKey:false,altKey:false,shiftKey:false};assert.equal(findHotkey({...base,key:'?',shiftKey:true})?.action,'@HELP');assert.equal(findHotkey({...base,key:'/'})?.action,'@CHAT')});
