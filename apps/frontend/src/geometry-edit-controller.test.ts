import {describe,it,expect,vi} from "vitest";
import {GeometryEditController} from "@openvietgis/spatial-workspace/geometry-edit-controller";
describe("shared document geometry draft controller",()=>{
 it("publishes the same mode and history through render snapshot and immediate map refs",()=>{
  const editor=new GeometryEditController<"point"|"polygon",number[]>([]);
  const listener=vi.fn(),unsubscribe=editor.subscribe(listener);
  editor.reset([],"polygon");editor.record([1,2]);editor.change(p=>[...p,3,4]);
  expect(editor.modeRef.current).toBe("polygon");
  expect(editor.valueRef.current).toBe(editor.getSnapshot().history.present);
  expect(editor.valueRef.current).toEqual([1,2,3,4]);
  expect(listener).toHaveBeenCalledTimes(3);
  unsubscribe();editor.undo();expect(listener).toHaveBeenCalledTimes(3);
  expect(editor.valueRef.current).toEqual([1,2]);
  expect(editor.redo()).toBe(true);expect(editor.valueRef.current).toEqual([1,2,3,4]);
 });
 it("keeps measurement completion separate from the tool and reopens on undo",()=>{
  const editor=new GeometryEditController<"distance",number[]>([]);
  editor.reset([],"distance");editor.record([0,0,1,1]);editor.setComplete(true);
  expect(editor.modeRef.current).toBeNull();expect(editor.getSnapshot().mode).toBe("distance");
  expect(editor.undo()).toBe(true);expect(editor.modeRef.current).toBe("distance");
 });
 it("fences all user mutations while a host-owned write is unresolved",()=>{
  const editor=new GeometryEditController<"vertex",string>("base");
  editor.reset("base","vertex");editor.record("draft");editor.setLocked(true);
  const pinned=editor.getSnapshot(),mutate=vi.fn(()=> "bad");
  expect(editor.record("bad")).toBe(false);expect(editor.change(mutate)).toBe(false);
  expect(mutate).not.toHaveBeenCalled();expect(editor.undo()).toBe(false);expect(editor.redo()).toBe(false);
  expect(editor.reset("other",null)).toBe(false);expect(editor.setMode(null)).toBe(false);
  expect(editor.setComplete(true)).toBe(false);expect(editor.getSnapshot()).toBe(pinned);
  editor.setLocked(false);expect(editor.valueRef.current).toBe("draft");
  expect(editor.undo()).toBe(true);expect(editor.valueRef.current).toBe("base");
 });
 it("bounds history, drops redo after a new edit, isolates independent documents",()=>{
  const a=new GeometryEditController<"point",number>(0,Object.is,2),b=new GeometryEditController<"point",number>(7);
  a.reset(0,"point");a.record(1);a.record(2);a.record(3);expect(a.getSnapshot().history.past).toEqual([1,2]);
  a.undo();a.record(9);expect(a.redo()).toBe(false);expect(b.valueRef.current).toBe(7);
  expect(a.record(9)).toBe(false);expect(a.getSnapshot().history.past).toHaveLength(2);
 });
});
