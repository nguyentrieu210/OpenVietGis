import {describe,expect,it,vi} from 'vitest';
import {attachSelectionDrag,type ScreenPoint} from './selection-drag';

class FakeDocument extends EventTarget { hidden=false }
const event=(type:string,props:Record<string,unknown>={})=>Object.assign(new Event(type,{cancelable:true}),props);

function fixture(){
 const win=new EventTarget(),doc=new FakeDocument(),preview=vi.fn(),clear=vi.fn(),commit=vi.fn(),suppressClick=vi.fn(),error=vi.fn();
 let allowed=true,inside=true;
 const drag=attachSelectionDrag(win as unknown as Window,doc as unknown as Document,{
  allowed:()=>allowed,
  point:e=>({x:(e as MouseEvent).clientX,y:(e as MouseEvent).clientY}),
  inside:()=>inside,preview,clear,commit,suppressClick,error,
 });
 const start=(p:ScreenPoint={x:10,y:10})=>drag.start(p,{ctrlKey:false,metaKey:false,shiftKey:false,altKey:false});
 const move=(x=30,y=30)=>win.dispatchEvent(event('pointermove',{pointerType:'mouse',buttons:1,clientX:x,clientY:y,pointerId:1}));
 return {win,doc,drag,preview,clear,commit,suppressClick,error,start,move,setAllowed:(v:boolean)=>allowed=v,setInside:(v:boolean)=>inside=v};
}

describe('selection drag lifecycle',()=>{
 it.each(['pointercancel','lostpointercapture','blur'] as const)('clears transient selection on %s without committing',kind=>{
  const f=fixture();expect(f.start()).toBe(true);f.move();expect(f.preview).toHaveBeenCalledOnce();
  f.win.dispatchEvent(event(kind,{pointerType:'mouse',pointerId:1}));
  expect(f.clear).toHaveBeenCalledOnce();expect(f.suppressClick).toHaveBeenCalledOnce();expect(f.commit).not.toHaveBeenCalled();
  f.win.dispatchEvent(event('pointerup',{pointerType:'mouse',button:0,buttons:0,clientX:30,clientY:30,pointerId:1}));expect(f.commit).not.toHaveBeenCalled();f.drag.dispose();
 });
 it('Escape cancels the active rectangle and prevents the key event',()=>{
  const f=fixture();expect(f.start()).toBe(true);f.move();const key=event('keydown',{key:'Escape'});f.win.dispatchEvent(key);
  expect(key.defaultPrevented).toBe(true);expect(f.clear).toHaveBeenCalledOnce();expect(f.commit).not.toHaveBeenCalled();f.drag.dispose();
 });
 it('release outside clears the rectangle but never commits selection',()=>{
  const f=fixture();expect(f.start()).toBe(true);f.move();f.setInside(false);f.win.dispatchEvent(event('pointerup',{pointerType:'mouse',button:0,buttons:0,clientX:35,clientY:35,pointerId:1}));
  expect(f.clear).toHaveBeenCalledOnce();expect(f.suppressClick).toHaveBeenCalledOnce();expect(f.commit).not.toHaveBeenCalled();f.drag.dispose();
 });
 it('valid release commits once and disposes listeners safely',()=>{
  const f=fixture();expect(f.start()).toBe(true);f.move();f.win.dispatchEvent(event('pointerup',{pointerType:'mouse',button:0,buttons:0,clientX:35,clientY:35,pointerId:1}));
  expect(f.commit).toHaveBeenCalledOnce();expect(f.clear).toHaveBeenCalledOnce();expect(f.error).not.toHaveBeenCalled();f.drag.dispose();f.drag.dispose();
 });
});
