import { describe, expect, it, vi } from "vitest";
import { createWorkspacePersistence } from "./workspace-persistence";
import type { Bounds, PackageRecord, WorkingForm } from "./offline-store";

const view: Bounds = {min_x:105, min_y:20, max_x:106, max_y:21};
function fixture(): PackageRecord {
  return {
    id:"pkg", actorId:"actor", organizationId:"org", projectId:"project", name:"Survey",
    snapshotBytes:new ArrayBuffer(0), snapshotSha:"a".repeat(64),
    gpkgBytes:new ArrayBuffer(0), gpkgSha:"b".repeat(64),
    expiresAt:new Date(Date.now()+3600000).toISOString(), revision:4,
    locked:false, drafts:[], batch:null
  };
}
function deferred<T>() {
  let resolve!: (value:T) => void;
  let reject!: (reason:unknown) => void;
  const promise = new Promise<T>((yes,no) => {resolve=yes;reject=no;});
  return {promise,resolve,reject};
}
const form = (featureId:string, raw:string): WorkingForm =>
  ({featureId,values:{number:raw,note:"đang nhập"},nulls:{number:false,note:true},x:"105.",y:"20"});
const remember = (record:PackageRecord, working:WorkingForm, featureId=working.featureId) => ({
  ...record,
  workingForms:[...(record.workingForms??[]).filter(f=>f.featureId!==working.featureId),working],
  resume:{featureId,view:{...view},savedAt:123456}
});

