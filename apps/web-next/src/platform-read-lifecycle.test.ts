import {describe,it,expect,vi} from "vitest";
import {ReadLifetime} from "../../frontend/src/platform/read-lifecycle";
describe("cross-host read lifetime",()=>{
 it("aborts and discards a native read that completes after closing",async()=>{
  const lifetime=new ReadLifetime();let complete!:(value:number)=>void;
  const pending=lifetime.read(()=>new Promise<number>(r=>complete=r));
  lifetime.close();complete(1);
  await expect(pending).rejects.toMatchObject({name:"AbortError"});
 });
 it("does not call the provider after closing; retains real provider errors",async()=>{
  const lifetime=new ReadLifetime(),read=vi.fn(async()=>2);
  expect(await lifetime.read(read)).toBe(2);
  await expect(lifetime.read(async()=>{throw Error("STALE_REVISION")})).rejects.toThrow("STALE_REVISION");
  lifetime.close();
  await expect(lifetime.read(read)).rejects.toMatchObject({name:"AbortError"});
  expect(read).toHaveBeenCalledTimes(1);
 });
});
