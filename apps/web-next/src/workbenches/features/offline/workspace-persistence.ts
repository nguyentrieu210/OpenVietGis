import { assertRecordTransition, type PackageRecord } from "./offline-store";

export type WorkspacePersistenceState = { pending: number; error: Error | null };
export type WorkspaceMutation = (latest: PackageRecord) => PackageRecord;
type Options = {
  save: (next: PackageRecord) => Promise<PackageRecord>;
  /** Check the actor/session synchronously. Connectivity alone is not a scope change. */
  guard: (record: PackageRecord) => void;
  onState?: (state: WorkspacePersistenceState) => void;
  /** Coalesce raw input changes because each package contains large immutable byte arrays. */
  delayMs?: number;
};
type Entry = {
  mutate: WorkspaceMutation; resolve: (record: PackageRecord) => void;
  reject: (error: Error) => void;
};
type Waiter = Pick<Entry, "resolve" | "reject">;
const message = (error: unknown) => error instanceof Error ? error : new Error(String(error));

/**
 * One mounted package owns this writer. Reducers receive the newest local state and
 * one batch commits against the last persisted revision. IndexedDB still owns CAS.
 * A failed write stops later edits; reload to resolve the conflict, never blindly rebase.
 */
export function createWorkspacePersistence(initial: PackageRecord, options: Options) {
  let current = initial;
  let pending = 0, running = false, draining = false, disposed = false;
  let failure: Error | null = null;
  let queued: Entry[] = [], waiters: Waiter[] = [];
  let timer: ReturnType<typeof setTimeout> | undefined;
  const delay = Math.max(0, options.delayMs ?? 0);
  const scope = {
    id: initial.id, actorId: initial.actorId, organizationId: initial.organizationId,
    projectId: initial.projectId, snapshotSha: initial.snapshotSha,
    gpkgSha: initial.gpkgSha, expiresAt: initial.expiresAt
  };
  const emit = () => options.onState?.({pending, error: failure});
  const clearTimer = () => {if (timer !== undefined) {clearTimeout(timer);timer=undefined;}};
  function fail(error: unknown) {
    failure ??= message(error);
    clearTimer();
    const abandoned=queued; queued=[];
    pending-=abandoned.length;
    for (const entry of abandoned) entry.reject(failure);
    const waiting=waiters;waiters=[];
    for (const waiter of waiting) waiter.reject(failure);
    emit();
    return failure;
  }
  function guard(record: PackageRecord) {
    if (failure) throw failure;
    if (disposed) throw new Error("Phiên lưu đã đóng. Hãy mở lại gói để kiểm tra.");
    if (Object.entries(scope).some(([key,value])=>record[key as keyof typeof scope]!==value)) {
      throw new Error("Phiên lưu không khớp tài khoản, dự án hoặc gói dữ liệu.");
    }
    if (record.locked || !Number.isFinite(Date.parse(record.expiresAt)) || Date.parse(record.expiresAt)<=Date.now()) {
      throw new Error("Gói bị khóa hoặc hết hạn. Phần đang nhập chưa được lưu.");
    }
    options.guard(record);
  }
  function finishFlush() {
    if (pending || running) return;
    draining=false;
    const waiting=waiters;waiters=[];
    for (const waiter of waiting) {
      try {guard(current);waiter.resolve(current);}
      catch (error) {waiter.reject(fail(error));}
    }
  }
  function schedule() {
    if (running) return;
    if (!queued.length) {finishFlush();return;}
    clearTimer();
    if (draining || !delay) void commit();
    else timer=setTimeout(()=>{timer=undefined;void commit();},delay);
  }
  async function commit() {
    if (running || !queued.length) return;
    clearTimer();
    running=true;
    const batch=queued;queued=[];
    try {
      guard(current);
      const before=current;
      let next=before;
      for (const entry of batch) {
        next=entry.mutate(next);
        guard(next);
        if (next.revision!==before.revision) throw new Error("Không được tự đổi phiên bản gói khi lưu.");
        assertRecordTransition(before,next);
      }
      const saved=await options.save(next);
      // An old session may have committed, but must not update a different actor's UI.
      guard(saved);
      if (saved.revision!==before.revision+1) {
        throw new Error("Kho ngoại tuyến trả về phiên bản không khớp. Hãy mở lại gói.");
      }
      current=saved;
      for (const entry of batch) entry.resolve(saved);
    } catch (error) {
      const problem=fail(error);
      for (const entry of batch) entry.reject(problem);
    } finally {
      pending-=batch.length;
      running=false;
      emit();
      schedule();
    }
  }
  return {
    current:()=>current,
    pending:()=>pending,
    error:()=>failure,
    update(mutate: WorkspaceMutation): Promise<PackageRecord> {
      const result=new Promise<PackageRecord>((resolve,reject)=>{
        try {guard(current);}
        catch (error) {reject(fail(error));return;}
        queued.push({mutate,resolve,reject});
        ++pending;emit();schedule();
      });
      // State retains failures even if a component disappears before observing its promise.
      void result.catch(()=>{});
      return result;
    },
    flush(): Promise<PackageRecord> {
      const result=new Promise<PackageRecord>((resolve,reject)=>{
        try {guard(current);}
        catch (error) {reject(fail(error));return;}
        waiters.push({resolve,reject});
        draining=true;clearTimer();schedule();
      });
      void result.catch(()=>{});
      return result;
    },
    /** Accept external sync/receipt state after flush(), while no edit is pending. */
    accept(record: PackageRecord): void {
      try {
        guard(record);
        if (record.revision<=current.revision) return;
        if (pending) throw new Error("Gói thay đổi khi đang lưu. Hãy mở lại để đối chiếu.");
        current=record;
      } catch (error) {throw fail(error);}
    },
    dispose(): void {
      disposed=true;clearTimer();
      if (pending) fail(new Error("Phiên đã đóng khi chưa lưu xong. Hãy mở lại gói để kiểm tra."));
    }
  };
}