describe("offline workspace persistence", () => {
  it("coalesces rapid inputs into one write and flush bypasses the debounce", async () => {
    vi.useFakeTimers();
    try {
      const save=vi.fn(async(next:PackageRecord)=>({...next,revision:next.revision+1}));
      const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{},delayMs:150});
      const one=writer.update(record=>remember(record,form("point-1","1")));
      const two=writer.update(record=>remember(record,form("point-1","12")));
      const three=writer.update(record=>({...record,resume:{featureId:"point-2",view,savedAt:456}}));
      expect(save).not.toHaveBeenCalled();
      expect(writer.pending()).toBe(3);
      const flushed=writer.flush();
      expect(save).toHaveBeenCalledTimes(1);
      const result=await flushed;
      const receipts=await Promise.all([one,two,three]);
      expect(result.revision).toBe(5);
      expect(result.workingForms?.[0]?.values.number).toBe("12");
      expect(result.resume?.featureId).toBe("point-2");
      expect(receipts.every(receipt=>receipt===result)).toBe(true);
      expect(writer.pending()).toBe(0);
      await vi.runAllTimersAsync();
      expect(save).toHaveBeenCalledTimes(1);
    } finally {vi.useRealTimers();}
  });

  it("waits for the latest input before the debounce writes", async () => {
    vi.useFakeTimers();
    try {
      const save=vi.fn(async(next:PackageRecord)=>({...next,revision:next.revision+1}));
      const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{},delayMs:150});
      const one=writer.update(record=>remember(record,form("point-1","1")));
      await vi.advanceTimersByTimeAsync(100);
      const two=writer.update(record=>remember(record,form("point-1","12")));
      await vi.advanceTimersByTimeAsync(149);
      expect(save).not.toHaveBeenCalled();
      await vi.advanceTimersByTimeAsync(1);
      await Promise.all([one,two]);
      expect(save).toHaveBeenCalledTimes(1);
      expect(writer.current().workingForms?.[0]?.values.number).toBe("12");
    } finally {vi.useRealTimers();}
  });

  it("coalesces changes arriving behind a slow write without letting the old write win", async () => {
    const first=deferred<PackageRecord>(), writes:PackageRecord[]=[];
    const save=vi.fn((next:PackageRecord)=>{
      writes.push(next);
      return writes.length===1 ? first.promise : Promise.resolve({...next,revision:next.revision+1});
    });
    const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{},delayMs:150});
    const one=writer.update(record=>remember(record,form("point-1","old")));
    const flushing=writer.flush();
    const two=writer.update(record=>remember(record,form("point-1","new")));
    const three=writer.update(record=>remember(record,form("point-2","another")));
    expect(writes).toHaveLength(1);
    first.resolve({...writes[0]!,revision:5});
    await Promise.all([one,two,three,flushing]);
    expect(writes.map(record=>record.revision)).toEqual([4,5]);
    expect(writer.current().workingForms?.map(item=>item.values.number)).toEqual(["new","another"]);
    expect(writer.current().revision).toBe(6);
  });

  it("serializes rapid field and view updates against the committed revision", async () => {
    const initial=fixture(), first=deferred<PackageRecord>();
    const writes:PackageRecord[]=[];
    const save=vi.fn((next:PackageRecord) => {
      writes.push(next);
      return writes.length===1 ? first.promise : Promise.resolve({...next,revision:next.revision+1});
    });
    const writer=createWorkspacePersistence(initial,{save,guard:()=>{}});
    const firstSave=writer.update(record=>remember(record,form("point-1","-")));
    const secondSave=writer.update(record=>({
      ...record,resume:{featureId:"point-2",view:{...view,min_x:104},savedAt:123457}
    }));
    await Promise.resolve();
    expect(writes).toHaveLength(1);
    expect(writer.pending()).toBe(2);
    first.resolve({...writes[0]!,revision:5});
    await firstSave;
    const final=await secondSave;
    expect(writes.map(record=>record.revision)).toEqual([4,5]);
    expect(final.revision).toBe(6);
    expect(final.workingForms?.[0]).toEqual(form("point-1","-"));
    expect(final.resume).toEqual({featureId:"point-2",view:{...view,min_x:104},savedAt:123457});
    expect(writer.pending()).toBe(0);
    expect(await writer.flush()).toBe(final);
  });

  it("keeps each feature's raw partial values when edits and selection change quickly", async () => {
    const save=vi.fn(async (next:PackageRecord)=>({...next,revision:next.revision+1}));
    const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{}});
    const one=writer.update(record=>remember(record,form("point-1","001.230000000000000000")));
    const two=writer.update(record=>remember(record,form("point-2","12e")));
    const three=writer.update(record=>remember(record,form("point-1","001.230000000000000001")));
    await Promise.all([one,two,three]);
    const final=await writer.flush();
    expect(final.workingForms).toHaveLength(2);
    expect(final.workingForms?.find(f=>f.featureId==="point-1")?.values.number).toBe("001.230000000000000001");
    expect(final.workingForms?.find(f=>f.featureId==="point-2")?.values.number).toBe("12e");
    expect(final.workingForms?.[0]?.nulls.note).toBe(true);
    expect(final.resume?.featureId).toBe("point-1");
    expect(final.resume?.view).toEqual(view);
  });

  it("stops queued mutations after a CAS conflict instead of retrying over another tab", async () => {
    const failure=new Error("Gói đã thay đổi ở cửa sổ khác. Hãy tải lại.");
    const save=vi.fn(async (_next:PackageRecord):Promise<PackageRecord>=>{throw failure;});
    const later=vi.fn((record:PackageRecord)=>remember(record,form("point-2","later")));
    const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{}});
    const first=writer.update(record=>remember(record,form("point-1","mine")));
    const second=writer.update(later);
    await expect(first).rejects.toBe(failure);
    await expect(second).rejects.toBe(failure);
    await expect(writer.flush()).rejects.toBe(failure);
    expect(save).toHaveBeenCalledTimes(1);
    expect(later).not.toHaveBeenCalled();
    expect(writer.current().revision).toBe(4);
    expect(writer.error()).toBe(failure);
    expect(writer.pending()).toBe(0);
  });

  it("reports a failed durable write and retains a failed state for later UI saves", async () => {
    const save=vi.fn(async (_next:PackageRecord):Promise<PackageRecord>=>{throw new Error("QuotaExceededError");});
    const onState=vi.fn();
    const writer=createWorkspacePersistence(fixture(),{save,guard:()=>{},onState});
    await expect(writer.update(record=>remember(record,form("point-1","unsaved")))).rejects.toThrow("QuotaExceededError");
    await expect(writer.update(record=>record)).rejects.toThrow("QuotaExceededError");
    expect(save).toHaveBeenCalledTimes(1);
    expect(onState.mock.calls.at(-1)?.[0]).toMatchObject({pending:0,error:expect.any(Error)});
    expect(writer.current().workingForms).toBeUndefined();
  });

  it("does not publish an old session's save after the active actor changes", async () => {
    const write=deferred<PackageRecord>(), initial=fixture();
    let actor="actor", candidate:PackageRecord|undefined;
    const save=vi.fn((next:PackageRecord)=>{candidate=next;return write.promise;});
    const guard=(record:PackageRecord)=>{if(record.actorId!==actor)throw new Error("Tài khoản đã thay đổi.");};
    const writer=createWorkspacePersistence(initial,{save,guard});
    const first=writer.update(record=>remember(record,form("point-1","mine")));
    const later=writer.update(record=>remember(record,form("point-2","later")));
    await Promise.resolve();
    actor="someone-else";
    write.resolve({...candidate!,revision:5});
    await expect(first).rejects.toThrow("Tài khoản");
    await expect(later).rejects.toThrow("Tài khoản");
    expect(save).toHaveBeenCalledTimes(1);
    expect(writer.current()).toBe(initial);
  });

  it("fails closed on package revocation, expiry or changed account scope", async () => {
    const save=vi.fn(async (next:PackageRecord)=>({...next,revision:next.revision+1}));
    const initial=fixture();
    const locked=createWorkspacePersistence(initial,{save,guard:()=>{}});
    expect(()=>locked.accept({...initial,revision:5,locked:true})).toThrow(/khóa/);
    await expect(locked.update(record=>record)).rejects.toThrow(/khóa/);
    const expired=createWorkspacePersistence({...initial,expiresAt:"2000-01-01T00:00:00Z"},{save,guard:()=>{}});
    await expect(expired.update(record=>record)).rejects.toThrow(/hết hạn/);
    const wrongScope=createWorkspacePersistence(initial,{save,guard:()=>{}});
    await expect(wrongScope.update(record=>({...record,projectId:"other-project"}))).rejects.toThrow(/khớp/);
    expect(save).not.toHaveBeenCalled();
  });

  it("does not alter attempted wire intent or add an unfinished form to a frozen batch", async () => {
    const initial:PackageRecord={...fixture(),batch:{id:"stable-batch",attempted:true},
      drafts:[{op_type:"update",feature_id:"point-1",properties:{number:"2"},client_operation_id:"stable-op"}]};
    const save=vi.fn(async (next:PackageRecord)=>({...next,revision:next.revision+1}));
    const writer=createWorkspacePersistence(initial,{save,guard:()=>{}});
    await expect(writer.update(record=>remember(record,form("point-1","3")))).rejects.toThrow(/biểu mẫu/);
    const changed=createWorkspacePersistence(initial,{save,guard:()=>{}});
    await expect(changed.update(record=>({...record,drafts:[]}))).rejects.toThrow(/nhóm/);
    expect(save).not.toHaveBeenCalled();
    const resumeOnly=createWorkspacePersistence(initial,{save,guard:()=>{}});
    const result=await resumeOnly.update(record=>({...record,resume:{featureId:"point-1",view,savedAt:123}}));
    expect(result.drafts).toEqual(initial.drafts);
    expect(result.batch).toEqual(initial.batch);
  });

  it("accepts a newer external receipt only when idle and ignores older renders", async () => {
    const initial=fixture();
    const writer=createWorkspacePersistence(initial,{save:async next=>({...next,revision:next.revision+1}),guard:()=>{}});
    const saved=await writer.update(record=>remember(record,form("point-1","kept")));
    writer.accept(initial);
    expect(writer.current()).toBe(saved);
    const external={...saved,revision:saved.revision+1,resume:{featureId:"point-2",view,savedAt:456}};
    writer.accept(external);
    expect(writer.current()).toBe(external);
    expect(await writer.flush()).toBe(external);
  });

  it("rejects a scope change or uncoordinated newer state while a save is pending", async () => {
    const first=deferred<PackageRecord>(), initial=fixture();
    const writer=createWorkspacePersistence(initial,{save:()=>first.promise,guard:()=>{}});
    const pending=writer.update(record=>record);
    await Promise.resolve();
    expect(()=>writer.accept({...initial,revision:6})).toThrow(/đang lưu/);
    first.resolve({...initial,revision:5});
    await expect(pending).rejects.toThrow(/đang lưu/);
    expect(writer.current()).toBe(initial);
    const other=createWorkspacePersistence(initial,{save:async next=>next,guard:()=>{}});
    expect(()=>other.accept({...initial,actorId:"other",revision:5})).toThrow(/khớp/);
  });

  it("flush waits for durable completion and disposal exposes unfinished work", async () => {
    const first=deferred<PackageRecord>(), initial=fixture();
    const onState=vi.fn();
    const writer=createWorkspacePersistence(initial,{save:()=>first.promise,guard:()=>{},onState});
    const pending=writer.update(record=>record);
    let flushed=false;
    const flush=writer.flush().then(()=>{flushed=true;});
    await Promise.resolve();
    expect(flushed).toBe(false);
    writer.dispose();
    expect(writer.error()?.message).toMatch(/chưa lưu xong/);
    first.resolve({...initial,revision:5});
    await expect(pending).rejects.toThrow();
    await expect(flush).rejects.toThrow();
    expect(flushed).toBe(false);
    expect(onState.mock.calls.at(-1)?.[0]).toMatchObject({pending:0,error:expect.any(Error)});
  });

  it("does not allow a reducer or storage adapter to invent a revision", async () => {
    const initial=fixture(), save=vi.fn(async(next:PackageRecord)=>({...next,revision:next.revision+2}));
    const writer=createWorkspacePersistence(initial,{save,guard:()=>{}});
    await expect(writer.update(record=>({...record,revision:99}))).rejects.toThrow(/phiên bản/);
    expect(save).not.toHaveBeenCalled();
    const wrongReceipt=createWorkspacePersistence(initial,{save,guard:()=>{}});
    await expect(wrongReceipt.update(record=>record)).rejects.toThrow(/phiên bản/);
    expect(wrongReceipt.current()).toBe(initial);
  });
});
