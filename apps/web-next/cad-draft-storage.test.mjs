import assert from "node:assert/strict";
import test from "node:test";
import {clearCadDrafts, findCadDraftDocument, readCadDraft} from "./src/cad/CadDraftStorage.ts";
import {blankDxf} from "./src/cad/native-dxf.ts";

const entries = new Map();
let readFailure = false;
let writeFailure = false;
globalThis.indexedDB = {
  open() {
    const request = {result: {transaction() {
      const transaction = {objectStore: () => ({
        get(key) {
          const result = {result: structuredClone(entries.get(key))};
          queueMicrotask(() => {
            if (readFailure) transaction.onerror?.();
            else result.onsuccess?.();
            if (!readFailure && !writeFailure) transaction.oncomplete?.();
          });
          return result;
        },
        put(entry) {
          if (writeFailure) transaction.onerror?.();
          else entries.set(entry.key, structuredClone(entry));
        },
        delete(key) { entries.delete(key); },
        openCursor() {
          const cursor = {};
          const iterator = entries.entries();
          const advance = () => queueMicrotask(() => {
            const item = iterator.next().value;
            cursor.result = item && {value: item[1], delete: () => entries.delete(item[0]), continue: advance};
            cursor.onsuccess?.();
            if (!item) transaction.oncomplete?.();
          });
          advance();
          return cursor;
        },
      })};
      return transaction;
    }}};
    queueMicrotask(() => request.onsuccess());
    return request;
  },
};

const scope = {accountId:"account", organizationId:"organization", projectId:"project"};
const doc = {id:"drawing", version:1, sha256:"a".repeat(64)};

test("distinguishes absent, incompatible and unreadable drafts without deleting a record", async () => {
  const absent = await readCadDraft(scope, doc);
  assert.equal(absent.kind, "ready");
  assert.equal(absent.draft, null);
  assert.equal(await absent.update(blankDxf), true);
  assert.equal(await findCadDraftDocument(scope, [doc]), doc);
  assert.equal(await absent.update("draft"), true);
  assert.equal(await findCadDraftDocument(scope, [doc]), null);
  assert.equal((await readCadDraft(scope, {...doc, sha256:"b".repeat(64)})).kind, "preserved");
  const [entry] = entries.values();
  entry.saved -= 8 * 24 * 60 * 60 * 1000;
  assert.equal((await readCadDraft(scope, doc)).kind, "preserved");
  readFailure = true;
  assert.equal((await readCadDraft(scope, doc)).kind, "unavailable");
  readFailure = false;
  assert.equal(entries.get(entry.key).text, "draft");
  assert.equal((await readCadDraft({...scope, projectId:"another"}, doc)).draft, null);
  entries.clear();
});

test("queues the latest edit and refuses stale overwrites or deletes", async () => {
  const owner = await readCadDraft(scope, doc);
  const anotherEditor = await readCadDraft(scope, doc);
  assert.deepEqual(await Promise.all([owner.update("first"), owner.update("latest")]), [true, true]);
  assert.equal(await anotherEditor.update("overwrite"), false);
  assert.equal(await anotherEditor.update(null), false);
  assert.equal((await readCadDraft(scope, doc)).draft.text, "latest");
  writeFailure = true;
  assert.equal(await owner.update("failed"), false);
  writeFailure = false;
  assert.equal(await owner.update("x".repeat(4 * 1024 * 1024 + 1)), false);
  assert.equal((await readCadDraft(scope, doc)).draft.text, "latest");
  assert.equal(await owner.update(null), true);
  assert.equal((await readCadDraft(scope, doc)).draft, null);
});

test("account cleanup stops an existing editor from recreating its draft", async () => {
  const open = await readCadDraft(scope, doc);
  assert.equal(await open.update("draft"), true);
  await clearCadDrafts(scope.accountId);
  assert.equal(await open.update("stale edit"), false);
  const reopened = await readCadDraft(scope, doc);
  assert.equal(reopened.draft, null);
  assert.equal(await reopened.update("new session"), true);
});
