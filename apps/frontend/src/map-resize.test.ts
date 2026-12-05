import {afterEach,describe,expect,it,vi} from 'vitest';
import {isLayoutResize,observeMapSize} from '@openvietgis/spatial-workspace/map-resize';
afterEach(()=>{vi.useRealTimers();vi.unstubAllGlobals()});
describe('single map resize scheduler',()=>{
 it('distinguishes resize events from camera movement',()=>{expect(isLayoutResize({ovgLayoutResize:true})).toBe(true);expect(isLayoutResize({type:'moveend'})).toBe(false);expect(isLayoutResize(null)).toBe(false)});
 it('coalesces bursts, ignores identical dimensions and cleans up hidden/unmounted maps',async()=>{
  vi.useFakeTimers();let notify=()=>{};const disconnect=vi.fn();vi.stubGlobal('ResizeObserver',class{constructor(cb:()=>void){notify=cb}observe(){}disconnect(){disconnect()}});vi.stubGlobal('requestAnimationFrame',(cb:()=>void)=>setTimeout(cb,16));vi.stubGlobal('cancelAnimationFrame',(id:ReturnType<typeof setTimeout>)=>clearTimeout(id));
  const host={clientWidth:800,clientHeight:600} as HTMLElement;const resize=vi.fn(),settled=vi.fn();const stop=observeMapSize(host,{resize},settled);await vi.advanceTimersByTimeAsync(100);expect(resize).toHaveBeenCalledTimes(1);
  notify();notify();await vi.advanceTimersByTimeAsync(100);expect(resize).toHaveBeenCalledTimes(1);
  Object.assign(host,{clientWidth:920});for(let i=0;i<20;i++)notify();await vi.advanceTimersByTimeAsync(100);expect(resize).toHaveBeenCalledTimes(2);expect(resize).toHaveBeenLastCalledWith({ovgLayoutResize:true});
  Object.assign(host,{clientWidth:0});notify();await vi.advanceTimersByTimeAsync(100);expect(resize).toHaveBeenCalledTimes(2);
  Object.assign(host,{clientWidth:1000});notify();stop();await vi.advanceTimersByTimeAsync(500);expect(resize).toHaveBeenCalledTimes(2);expect(disconnect).toHaveBeenCalledTimes(1);
 });
});
