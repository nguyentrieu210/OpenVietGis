import {describe,expect,it,vi} from 'vitest';
import {attachSplitterPointerLifecycle} from '@openvietgis/ui-react/workbench/splitter-lifecycle';
const event=(type:string,props:Record<string,unknown>={})=>Object.assign(new Event(type,{cancelable:true}),props);
function fixture(){const win=new EventTarget(),element=new EventTarget(),move=vi.fn(),finish=vi.fn();const session=attachSplitterPointerLifecycle(win as unknown as Window,element as unknown as HTMLElement,7,{move,finish});return {win,element,move,finish,session}}
describe('splitter pointer lifecycle',()=>{
 it('commits only the matching pointerup and removes the session',()=>{const f=fixture();f.win.dispatchEvent(event('pointermove',{pointerId:8}));f.win.dispatchEvent(event('pointerup',{pointerId:8}));expect(f.finish).not.toHaveBeenCalled();f.win.dispatchEvent(event('pointerup',{pointerId:7}));expect(f.move).toHaveBeenCalledOnce();expect(f.finish).toHaveBeenCalledWith(true);expect(f.session.active()).toBe(false);f.win.dispatchEvent(event('pointerup',{pointerId:7}));expect(f.finish).toHaveBeenCalledOnce()});
 it.each(['pointercancel','lostpointercapture'] as const)('cancels on %s without commit',kind=>{const f=fixture();(kind==='lostpointercapture'?f.element:f.win).dispatchEvent(event(kind,{pointerId:7}));expect(f.finish).toHaveBeenCalledWith(false);expect(f.session.active()).toBe(false)});
 it('cancels on window blur',()=>{const f=fixture();f.win.dispatchEvent(event('blur'));expect(f.finish).toHaveBeenCalledWith(false)});
 it('Escape cancels and prevents the event',()=>{const f=fixture();const key=event('keydown',{key:'Escape'});f.win.dispatchEvent(key);expect(key.defaultPrevented).toBe(true);expect(f.finish).toHaveBeenCalledWith(false)});
 it('explicit disposal is idempotent',()=>{const f=fixture();f.session.dispose();f.session.dispose();expect(f.finish).toHaveBeenCalledOnce()});
});
