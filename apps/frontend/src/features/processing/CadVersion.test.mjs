import assert from "node:assert/strict";
import test from "node:test";
import {readCadResponse, verifyCadBytes, verifyCadReceipt} from "./CadVersion.ts";

const bytes = Uint8Array.of(1, 2, 3).buffer;
const pin = {
  id: "ce1ec377-73ec-4c50-88f3-55fd5de1b374", filename: "drawing.dxf", format: "dxf",
  version: 2, byte_size: 3, sha256: "039058c6f2c0cb492c533b0a4d14ef77cc0f78abccced5287d84a1a2011cfb81",
  created_at: "2026-12-03T00:00:00Z",
};
test("verified file and successive receipt must match both bytes and version parent", async () => {
  await verifyCadBytes(pin, bytes);
  await assert.rejects(verifyCadBytes(pin, Uint8Array.of(3, 2, 1).buffer));
  const file = new File([bytes], pin.filename);
  const parent = {...pin, version: 1};
  verifyCadReceipt(pin, file, pin.sha256, parent);
  for (const change of [{id: crypto.randomUUID()}, {version: 1}, {sha256: "0".repeat(64)}, {byte_size: 4}, {filename: "other.dxf"}]) {
    assert.throws(() => verifyCadReceipt({...pin, ...change}, file, pin.sha256, parent));
  }
});
test("streaming download rejects excess bytes without trusting a missing length header", async () => {
  const response = new Response(Uint8Array.of(1, 2, 3, 4));
  await assert.rejects(readCadResponse(pin, response), /CAD_FILE_LIMIT/);
  const buffer = await readCadResponse(pin, new Response(bytes));
  assert.deepEqual(new Uint8Array(buffer), new Uint8Array(bytes));
});
