import type {CadFileVersion} from "../../../../web-next/src/cad/CadEditorPanel";

export type {CadFileVersion};
export const CAD_RELAY_BYTES = 25 * 1024 * 1024;
export const CAD_STORAGE_BYTES = 50 * 1024 * 1024;

export function validCadVersion(v: CadFileVersion) {
  return !!v && /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(v.id) &&
    typeof v.filename === "string" && Array.from(v.filename).length <= 180 &&
    !/[/\\\x00-\x1f\x7f]/.test(v.filename) && /\.(dxf|dwg)$/i.test(v.filename) &&
    v.format === v.filename.split(".").at(-1)?.toLowerCase() &&
    Number.isInteger(v.version) && v.version >= 1 && v.version <= 20 &&
    Number.isSafeInteger(v.byte_size) && v.byte_size >= 1 && v.byte_size <= CAD_STORAGE_BYTES &&
    /^[\da-f]{64}$/.test(v.sha256);
}

export async function cadDigest(bytes: ArrayBuffer) {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return Array.from(new Uint8Array(digest), n => n.toString(16).padStart(2, "0")).join("");
}

export async function verifyCadBytes(pin: CadFileVersion, bytes: ArrayBuffer) {
  if (!validCadVersion(pin) || bytes.byteLength !== pin.byte_size || await cadDigest(bytes) !== pin.sha256) {
    throw new Error("CAD_SHA256_MISMATCH");
  }
}

export async function readCadResponse(pin: CadFileVersion, response: Response) {
  if (!validCadVersion(pin) || !response.body) throw new Error("CAD_INVALID_VERSION");
  const reader = response.body.getReader();
  const bytes = new Uint8Array(pin.byte_size);
  let offset = 0;
  try {
    for (;;) {
      const part = await reader.read();
      if (part.done) break;
      if (part.value.byteLength > bytes.length - offset) {
        await reader.cancel();
        throw new Error("CAD_FILE_LIMIT");
      }
      bytes.set(part.value, offset); offset += part.value.byteLength;
    }
  } finally {reader.releaseLock();}
  if (offset !== bytes.length) throw new Error("CAD_SIZE_MISMATCH");
  await verifyCadBytes(pin, bytes.buffer);
  return bytes.buffer;
}

export function verifyCadReceipt(saved: CadFileVersion, file: File, sha: string, parent?: CadFileVersion) {
  if (!validCadVersion(saved) || saved.filename !== (parent?.filename ?? file.name) ||
      saved.byte_size !== file.size || saved.sha256 !== sha || saved.version !== (parent?.version ?? 0) + 1 ||
      (parent && (saved.id !== parent.id || saved.format !== parent.format))) {
    throw new Error("CAD_RECEIPT_MISMATCH");
  }
}
