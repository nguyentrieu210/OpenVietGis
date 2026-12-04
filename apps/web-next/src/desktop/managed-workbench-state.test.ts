import {describe,it,expect,vi} from "vitest";
import {ManagedCheckpointWriter} from "./managed-workbench-state";
import type {ManagedWorkspaceState} from "../../../frontend/src/platform/desktop";
const state=(attributes:string):ManagedWorkspaceState=>({version:1,layer:"layer",source:"source",selected_feature:"f1",base_content_revision:"a".repeat(64),base_schema_revision:"b".repeat(64),viewport:{longitude:106.7,latitude:11,zoom:7,bearing:0,pitch:0},form:{operation:"operation",attributes,longitude:"-",latitude:"10."}});
function pending<T>(){let resolve!:(v:T)=>void,reject!:(reason:unknown)=>void;const promise=new Promise<T>((a,b)=>{resolve=a;reject=b});return {promise,resolve,reject};}
describe("managed native checkpoint writer",()=>{
 it("coalesces newer raw input and uses only acknowledged CAS revisions",async()=>{
  const first=pending<number>(),second=pending<number>();
  const write=vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const notify=vi.fn(),writer=new ManagedCheckpointWriter(write,notify);
  writer.attach(null,0);writer.update(state("{"));writer.update(state("{\"a"));writer.update(state("{\"a\":"));
  expect(write).toHaveBeenCalledTimes(1);expect(writer.pending()).toBe(true);
  first.resolve(1);await Promise.resolve();
  expect(write).toHaveBeenNthCalledWith(2,state("{\"a\":"),1);
  const flushed=writer.flush();second.resolve(2);
  expect(await flushed).toBe(2);expect(writer.pending()).toBe(false);expect(notify).toHaveBeenLastCalledWith("saved");
 });
 it("never automatically retries or discards newer input after unknown response",async()=>{
  const first=pending<number>(),write=vi.fn().mockReturnValue(first.promise),notify=vi.fn();
  const writer=new ManagedCheckpointWriter(write,notify);
  writer.attach(state("{}"),3);writer.update(state("{"));writer.update(state("{\"x\":"));
  first.reject(Error("pipe lost"));await expect(writer.flush()).rejects.toThrow("pipe lost");
  writer.update(state("{\"x\":-"));await expect(writer.flush()).rejects.toThrow("pipe lost");
  expect(write).toHaveBeenCalledTimes(1);expect(writer.pending()).toBe(true);
  expect(notify).toHaveBeenLastCalledWith("failed",expect.any(Error));
 });
 it("refuses a wrong revision receipt and does not claim durability",async()=>{
  const write=vi.fn().mockResolvedValue(9);const writer=new ManagedCheckpointWriter(write,vi.fn());
  writer.attach(null,0);writer.update(state("{"));await expect(writer.flush()).rejects.toThrow("WORKBENCH_RECEIPT_INVALID");expect(writer.pending()).toBe(true);
 });
});

it("persists an empty raw replacement string as data rather than a missing draft",async()=>{
 const write=vi.fn().mockResolvedValue(8),notify=vi.fn();
 const writer=new ManagedCheckpointWriter<string>(write,notify);
 writer.attach("unfinished",7);writer.update("");
 expect(await writer.flush()).toBe(8);expect(write).toHaveBeenCalledWith("",7);
 writer.attach("",8);expect(notify).toHaveBeenLastCalledWith("saved");
});
