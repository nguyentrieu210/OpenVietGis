import {CAD_STORAGE_BYTES, validCadVersion, type CadFileVersion} from "./CadVersion.ts";

type Scope = {account: string; org: string; project: string};
type Journal = Pick<Storage, "getItem" | "setItem" | "removeItem">;
export type CadPending = {
  scope: Scope; actor: string; nonce: string; parent: CadFileVersion | null;
  name: string; sha: string; size: number;
};

export function cadScopeKey(scope: Scope) {
  if (![scope?.account, scope?.org, scope?.project].every(v => typeof v === "string" && v.length > 0 && v.length <= 128)) {
    throw Error("CAD_INVALID_SCOPE");
  }
  return "ovg:cad:pending:v1:" + JSON.stringify([scope.account, scope.org, scope.project]);
}

function validate(intent: CadPending, key: string) {
  if (!intent || cadScopeKey(intent.scope) !== key || intent.actor !== intent.scope.account ||
    !/^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/i.test(intent.nonce) || !/^[a-f\d]{64}$/.test(intent.sha) ||
    !Number.isSafeInteger(intent.size) || intent.size < 1 || intent.size > CAD_STORAGE_BYTES ||
    typeof intent.name !== "string" || Array.from(intent.name).length > 180 || /[/\\\x00-\x1f\x7f]/.test(intent.name) ||
    !/\.(dwg|dxf)$/i.test(intent.name) || (intent.parent !== null &&
      (!validCadVersion(intent.parent) || intent.parent.version >= 20 || intent.parent.filename !== intent.name))) throw Error("CAD_INVALID_PENDING");
}

export function cadIntent(scope: Scope, file: Pick<File,"name"|"size">, sha: string, parent?: CadFileVersion): CadPending {
  const intent = {scope, actor:scope.account, nonce:crypto.randomUUID(), name:parent?.filename ?? file.name, size:file.size, sha, parent:parent ?? null};
  validate(intent, cadScopeKey(scope));
  return intent;
}

export function readCadIntents(storage: Journal, key: string): CadPending[] {
  const raw = storage.getItem(key);
  if (raw === null) return [];
  const entries: unknown = JSON.parse(raw);
  if (!Array.isArray(entries)) throw Error("CAD_INVALID_PENDING");
  for (const entry of entries) validate(entry, key);
  return entries;
}

/** The caller holds the scope's Web Lock for this local read/modify/write only. */
export function reserveCadIntent(storage: Journal, key: string, intent: CadPending) {
  validate(intent,key);
  const pending = readCadIntents(storage,key);
  const duplicate = pending.some(p => {
    const sameContent = p.sha === intent.sha && p.size === intent.size;
    if (!p.parent || !intent.parent) return !p.parent && !intent.parent && p.name === intent.name && sameContent;
    return p.parent.id === intent.parent.id && (p.parent.version === intent.parent.version || sameContent);
  });
  if (duplicate) throw Error("CAD_RECEIPT_PENDING");
  storage.setItem(key,JSON.stringify([...pending,intent]));
}

/** A delayed response may only clear its own locally reserved operation. */
export function retireCadIntent(storage: Journal, key: string, intent: CadPending) {
  validate(intent,key);
  const remaining = readCadIntents(storage,key).filter(p => p.nonce !== intent.nonce);
  if (remaining.length) storage.setItem(key,JSON.stringify(remaining)); else storage.removeItem(key);
}

function payloadMatches(intent: CadPending, pin: CadFileVersion) {
  return validCadVersion(pin) && pin.filename === intent.name && pin.byte_size === intent.size && pin.sha256 === intent.sha;
}

export function appendReceiptInHistory(intent: CadPending, history: CadFileVersion[]) {
  const parent = intent.parent;
  if (!parent || !history.some(p => validCadVersion(p) && p.id === parent.id && p.version === parent.version &&
    p.filename === parent.filename && p.byte_size === parent.byte_size && p.sha256 === parent.sha256)) return undefined;
  return history.find(p => p.id === parent.id && p.version === parent.version + 1 && payloadMatches(intent, p));
}

export function cadCreateCandidates(intent: CadPending, versions: CadFileVersion[]) {
  return intent.parent ? [] : versions.filter(p => p.version === 1 && payloadMatches(intent, p));
}
