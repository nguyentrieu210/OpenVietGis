import {describe,it,expect,vi} from "vitest";
import {NativeWriteFence} from "../../frontend/src/platform/native-write-fence";
type Payload={operation:string;coordinates:number[]};
const input=():Payload=>({operation:"stable",coordinates:[1,2]});
describe("native write outcome fence",()=>{
 it("replays the exact pinned operation and payload only on an idempotent provider",async()=>{
  const fence=new NativeWriteFence<Payload>(),payload=input(),create=vi.fn(()=>payload);
  const sent:Payload[]=[];
  await expect(fence.send("project",create,async p=>{sent.push(p);throw Error("lost reply")},"exact-replay")).rejects.toThrow("lost reply");
  payload.coordinates[0]=90;
  await expect(fence.send("project",()=>({operation:"new",coordinates:[9,9]}),async p=>{sent.push(p);return "receipt"},"exact-replay")).resolves.toBe("receipt");
  expect(sent).toEqual([input(),input()]);expect(create).toHaveBeenCalledTimes(1);
  expect(fence.getSnapshot().phase).toBe("idle");
 });
 it("blocks legacy replay and cross-project reuse after an unknown outcome",async()=>{
  const fence=new NativeWriteFence<Payload>();
  await expect(fence.send("a",input,async()=>{throw Error("lost reply")},"no-replay")).rejects.toThrow();
  const execute=vi.fn(async()=>null);
  await expect(fence.send("a",input,execute,"no-replay")).rejects.toThrow("Chưa xác minh");
  await expect(fence.send("a",input,execute,"exact-replay")).rejects.toThrow("Chưa xác minh");
  await expect(fence.send("b",input,execute,"exact-replay")).rejects.toThrow("Chưa xác minh");
  expect(execute).not.toHaveBeenCalled();
 });
 it("does not treat a reused ID, later conflict or malformed receipt as acknowledged",async()=>{
  const fence=new NativeWriteFence<Payload>();
  await expect(fence.send("a",input,async()=>{throw "OPERATION_ID_REUSED"},"exact-replay")).rejects.toBe("OPERATION_ID_REUSED");
  await expect(fence.send("a",input,async()=>{throw "REVISION_CONFLICT"},"exact-replay")).rejects.toBe("REVISION_CONFLICT");
  expect(fence.getSnapshot().phase).toBe("unknown");
  await expect(fence.send("a",input,async()=>({revision:"?"}),"exact-replay",()=>{throw Error("bad receipt")})).rejects.toThrow("bad receipt");
  expect(fence.getSnapshot().phase).toBe("unknown");
 });
 it("releases a first explicit rejection, rejects concurrent sends",async()=>{
  const fence=new NativeWriteFence<Payload>();
  await expect(fence.send("a",input,async()=>{throw "INVALID_GEOMETRY"},"no-replay")).rejects.toBe("INVALID_GEOMETRY");
  expect(fence.getSnapshot().phase).toBe("idle");
  let resolve!:(value:string)=>void;const pending=fence.send("a",input,()=>new Promise<string>(r=>resolve=r),"no-replay");
  await expect(fence.send("a",input,async()=>"other","no-replay")).rejects.toThrow("đang chạy");
  resolve("ok");await pending;expect(fence.getSnapshot().phase).toBe("idle");
 });
});
